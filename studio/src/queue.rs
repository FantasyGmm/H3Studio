use crate::worker::{self, Reply, Worker};
use crate::{engine::*, export};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Condvar, Mutex, MutexGuard},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Job {
    pub id: u64,
    pub spec: Spec,
    pub paths: Paths,
    pub output: PathBuf,
    pub status: String,
    pub progress: Progress,
    pub started: u64,
    pub ended: u64,
    pub error: String,
    pub preview: Option<PathBuf>,
    #[serde(default)]
    pub source: Option<PathBuf>,
    #[serde(default)]
    pub master: Option<PathBuf>,
    #[serde(default)]
    pub encoded: Option<u32>,
    #[serde(default)]
    pub actual_export: Option<export::Export>,
    #[serde(default)]
    pub source_fps: Option<u32>,
}
impl Job {
    pub fn active(&self) -> bool {
        matches!(self.status.as_str(), "queued" | "running" | "stopping")
    }
    fn finish(&mut self, state: &str, error: String) {
        self.status = state.into();
        self.ended = now();
        self.error = error;
        self.preview = None;
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct State {
    pub paths: Paths,
    pub jobs: Vec<Job>,
    pub paused: bool,
    #[serde(skip)]
    pub exiting: bool,
    #[serde(skip_deserializing, default)]
    pub warning: String,
}
pub struct Studio {
    root: PathBuf,
    pub data: PathBuf,
    inner: Mutex<State>,
    wake: Condvar,
    child: Mutex<Option<Child>>,
    resident: worker::Process,
}
fn err(e: std::io::Error) -> String {
    e.to_string()
}
impl Studio {
    pub fn load(root: &Path, data: PathBuf) -> Arc<Self> {
        let save = data.join("studio.json");
        let mut state = fs::read(&save)
            .ok()
            .and_then(|v| serde_json::from_slice::<State>(&v).ok())
            .unwrap_or_else(|| State {
                paths: Paths::defaults(root),
                jobs: vec![],
                paused: false,
                exiting: false,
                warning: String::new(),
            });
        for j in &mut state.jobs {
            if j.status == "queued" {
                state.paused = true;
            } else if j.active() {
                j.finish("failed", "上次运行中断".into());
            }
        }
        Arc::new(Self {
            root: root.to_owned(),
            data,
            inner: Mutex::new(state),
            wake: Condvar::new(),
            child: Mutex::new(None),
            resident: Default::default(),
        })
    }
    pub fn lock(&self) -> MutexGuard<'_, State> {
        self.inner.lock().unwrap()
    }
    fn save(&self, state: &mut State) {
        let path = self.data.join("studio.json");
        let tmp = self.data.join("studio.tmp");
        let write = || -> std::io::Result<()> {
            let mut file = File::create(&tmp)?;
            serde_json::to_writer(&mut file, &state)?;
            file.sync_all()?;
            drop(file);
            fs::rename(tmp, path)
        };
        state.warning = write()
            .err()
            .map(|e| format!("未能保存队列 · {e}"))
            .unwrap_or_default();
    }
    pub fn set_paths(&self, paths: Paths) -> Res<()> {
        paths.check()?;
        let mut state = self.lock();
        state.paths = paths;
        self.save(&mut state);
        Ok(())
    }
    pub fn enqueue(&self, spec: Spec) -> Res<u64> {
        spec.validate()?;
        self.insert(spec, None, None)
    }
    pub fn reexport(&self, id: u64, format: String, options: export::Export) -> Res<u64> {
        options.validate(&format)?;
        let (mut spec, source, fps) = {
            let state = self.lock();
            let j = state
                .jobs
                .iter()
                .find(|j| j.id == id && !j.active())
                .ok_or("找不到已结束的任务")?;
            let video = j
                .master
                .as_ref()
                .filter(|p| p.is_file())
                .or_else(|| {
                    if j.status == "done" {
                        Some(&j.output)
                    } else {
                        j.source.as_ref()
                    }
                })
                .filter(|p| {
                    p.is_file()
                        && p.is_absolute()
                        && export::CONTAINERS.contains(&extension(p).as_str())
                })
                .ok_or("原视频已移动或删除")?;
            let fps = if Some(video) == j.master.as_ref() {
                24000
            } else if j.status == "done" {
                j.spec.export.as_ref().map_or(24000, |o| o.fps)
            } else {
                j.source_fps.unwrap_or(24000)
            };
            (j.spec.clone(), video.clone(), fps)
        };
        spec.format = format;
        spec.export = Some(options);
        self.insert(spec, Some(source), Some(fps))
    }
    fn insert(&self, spec: Spec, source: Option<PathBuf>, source_fps: Option<u32>) -> Res<u64> {
        if let Some(options) = &spec.export {
            options.validate_input(source_fps.unwrap_or(24000))?;
            if options.nvdec && source.is_none() {
                return Err("NVDEC 仅用于重新导出压缩成片".into());
            }
            export::ffmpeg(&self.root)?;
        }
        let paths = self.lock().paths.clone();
        if source.is_none() {
            paths.check()?;
            if spec.extensions.requires_flags() || !spec.assets.is_empty() {
                paths
                    .capabilities(&self.data.join("cache"))
                    .validate_spec(&spec)?;
            }
        } else if !paths.output.is_absolute() || !paths.output.is_dir() {
            return Err("找不到输出目录".into());
        }
        let mut state = self.lock();
        let mut id = now().max(state.jobs.first().map_or(0, |j| j.id + 1));
        let output = loop {
            let path = paths.output.join(format!("H3-{id}.{}", spec.format));
            if !path.exists()
                && !path.with_extension("source.mkv").exists()
                && !path
                    .with_extension(format!("partial.{}", spec.format))
                    .exists()
            {
                break path;
            }
            id += 1;
        };
        state.jobs.insert(
            0,
            Job {
                id,
                spec,
                paths,
                output,
                status: "queued".into(),
                progress: Progress::default(),
                started: 0,
                ended: 0,
                error: String::new(),
                preview: None,
                source,
                master: None,
                encoded: None,
                actual_export: None,
                source_fps,
            },
        );
        self.save(&mut state);
        self.wake.notify_one();
        Ok(id)
    }
    pub fn action(&self, op: &str, id: u64) -> Res<()> {
        let mut state = self.lock();
        match op {
            "pause" => state.paused = true,
            "resume" => state.paused = false,
            "clear" => state.jobs.retain(|j| j.active() || j.status == "done"),
            "remove" => state.jobs.retain(|j| j.id != id || j.active()),
            "cancel" => {
                let job = state
                    .jobs
                    .iter_mut()
                    .find(|j| j.id == id)
                    .ok_or("任务不存在")?;
                if job.status == "queued" {
                    job.finish("cancelled", String::new());
                } else if job.status == "running" {
                    job.status = "stopping".into();
                    if let Some(c) = self.child.lock().unwrap().as_mut() {
                        let _ = c.kill();
                    }
                    if let Some(c) = self.resident.lock().unwrap().as_mut() {
                        let _ = c.kill();
                    }
                }
            }
            _ => return Err("未知操作".into()),
        }
        self.save(&mut state);
        self.wake.notify_one();
        Ok(())
    }
    pub fn close(&self) {
        let mut s = self.lock();
        s.exiting = true;
        for j in &mut s.jobs {
            if j.status == "running" || j.status == "stopping" {
                j.finish("cancelled", String::new());
            }
        }
        self.save(&mut s);
        self.wake.notify_all();
        if let Some(c) = self.resident.lock().unwrap().as_mut() {
            let _ = c.kill();
            let _ = c.wait();
        }
        if let Some(c) = self.child.lock().unwrap().as_mut() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
    pub fn log(&self, id: u64) -> PathBuf {
        self.data.join(format!("logs/{id}.log"))
    }
    pub fn run(self: Arc<Self>) {
        let mut worker: Option<Worker> = None;
        // Rendering in the isolated desktop test profile requires a separate opt-in.
        let render = !cfg!(feature = "desktop-test")
            || std::env::var("H3_TEST_RENDER").as_deref() == Ok("1");
        loop {
            let job = {
                let mut state = self.lock();
                loop {
                    if state.exiting {
                        return;
                    }
                    if !state.paused {
                        if let Some(job) = state
                            .jobs
                            .iter_mut()
                            .rev()
                            .find(|j| j.status == "queued" && (render || j.source.is_some()))
                        {
                            job.started = now();
                            job.status = "running".into();
                            job.progress.stage = "正在启动".into();
                            let result = job.clone();
                            self.save(&mut state);
                            break result;
                        }
                    }
                    if worker.is_some() {
                        drop(state);
                        worker.take();
                        state = self.lock();
                        continue;
                    }
                    state = self.wake.wait(state).unwrap();
                }
            };
            if worker.as_ref().is_some_and(|w| !w.matches(&job)) {
                worker.take();
            }
            let result = self.execute(&job, &mut worker);
            if result.is_err() {
                worker.take();
            }
            let mut state = self.lock();
            if state.exiting {
                return;
            }
            if let Some(j) = state.jobs.iter_mut().find(|j| j.id == job.id) {
                if j.status == "stopping" {
                    j.finish("cancelled", String::new())
                } else if let Err(e) = result {
                    j.finish("failed", e)
                } else {
                    if j.encoded.is_some() {
                        j.encoded = Some(100);
                    }
                    j.finish("done", String::new())
                }
            }
            self.save(&mut state);
        }
    }
    fn execute(self: &Arc<Self>, job: &Job, worker: &mut Option<Worker>) -> Res<()> {
        let cache = self.data.join("cache").join(job.id.to_string());
        fs::create_dir(&cache).map_err(err)?;
        let result = self.process(job, &cache, worker);
        let _ = fs::remove_dir_all(&cache);
        result
    }
    fn process(self: &Arc<Self>, job: &Job, cache: &Path, worker: &mut Option<Worker>) -> Res<()> {
        let id = job.id;
        let s = &job.spec;
        let exe = if s.export.is_some() {
            Some(export::ffmpeg(&self.root)?)
        } else {
            None
        };
        let input = if let Some(src) = &job.source {
            if !src.is_file() {
                return Err("找不到原视频".into());
            }
            src.clone()
        } else {
            job.paths.check()?;
            s.validate()?;
            let path = if s.export.is_some() {
                job.output.with_extension("source.mkv")
            } else {
                job.output.clone()
            };
            if path.exists() {
                return Err("源文件已存在".into());
            }
            let pending = path.with_extension(format!("render.{}", s.engine_format()));
            if pending.exists() {
                return Err("临时源文件已存在".into());
            }
            let result = self.render(job, &pending, cache, worker).and_then(|_| {
                if !self.running(id) {
                    return Err("已取消".into());
                }
                if path.exists() {
                    return Err("源文件已存在".into());
                }
                fs::rename(&pending, &path).map_err(err)
            });
            if result.is_err() {
                let _ = fs::remove_file(&pending);
            }
            result?;
            if worker.as_ref().is_some_and(|w| {
                let state = self.lock();
                state.paused
                    || !state
                        .jobs
                        .iter()
                        .rev()
                        .find(|j| j.status == "queued")
                        .is_some_and(|j| w.matches(j))
            }) {
                worker.take();
            }
            if s.export.is_some() {
                let mut state = self.lock();
                if let Some(j) = state.jobs.iter_mut().find(|j| j.id == id) {
                    j.master = Some(path.clone());
                }
                self.save(&mut state);
            }
            path
        };
        if let (Some(options), Some(exe)) = (&s.export, exe) {
            let partial = job.output.with_extension(format!("partial.{}", s.format));
            if partial.exists() {
                return Err("临时输出文件已存在".into());
            }
            let mut attempt = options.clone();
            let mut retried = false;
            let mut log = File::options()
                .create(true)
                .append(true)
                .open(self.log(id))
                .map_err(err)?;
            loop {
                let cmd = attempt.command(s, &exe, &input, &partial, cache)?;
                let stage = attempt.stage();
                {
                    let mut state = self.lock();
                    let j = state
                        .jobs
                        .iter_mut()
                        .find(|j| j.id == id && j.status == "running")
                        .ok_or("已取消")?;
                    j.encoded = Some(0);
                    j.preview = None;
                    j.progress.stage = stage.clone();
                    if retried {
                        j.actual_export = Some(attempt.clone());
                    }
                }
                writeln!(
                    log,
                    "FFmpeg · {stage} · {} · {} · {} bit · {} fps",
                    if attempt.nvdec { "NVDEC" } else { "CPU 解码" },
                    attempt.encoder_name()?,
                    attempt.depth,
                    attempt.fps as f64 / 1000.
                )
                .map_err(err)?;
                let Err(e) = self.run_process(job, cmd, None, &partial) else {
                    break;
                };
                if partial.is_file() {
                    fs::remove_file(&partial).map_err(err)?;
                }
                if !self
                    .lock()
                    .jobs
                    .iter()
                    .any(|j| j.id == id && j.status == "running")
                {
                    return Err("已取消".into());
                }
                if !attempt.retry_software(&e) {
                    return Err(format!("{stage}失败 · {e}"));
                }
                retried = true;
                writeln!(log, "硬件加速失败，回退重试 · {e}").map_err(err)?;
            }
            if job.output.exists() {
                return Err("输出路径已被占用".into());
            }
            fs::rename(&partial, &job.output).map_err(err)?;
            if job.source.is_none() && !options.keep && fs::remove_file(&input).is_ok() {
                if let Some(j) = self.lock().jobs.iter_mut().find(|j| j.id == id) {
                    j.master = None;
                }
            }
        }
        Ok(())
    }
    fn running(&self, id: u64) -> bool {
        let state = self.lock();
        !state.exiting
            && state
                .jobs
                .iter()
                .any(|j| j.id == id && j.status == "running")
    }
    fn render(
        self: &Arc<Self>,
        job: &Job,
        path: &Path,
        cache: &Path,
        worker: &mut Option<Worker>,
    ) -> Res<()> {
        let frames = cache.join("frames");
        let caps = job.paths.capabilities(cache);
        caps.validate_spec(&job.spec)?;
        let preview = (job.spec.live && caps.preview()).then_some(frames.as_path());
        if let Some(p) = preview {
            fs::create_dir_all(p).map_err(err)?;
        }
        let cmd = job.spec.command(&job.paths, path, cache, preview, &caps);
        if job.spec.extensions.serve {
            let mut log = File::options()
                .create(true)
                .append(true)
                .open(self.log(job.id))
                .map_err(err)?;
            let mut setup = || -> Res<String> {
                if !caps.serve {
                    return Err("当前引擎未提供 --serve".into());
                }
                let data = worker::request(&cmd)?;
                if worker.is_none() {
                    *worker = Some(Worker::start(
                        job,
                        &self.data.join("cache"),
                        self.resident.clone(),
                    )?);
                }
                Ok(data)
            };
            let reply = match setup() {
                Ok(data) => {
                    if !self.running(job.id) {
                        return Err("已取消".into());
                    }
                    if let Some(p) = self.resident.lock().unwrap().as_ref() {
                        let _ = writeln!(log, "常驻引擎 · PID {}", p.id());
                    }
                    worker.as_mut().unwrap().run(&data, |line| {
                        if let Some(line) = line {
                            let _ = writeln!(log, "{line}");
                            if let Some(j) = self.lock().jobs.iter_mut().find(|j| j.id == job.id) {
                                j.progress.read(line)
                            }
                        } else if let Some(dir) = preview {
                            self.update_preview(job.id, dir);
                        }
                    })
                }
                Err(e) => Reply::Disconnected(e),
            };
            match reply {
                Reply::Done => return check_video(path),
                Reply::Rejected(e) => return Err(format!("引擎拒绝任务 · {e}")),
                Reply::Disconnected(e) => {
                    worker.take();
                    if !self.running(job.id) {
                        return Err("已取消".into());
                    }
                    if path.exists() {
                        fs::remove_file(path).map_err(err)?;
                    }
                    if let Some(dir) = preview {
                        fs::remove_dir_all(dir).map_err(err)?;
                        fs::create_dir(dir).map_err(err)?;
                    }
                    if let Some(j) = self.lock().jobs.iter_mut().find(|j| j.id == job.id) {
                        j.preview = None;
                        j.progress = Progress {
                            stage: "启动单进程".into(),
                            ..Progress::default()
                        };
                    }
                    let _ = writeln!(log, "{e} · 回退单进程");
                }
            }
        }
        self.run_process(job, cmd, preview, path)
    }
    fn update_preview(&self, id: u64, frames: &Path) {
        let step = self
            .lock()
            .jobs
            .iter()
            .find(|j| j.id == id)
            .map_or(0, |j| j.progress.step);
        let latest = latest_png(frames, step);
        if let Some(j) = self
            .lock()
            .jobs
            .iter_mut()
            .find(|j| j.id == id && j.status == "running")
        {
            j.preview = latest;
        }
    }
    fn run_process(
        self: &Arc<Self>,
        job: &Job,
        mut cmd: Command,
        preview: Option<&Path>,
        target: &Path,
    ) -> Res<()> {
        let id = job.id;
        let log = File::options()
            .create(true)
            .append(true)
            .open(self.log(id))
            .map_err(err)?;
        let stderr = {
            let state = self.lock();
            if state.exiting
                || !state
                    .jobs
                    .iter()
                    .any(|j| j.id == id && j.status == "running")
            {
                return Err("已取消".into());
            }
            if job.output.exists() {
                return Err("输出文件已存在".into());
            }
            let mut child = cmd
                .stdin(Stdio::null())
                .stderr(Stdio::piped())
                .stdout(Stdio::null())
                .spawn()
                .map_err(|e| format!("引擎启动失败 · {e}"))?;
            let stderr = child.stderr.take().unwrap();
            *self.child.lock().unwrap() = Some(child);
            stderr
        };
        let studio = self.clone();
        let reader = thread::spawn(move || studio.read_log(id, stderr, log));
        let status = loop {
            {
                let mut guard = self.child.lock().unwrap();
                let child = guard.as_mut().unwrap();
                match child.try_wait() {
                    Ok(None) => (),
                    r => {
                        if r.is_err() {
                            let _ = child.kill();
                            let _ = child.wait();
                        }
                        guard.take();
                        break r;
                    }
                }
            }
            if let Some(frames) = preview {
                self.update_preview(id, frames);
            }
            thread::sleep(Duration::from_millis(350));
        };
        let tail = reader.join().unwrap_or_default();
        if !status.map_err(err)?.unwrap().success() {
            return Err(if tail.is_empty() {
                "引擎异常退出".into()
            } else {
                tail
            });
        }
        check_video(target)
    }
    fn read_log(&self, id: u64, input: impl Read, mut file: File) -> String {
        let mut tail = String::new();
        for bytes in BufReader::new(input).split(b'\n').map_while(Result::ok) {
            let line = String::from_utf8_lossy(&bytes);
            let _ = writeln!(file, "{line}");
            if line.trim().is_empty() {
                continue;
            }
            if let Some(j) = self.lock().jobs.iter_mut().find(|j| j.id == id) {
                if j.encoded.is_some() {
                    if let Some(frame) = line
                        .trim()
                        .strip_prefix("frame=")
                        .and_then(|s| s.trim().parse::<u64>().ok())
                    {
                        let total = j.spec.export.as_ref().unwrap().frame_count(&j.spec);
                        j.encoded = Some((frame.saturating_mul(100) / total).min(99) as u32);
                    }
                    if line.split_once('=').is_some_and(|(k, _)| {
                        k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                    }) {
                        continue;
                    }
                    if tail.len() < 1800 {
                        if !tail.is_empty() {
                            tail.push('\n');
                        }
                        tail.extend(line.trim().chars().take(400));
                    }
                    continue;
                } else {
                    j.progress.read(&line);
                }
                tail = line.trim().chars().take(512).collect();
            }
        }
        tail
    }
}
fn check_video(target: &Path) -> Res<()> {
    if !target.is_file() || target.metadata().map_err(err)?.len() == 0 {
        return Err("引擎没有写出视频".into());
    }
    Ok(())
}
fn latest_png(dir: &Path, step: u32) -> Option<PathBuf> {
    // Fast path for the extension engine. Do not trust paths printed to stderr.
    for name in [format!("step_{step:02}.png"), "latest.png".to_owned()] {
        let path = dir.join(name);
        if path.metadata().is_ok_and(|m| m.is_file() && m.len() >= 32) {
            return Some(path);
        }
    }
    fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let meta = e.metadata().ok()?;
            if extension(&path) != "png" || meta.len() < 32 || e.file_name() == "latest.tmp.png" {
                return None;
            }
            Some((e.file_name() != "latest.png", meta.modified().ok()?, path))
        })
        .max()
        .map(|(_, _, p)| p)
}
