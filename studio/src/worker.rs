use crate::{engine::Res, queue::Job};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        mpsc::{self, Receiver, RecvTimeoutError},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

pub type Process = Arc<Mutex<Option<Child>>>;

enum Event {
    Response(String),
    Log(String),
    Closed,
}

pub struct Worker {
    engine: PathBuf,
    model: PathBuf,
    gpu: i32,
    cache: PathBuf,
    process: Process,
    stdin: ChildStdin,
    events: Receiver<Event>,
}

// A transport failure can fall back to a normal invocation. An engine rejection
// (including strict VRAM) is final and must never start the same work again.
pub enum Reply {
    Done,
    Rejected(String),
    Disconnected(String),
}

pub fn request(cmd: &Command) -> Res<String> {
    let count = cmd.get_args().len();
    if !(1..=256).contains(&count) {
        return Err("常驻协议参数过多".into());
    }
    let mut data = format!("RUN {count}\n");
    for arg in cmd.get_args() {
        let text = arg.to_str().ok_or("常驻协议需要 UTF-8 路径")?;
        data.push_str(
            &text
                .replace('\\', "\\\\")
                .replace('\n', "\\n")
                .replace('\r', "\\r"),
        );
        data.push('\n');
    }
    Ok(data)
}

impl Worker {
    pub fn matches(&self, j: &Job) -> bool {
        j.source.is_none()
            && j.spec.extensions.serve
            && self.engine == j.paths.engine
            && self.model == j.paths.model
            && self.gpu == j.spec.gpu
    }
    pub fn start(job: &Job, parent: &Path, process: Process) -> Res<Self> {
        let cache = parent.join(format!("worker-{}", job.id));
        fs::create_dir(&cache).map_err(|e| e.to_string())?;
        let mut slot = process.lock().unwrap();
        let mut child = job
            .paths
            .engine_command(&cache)
            .arg("--serve")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                let _ = fs::remove_dir(&cache);
                e.to_string()
            })?;
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        *slot = Some(child);
        drop(slot);

        let (tx, events) = mpsc::channel();
        let logs = tx.clone();
        thread::spawn(move || {
            for bytes in BufReader::new(stderr).split(b'\n').map_while(Result::ok) {
                if logs
                    .send(Event::Log(String::from_utf8_lossy(&bytes).into_owned()))
                    .is_err()
                {
                    break;
                }
            }
        });
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(Event::Response(line)).is_err() {
                    return;
                }
            }
            let _ = tx.send(Event::Closed);
        });
        let worker = Self {
            engine: job.paths.engine.clone(),
            model: job.paths.model.clone(),
            gpu: job.spec.gpu,
            cache,
            process,
            stdin,
            events,
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            match worker
                .events
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            {
                Ok(Event::Response(line)) if line == "H3_SERVE_READY" => return Ok(worker),
                Ok(Event::Log(_)) => continue,
                _ => break,
            }
        }
        Err("常驻引擎握手失败".into())
    }
    pub fn run(&mut self, data: &str, mut progress: impl FnMut(Option<&str>)) -> Reply {
        if let Err(e) = self.stdin.write_all(data.as_bytes()) {
            return Reply::Disconnected(e.to_string());
        }
        let mut last = Instant::now();
        loop {
            match self.events.recv_timeout(Duration::from_millis(300)) {
                Ok(Event::Log(line)) => progress(Some(&line)),
                Ok(Event::Response(line)) => {
                    // Separate pipes can deliver the last stderr line after stdout.
                    while let Ok(Event::Log(line)) =
                        self.events.recv_timeout(Duration::from_millis(25))
                    {
                        progress(Some(&line));
                    }
                    if line == "H3_SERVE_OK" {
                        return Reply::Done;
                    }
                    if let Some(error) = line.strip_prefix("H3_SERVE_ERR") {
                        return Reply::Rejected(error.trim().into());
                    }
                    return Reply::Disconnected("常驻协议响应无效".into());
                }
                Err(RecvTimeoutError::Timeout) => (),
                _ => return Reply::Disconnected("常驻进程中断".into()),
            }
            if last.elapsed() >= Duration::from_millis(300) {
                progress(None);
                last = Instant::now();
            }
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        if let Some(mut child) = self.process.lock().unwrap().take() {
            let _ = self.stdin.write_all(b"QUIT\n");
            let start = Instant::now();
            while let Ok(None) = child.try_wait() {
                if start.elapsed() > Duration::from_secs(2) {
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }
            if !matches!(child.try_wait(), Ok(Some(_))) {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
        let _ = fs::remove_dir_all(&self.cache);
    }
}
