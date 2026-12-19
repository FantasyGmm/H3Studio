use super::*;
use export::{source::Source, Export, Hdr};
use std::collections::HashSet;
use std::time::Instant;

impl Studio {
    pub(super) fn export_video(
        self: &Arc<Self>,
        job: &Job,
        options: &Export,
        exe: &Path,
        input: &Path,
        cache: &Path,
    ) -> Res<()> {
        let id = job.id;
        let format = &job.spec.format;
        let partial = job.output.with_extension(format!("partial.{format}"));
        if partial.exists() {
            return Err("临时输出文件已存在".into());
        }
        let running = || self.running(id);
        let src = Source::read(exe, input, cache, running)?;
        let mut log = File::options()
            .create(true)
            .append(true)
            .open(self.log(id))
            .map_err(err)?;
        writeln!(
            log,
            "源片 · {} · {}×{} · {}/{} fps · {} 帧 · {:.5}s · transfer {}",
            src.codec,
            src.size[0],
            src.size[1],
            src.rate.0,
            src.rate.1,
            src.frames,
            src.duration,
            src.transfer
        )
        .map_err(err)?;
        let mut attempt = options.clone();
        let mut tried = HashSet::new();
        let mut reasons = Vec::new();
        let total = src.target(options);
        let mut resolved = false;
        loop {
            if !running() {
                return Err("已取消".into());
            }
            let key = serde_json::to_string(&attempt).map_err(|e| e.to_string())?;
            if !tried.insert(key) || tried.len() > 9 {
                return Err("已尝试所有可用的导出路径".into());
            }
            let start = Instant::now();
            let run = (|| -> Res<()> {
                if !resolved {
                    export::probe::resolve(&mut attempt, &src, &self.root, &self.data, &running)?;
                    let missing = [
                        (
                            "解码",
                            options.decoder() == export::Decoder::Auto
                                && attempt.decoder() == export::Decoder::Cpu,
                        ),
                        (
                            "编码",
                            options.encoder == export::Encoder::Auto
                                && attempt.encoder == export::Encoder::Cpu,
                        ),
                        (
                            "插帧",
                            options.motion == export::Motion::Auto
                                && attempt.motion == export::Motion::Cpu,
                        ),
                        (
                            "放大",
                            options
                                .resize
                                .is_some_and(|r| r.method == export::Scaler::Auto)
                                && attempt
                                    .resize
                                    .is_some_and(|r| r.method == export::Scaler::Cpu),
                        ),
                        (
                            "HDR",
                            options.fx.hdr == Hdr::Auto && attempt.fx.hdr == Hdr::Cpu,
                        ),
                    ];
                    for (stage, unavailable) in missing {
                        if unavailable && !reasons.iter().any(|v: &String| v.contains(stage)) {
                            let reason = format!("{stage}未找到适用的硬件，已回退到 CPU");
                            writeln!(log, "{reason}").map_err(err)?;
                            reasons.push(reason);
                        }
                    }
                    resolved = true;
                }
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
                    j.source_size = Some(src.size);
                    j.source_fps = Some(src.fps());
                    j.target_frames = Some(total);
                    j.fallback_reasons = reasons.clone();
                    if !reasons.is_empty()
                        || serde_json::to_value(&attempt).ok() != serde_json::to_value(options).ok()
                    {
                        j.actual_export = Some(attempt.clone());
                    }
                }
                writeln!(
                    log,
                    "FFmpeg · {stage} · {:?} 解码 · {} · {} bit · {} fps · {} 帧 · {}",
                    attempt.decoder(),
                    attempt.encoder_name()?,
                    attempt.depth,
                    attempt.fps as f64 / 1000.,
                    total,
                    attempt.fx.device
                )
                .map_err(err)?;
                let chain = attempt.pipeline(format, exe, input, &partial, cache, &src)?;
                self.run_chain(id, chain)?;
                check_video(&partial)?;
                let result = Source::read(exe, &partial, cache, running)?;
                if result.frames != total || result.size != attempt.output_size(src.size)? {
                    return Err(format!(
                        "导出校验失败 · {} 帧，预期 {total} 帧 · {}×{}",
                        result.frames, result.size[0], result.size[1]
                    ));
                }
                if result.codec != attempt.codec
                    || (attempt.depth == 10 && !result.ten)
                    || (result.duration
                        - total as f64 * attempt.rate().1 as f64 / attempt.rate().0 as f64)
                        .abs()
                        > 0.01 + result.duration * 0.00003
                    || !result.pts.is_empty()
                {
                    return Err(format!(
                        "[encode] 编码或时间轴校验失败 · {} · {:.4}s",
                        result.codec, result.duration
                    ));
                }
                if (src.hdr() && attempt.fx.hdr != Hdr::Sdr
                    || !matches!(attempt.fx.hdr, Hdr::Sdr | Hdr::Off))
                    && (result.transfer != (if src.hdr() { src.transfer } else { 16 })
                        || result.full
                        || result.primaries != 9
                        || result.matrix != 9
                        || !result.ten)
                {
                    return Err("[encode] HDR 色彩或位深校验失败".into());
                }
                if attempt.fx.hdr == Hdr::Sdr && result.hdr() {
                    return Err("SDR 转换校验失败".into());
                }
                Ok(())
            })();
            let _ = writeln!(log, "导出用时 {:.2}s", start.elapsed().as_secs_f64());
            if run.is_ok() && running() {
                break;
            }
            if partial.is_file() {
                fs::remove_file(&partial).map_err(err)?;
            }
            if !running() {
                return Err("已取消".into());
            }
            let failure = run.unwrap_err();
            let _ = writeln!(log, "{failure}");
            let before = format!("{:?} 解码 · {}", attempt.decoder(), attempt.stage());
            if !attempt.retry_software(&failure) {
                // Never mislabel SDR as HDR. A mandatory HDR export stops here.
                if attempt.fx.hdr == Hdr::Cpu
                    && !attempt.fx.strict_hdr
                    && attempt.fallback
                    && !src.hdr()
                    && (failure.contains("lut3d") || failure.contains("zscale"))
                {
                    attempt.fx.hdr = Hdr::Off;
                    reasons.push("已回退为 SDR".into());
                } else {
                    return Err(format!("{before}失败 · {failure}"));
                }
            }
            let reason = format!(
                "{} → {} · {}",
                before,
                format!("{:?} 解码 · {}", attempt.decoder(), attempt.stage()),
                failure
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .chars()
                    .take(160)
                    .collect::<String>()
            );
            writeln!(log, "硬件加速失败，回退重试 · {reason}").map_err(err)?;
            reasons.push(reason);
        }
        if job.output.exists() || !running() {
            let _ = fs::remove_file(&partial);
            return Err(if running() {
                "输出路径已被占用"
            } else {
                "已取消"
            }
            .into());
        }
        if let Err(e) = fs::rename(&partial, &job.output) {
            let _ = fs::remove_file(&partial);
            return Err(err(e));
        }
        if job.source.is_none() && !options.keep && fs::remove_file(input).is_ok() {
            if let Some(j) = self.lock().jobs.iter_mut().find(|j| j.id == id) {
                j.master = None;
            }
        }
        Ok(())
    }
    // All processes are direct children. OS pipes bound memory and backpressure.
    pub(super) fn run_chain(
        self: &Arc<Self>,
        id: u64,
        commands: Vec<(&'static str, Command)>,
    ) -> Res<()> {
        let mut jobs = Vec::new();
        let mut readers = Vec::new();
        let mut previous = None;
        let mut failed = None;
        let len = commands.len();
        for (i, (stage, mut cmd)) in commands.into_iter().enumerate() {
            if !self.running(id) {
                failed = Some("已取消".to_string());
                break;
            }
            let file = match File::options().create(true).append(true).open(self.log(id)) {
                Ok(f) => f,
                Err(e) => {
                    failed = Some(err(e));
                    break;
                }
            };
            let child = cmd
                .stdin(previous.take().unwrap_or_else(Stdio::null))
                .stdout(if i + 1 == len {
                    Stdio::null()
                } else {
                    Stdio::piped()
                })
                .stderr(Stdio::piped())
                .spawn();
            let mut child = match child {
                Ok(c) => c,
                Err(e) => {
                    failed = Some(format!("[{stage}] 启动失败 · {e}"));
                    break;
                }
            };
            previous = child.stdout.take().map(Stdio::from);
            let stderr = child.stderr.take().unwrap();
            let st = self.clone();
            readers.push(thread::spawn(move || st.read_log(id, stderr, file)));
            jobs.push((stage, child, false));
        }
        drop(previous);
        let mut first = None;
        while failed.is_none() && first.is_none() && jobs.iter().any(|j| !j.2) {
            if !self.running(id) {
                failed = Some("已取消".into());
                break;
            }
            for (idx, (_, child, done)) in jobs.iter_mut().enumerate().rev() {
                if *done {
                    continue;
                }
                match child.try_wait() {
                    Ok(Some(status)) => {
                        *done = true;
                        if !status.success() {
                            first = Some(idx);
                            break;
                        }
                    }
                    Ok(None) => (),
                    Err(e) => {
                        failed = Some(err(e));
                        break;
                    }
                }
            }
            if first.is_none() {
                thread::sleep(Duration::from_millis(40));
            }
        }
        for (_, child, done) in &mut jobs {
            if !*done {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
        let errors: Vec<_> = readers
            .into_iter()
            .map(|r| r.join().unwrap_or_default())
            .collect();
        if let Some(e) = failed {
            return Err(e);
        }
        if let Some(i) = first {
            let msg = &errors[i];
            if len == 1 {
                return Err(if msg.is_empty() {
                    "FFmpeg 异常退出".into()
                } else {
                    msg.clone()
                });
            }
            let stage = if msg.contains("VideoSuperRes") {
                "scale"
            } else if msg.contains("TrueHDR") {
                "hdr"
            } else if msg.contains("VideoFrameGeneration") {
                "motion"
            } else {
                jobs[i].0
            };
            return Err(format!(
                "[{stage}] {}",
                if msg.is_empty() {
                    "处理进程异常退出"
                } else {
                    msg
                }
            ));
        }
        Ok(())
    }
}
