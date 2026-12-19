use super::*;
mod enhancement;
mod extended;
mod media;
use std::time::{Duration, Instant};

fn spec() -> Spec {
    Spec {
        mode: "t2va".into(),
        prompt: "镜头向左 \"转动\" & pause".into(),
        width: 832,
        height: 480,
        frames: 124,
        steps: 50,
        seed: 42,
        format: "webm".into(),
        export: None,
        gpu: -1,
        ram: 0,
        vram: 0,
        rough: 0,
        kv: 6144,
        image_edge: 2048,
        video_edge: 768,
        assets: vec![],
        live: true,
        extensions: Default::default(),
    }
}

// Opt in explicitly. Never read or resume the user's Studio queue.
#[test]
#[ignore = "Requires H3_STUDIO_REAL_MODEL, extended engine and a compatible GPU"]
fn local_engine_smoke() {
    let Some(model) = std::env::var_os("H3_STUDIO_REAL_MODEL") else {
        return;
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let data = std::env::temp_dir().join(format!("引擎 联测-{}", std::process::id()));
    fs::create_dir(&data).unwrap();
    for dir in ["logs", "cache"] {
        fs::create_dir(data.join(dir)).unwrap();
    }
    let st = Studio::load(root, data.clone());
    let mut paths = Paths::defaults(root);
    paths.model = model.into();
    paths.output = data.join("中文 输出");
    st.set_paths(paths).unwrap();
    let mut s = spec();
    s.width = 256;
    s.height = 160;
    s.frames = 22;
    s.steps = 4;
    s.ram = 32768;
    s.vram = 13000;
    s.gpu = 0;
    s.prompt = "晨光照进窗户，蓝色花瓶里的花轻轻摇动。\n远处传来鸟鸣。".into();
    s.extensions.serve = true;
    s.extensions.draft = Some(extensions::Draft {
        scale: 0.5,
        steps: 1,
    });
    s.extensions.sparse = 2;
    let first = st.enqueue(s.clone()).unwrap();
    s.extensions.draft = None;
    s.extensions.sparse = 0;
    s.frames = 56;
    s.steps = 3;
    s.extensions.window = Some(extensions::Window {
        frames: 39,
        overlap: 22,
        blend: "average".into(),
    });
    s.format = "mp4".into();
    s.export = Some(options("h264", 30000));
    let second = st.enqueue(s.clone()).unwrap();
    s.extensions.window = None;
    s.prompt = "雨后池塘，一片绿叶随水面飘动。".into();
    let third = st.enqueue(s).unwrap();
    let studio = st.clone();
    let t = thread::spawn(move || studio.run());
    let start = Instant::now();
    let mut preview = false;
    let mut last = String::new();
    println!("workspace {}", data.display());
    loop {
        let jobs = st.lock().jobs.clone();
        preview |= jobs
            .iter()
            .any(|j| j.id == first && j.preview.as_ref().is_some_and(|path| path.is_file()));
        let Some(job) = jobs.iter().rev().find(|j| j.active()) else {
            break;
        };
        let stage = format!(
            "{} {} {}/{}",
            job.id, job.progress.stage, job.progress.step, job.progress.total
        );
        if stage != last {
            println!("{}s {stage}", start.elapsed().as_secs());
            last = stage
        }
        if job.id == third && job.status == "running" && job.progress.stage != "正在启动" {
            st.action("cancel", third).unwrap();
        }
        if start.elapsed() > Duration::from_secs(600) {
            st.close();
            panic!("timeout")
        }
        thread::sleep(Duration::from_millis(150));
    }
    st.close();
    t.join().unwrap();
    let mut pids = vec![];
    for j in st.lock().jobs.iter().rev() {
        let log = fs::read_to_string(st.log(j.id)).unwrap();
        pids.push(log.lines().find(|l| l.contains("PID ")).unwrap().to_owned());
        println!(
            "{} {} {} {} {}",
            j.id,
            j.status,
            j.output.display(),
            j.error,
            pids.last().unwrap()
        );
        if j.id == first || j.id == second {
            assert_eq!(j.status, "done");
            assert!(j.output.is_file());
        } else {
            assert_eq!(j.status, "cancelled");
            assert!(!j.output.exists());
        }
        assert!(!log.contains("回退单进程"));
    }
    assert!(pids.windows(2).all(|p| p[0] == p[1]));
    assert!(preview);
    assert!(fs::read_dir(data.join("cache")).unwrap().next().is_none());
}
fn asset(kind: &str) -> Asset {
    Asset {
        kind: kind.into(),
        path: PathBuf::from(format!("{}.png", kind)),
        scale: 1.0,
        embedded: false,
    }
}
fn args(s: &Spec) -> Vec<String> {
    let paths = Paths::defaults(Path::new("."));
    let caps=extensions::Capabilities::parse("-t -l -g --ram-budget --vram-budget --rough-mode --kv-cache-mib --lora-scale --reference-short-edge --reference-video-short-edge");
    s.command(&paths, Path::new("a.webm"), Path::new("cache"), None, &caps)
        .get_args()
        .map(|x| x.to_string_lossy().into_owned())
        .collect()
}
#[test]
fn cli_keeps_one_prompt_and_omits_auto_options() {
    let mut s = spec();
    s.steps = 0;
    assert!(s.validate().is_ok());
    let a = args(&s);
    assert!(a.contains(&s.prompt));
    assert!(!a.contains(&"-g".into()) && !a.contains(&"-l".into()));
    assert!(!a.contains(&"-i".into()) && !a.contains(&"--preview-dir".into()));
}
#[test]
fn dimensions_and_frame_grid() {
    let mut s = spec();
    for n in [22, 39, 56, 73, 124, 345] {
        s.frames = n;
        assert!(s.validate().is_ok());
    }
    for n in [0, 21, 24, 344, 346, 362, 719, 736, 1450] {
        s.frames = n;
        assert!(s.validate().is_err());
    }
    s.frames = 124;
    for n in [0, 31, 33, 4097] {
        s.width = n;
        assert!(s.validate().is_err());
    }
    s.width = 4096;
    assert!(s.validate().is_ok());
    s.format = "../../b".into();
    assert!(s.validate().is_err());
}
#[test]
fn keyframes_match_adjacent_pairs_and_keep_last_only() {
    let mut s = spec();
    s.mode = "fl2va".into();
    assert!(s.validate().is_err());
    s.assets = vec![asset("last")];
    assert!(args(&s).contains(&"--last-image".into()));
    s.assets = vec![
        asset("image"),
        asset("image"),
        asset("image"),
        asset("last"),
        asset("audio"),
    ];
    let a = args(&s);
    assert_eq!(a.iter().filter(|k| *k == "-i").count(), 3);
    assert_eq!(a.iter().filter(|k| *k == "-f").count(), 3);
    assert_eq!(a.iter().filter(|k| *k == "-p").count(), 1);
    assert!(a.contains(&"--reference-audio".into()));
}
#[test]
fn ordered_references_and_lora() {
    let mut s = spec();
    s.mode = "ref2va".into();
    s.gpu = 0;
    s.assets = vec![
        asset("audio"),
        asset("image"),
        asset("video"),
        asset("lora"),
    ];
    let a = args(&s);
    assert!(a.windows(6).any(|v| v
        == [
            "--reference-audio",
            "audio.png",
            "-i",
            "image.png",
            "--reference-video",
            "video.png"
        ]));
    assert!(a
        .windows(4)
        .any(|v| v == ["--lora", "lora.png", "--lora-scale", "1"]));
    s.assets = vec![asset("image"); 10];
    assert!(s.validate().unwrap_err().contains("最多"));
}
#[test]
fn real_progress_lines() {
    let mut p = Progress::default();
    p.read("[0 NVIDIA GeForce RTX 5080]  queueC=2[8]  queueT=1[2]");
    p.read("Estimated selected peak RAM 16258 MiB, VRAM 11249 MiB");
    p.read("loading text_encoder/text_encoder");
    assert_eq!(p.stage, "文本编码");
    p.read("DiT load 79.56 s");
    p.read("packed rows 18 text + 280 video + 74 audio");
    p.read("DiT 3/49 21.58 s");
    assert_eq!((p.step, p.total), (3, 49));
    assert!(p.device.contains("5080") && p.peak.contains("11249"));
    p.read("DiT 49/0");
    assert_eq!(p.total, 49);
    p.read("DiT total 93.70 s");
    assert_eq!(p.stage, "音视频解码");
    p.read("FL2VA segment 2/3");
    assert_eq!((p.segment, p.step), (2, 0));
}
fn fixture(name: &str) -> (Arc<Studio>, PathBuf) {
    let root = std::env::temp_dir().join(format!("h3-test-{}-{name}", std::process::id()));
    for dir in [
        "engine",
        "models/h3/text_encoder",
        "data/logs",
        "data/cache",
    ] {
        fs::create_dir_all(root.join(dir)).unwrap()
    }
    fs::write(
        root.join("models/h3/text_encoder/text_encoder.ncnn.param"),
        b"test",
    )
    .unwrap();
    let path = root.join("engine").join(binary());
    if let Ok(helper) = std::env::var("H3_TEST_HELPER") {
        fs::copy(helper, path).unwrap();
    } else {
        fs::write(path, []).unwrap();
    }
    (Studio::load(&root, root.join("data")), root)
}
#[test]
fn snapshots_resume_and_cancel() {
    let (st, root) = fixture("restore");
    st.action("pause", 0).unwrap();
    let id = st.enqueue(spec()).unwrap();
    let reloaded = Studio::load(&root, root.join("data"));
    assert!(reloaded.lock().paused);
    reloaded.action("cancel", id).unwrap();
    assert_eq!(reloaded.lock().jobs[0].status, "cancelled");
    assert_eq!(reloaded.lock().jobs[0].spec.prompt, spec().prompt);
    reloaded.action("clear", 0).unwrap();
    assert!(reloaded.lock().jobs.is_empty());
    fs::remove_dir_all(root).unwrap();
}
#[test]
#[ignore = "Run test.ps1 to build the subprocess fixture"]
fn worker_serializes_cancels_and_recovers() {
    let (st, root) = fixture("worker");
    let mut s = spec();
    s.prompt = "stall".into();
    let first = st.enqueue(s.clone()).unwrap();
    s.prompt = "fail".into();
    let bad = st.enqueue(s).unwrap();
    let last = st.enqueue(spec()).unwrap();
    let worker = st.clone();
    let t = thread::spawn(move || worker.run());
    let wait = |id, status: &str| {
        let start = Instant::now();
        loop {
            if st
                .lock()
                .jobs
                .iter()
                .any(|j| j.id == id && j.status == status)
            {
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "{:?}",
                st.lock().jobs
            );
            thread::sleep(Duration::from_millis(50))
        }
    };
    wait(first, "running");
    let start = Instant::now();
    loop {
        if let Some(p) = st
            .lock()
            .jobs
            .iter()
            .find(|j| j.id == first)
            .unwrap()
            .preview
            .clone()
        {
            assert!(p.ends_with("step_01.png") && p.is_file());
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(6),
            "missing live preview"
        );
        thread::sleep(Duration::from_millis(100));
    }
    wait(last, "queued");
    st.action("cancel", first).unwrap();
    wait(first, "cancelled");
    wait(bad, "failed");
    wait(last, "done");
    assert_eq!(st.lock().jobs[0].progress.step, 1);
    assert!(st.lock().jobs[1].error.contains("test failure"));
    st.close();
    t.join().unwrap();
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn matroska_audio_track_numbering() {
    let p = std::env::temp_dir().join(format!("track-{}.webm", std::process::id()));
    for (bytes, expected) in [
        (&b"\x86\x86A_OPUS"[..], true),
        (&b"\x86\x90A_PCM/INT/LIT"[..], true),
        (&b"\x86\x85V_VP9 No A_OPUS"[..], false),
    ] {
        fs::write(&p, bytes).unwrap();
        assert_eq!(embedded_audio(&p), expected);
    }
    fs::remove_file(p).unwrap();
}
fn options(codec: &str, fps: u32) -> export::Export {
    export::Export {
        fx: Default::default(),
        resize: None,
        encoder: export::Encoder::Cpu,
        cbr: false,
        codec: codec.into(),
        fps,
        quality: 18,
        bitrate: 0,
        gop: 24,
        speed: 1,
        depth: 8,
        audio: 192,
        profile: 2,
        motion: export::Motion::Off,
        flow_quality: export::FlowQuality::Medium,
        fallback: false,
        nvdec: false,
        keep: false,
    }
}
#[test]
fn export_guards_and_fractional_rates() {
    let mut s = spec();
    let mut o = options("h264", 29970);
    assert_eq!(o.rate(), (30000, 1001));
    assert_eq!(o.frame_count(&s), 155);
    assert!(o.validate("webm").is_err());
    assert!(o.validate("../mp4").is_err());
    assert!(o.validate("mp4").is_ok());
    o.fps = 0;
    assert!(o.validate("mp4").is_err());
    s.format = "mp4".into();
    assert!(s.validate().is_err());
    s.export = Some(options("hevc", 60000));
    assert_eq!(s.engine_format(), "mkv");
    let mut old = serde_json::to_value(spec()).unwrap();
    old.as_object_mut().unwrap().remove("export");
    assert!(serde_json::from_value::<Spec>(old)
        .unwrap()
        .export
        .is_none());
}
fn sample(dir: &Path) -> (PathBuf, PathBuf) {
    sample_size(dir, "128x96")
}
fn sample_size(dir: &Path, size: &str) -> (PathBuf, PathBuf) {
    let exe = export::ffmpeg(Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()).unwrap();
    let input = dir.join("test.mkv");
    let status = Command::new(&exe)
        .args([
            "-v",
            "error",
            "-y",
            "-filter_threads",
            "1",
            "-f",
            "lavfi",
            "-i",
            &format!("testsrc2=size={size}:rate=24"),
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=660:sample_rate=32000",
            "-t",
            "0.916667",
            "-c:v",
            "libvpx-vp9",
            "-threads",
            "2",
            "-lossless",
            "1",
            "-pix_fmt",
            "gbrp",
            "-c:a",
            "pcm_f32le",
            "-ac",
            "2",
        ])
        .arg(&input)
        .status()
        .unwrap();
    assert!(status.success());
    (exe, input)
}
#[test]
#[ignore = "Requires local FFmpeg"]
fn real_encoders() {
    let dir = std::env::temp_dir().join(format!("h3-export-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let (exe, input) = sample(&dir);
    for (fmt, codec, fps, audio, depth, motion, bitrate) in [
        ("mp4", "h264", 60000, 192, 8, true, 0),
        ("mov", "hevc", 29970, 128, 10, false, 1200),
        ("mp4", "av1", 30000, 0, 8, false, 0),
        ("webm", "vp9", 25000, 192, 10, false, 0),
        ("mov", "prores", 24000, 192, 10, false, 0),
        ("mkv", "h264", 50000, 192, 8, false, 800),
        ("avi", "mpeg4", 15000, 128, 8, false, 0),
        ("ts", "hevc", 24000, 192, 8, false, 0),
        ("webm", "av1", 59940, 128, 10, false, 0),
        ("mp4", "h264", 120000, 0, 8, false, 0),
    ] {
        let mut s = spec();
        s.frames = 22;
        s.format = fmt.into();
        s.width = 128;
        s.height = 96;
        let mut o = options(codec, fps);
        o.audio = audio;
        o.depth = depth;
        o.motion = if motion {
            export::Motion::Cpu
        } else {
            export::Motion::Off
        };
        o.bitrate = bitrate;
        let out = dir.join(format!("成片 {fps}-{codec}.{fmt}"));
        let result = o
            .command(&s, &exe, &input, &out, &dir, s.generated_size())
            .unwrap()
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{codec} {fmt} {}",
            String::from_utf8_lossy(&result.stderr)
        );
        let verify = Command::new(&exe)
            .args(["-hide_banner", "-threads", "2", "-i"])
            .arg(&out)
            .args([
                "-map",
                "0:v",
                "-fps_mode",
                "passthrough",
                "-progress",
                "pipe:1",
                "-f",
                "null",
                "-",
            ])
            .output()
            .unwrap();
        let info = String::from_utf8_lossy(&verify.stderr);
        let frames = String::from_utf8_lossy(&verify.stdout)
            .lines()
            .filter_map(|l| l.strip_prefix("frame="))
            .last()
            .unwrap()
            .trim()
            .parse::<u64>()
            .unwrap();
        assert!(
            verify.status.success() && info.contains(&format!("Video: {codec}")),
            "{info}"
        );
        assert_eq!(info.contains("Audio:"), audio != 0, "{info}");
        assert_eq!(frames, o.frame_count(&s), "{codec} {fps} {info}");
        eprintln!("verified {fmt} {codec} {fps} mFPS {frames} frames, audio={audio}");
    }
    fs::remove_dir_all(dir).unwrap();
}
#[test]
#[ignore = "Requires fixture and FFmpeg"]
fn export_queue_and_reuse() {
    let (st, root) = fixture("encode");
    let (exe, _) = sample(&root.join("models/h3"));
    let media = root.join("tools/media");
    fs::create_dir_all(&media).unwrap();
    let dest = media.join(exe.file_name().unwrap());
    fs::hard_link(&exe, &dest)
        .or_else(|_| fs::copy(&exe, &dest).map(|_| ()))
        .unwrap();
    let worker = st.clone();
    let t = thread::spawn(move || worker.run());
    let mut s = spec();
    s.frames = 22;
    s.prompt = "encode".into();
    s.width = 128;
    s.height = 96;
    s.format = "mp4".into();
    s.export = Some(options("h264", 30000));
    let wait = |id| {
        let start = Instant::now();
        loop {
            let job = st.lock().jobs.iter().find(|j| j.id == id).unwrap().clone();
            if !job.active() {
                assert_eq!(job.status, "done", "{}", job.error);
                assert!(job.output.is_file());
                assert_eq!(job.encoded, Some(100));
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(20));
            thread::sleep(Duration::from_millis(70))
        }
    };
    let id = st.enqueue(s).unwrap();
    wait(id);
    assert!(st.lock().jobs[0].master.is_none());
    fs::remove_file(root.join("engine").join(binary())).unwrap();
    let second = st
        .reexport(id, "webm".into(), options("vp9", 48000))
        .unwrap();
    wait(second);
    let mut up = options("h264", 24000);
    up.resize = Some(export::Resize {
        method: export::Scaler::Cpu,
        percent: 200,
    });
    let third = st.reexport(second, "mp4".into(), up.clone()).unwrap();
    wait(third);
    assert_eq!(st.lock().jobs[0].source_size, Some([128, 96]));
    let fourth = st.reexport(third, "mp4".into(), up).unwrap();
    wait(fourth);
    assert_eq!(st.lock().jobs[0].source_size, Some([256, 192]));
    st.close();
    t.join().unwrap();
    fs::remove_dir_all(root).unwrap();
}
#[test]
fn encoder_compatibility_and_legacy_jobs() {
    let mut json = serde_json::to_value(options("av1", 24000)).unwrap();
    for k in [
        "encoder",
        "cbr",
        "flow_quality",
        "fallback",
        "nvdec",
        "resize",
    ] {
        json.as_object_mut().unwrap().remove(k);
    }
    json["motion"] = true.into();
    let mut o: export::Export = serde_json::from_value(json).unwrap();
    assert_eq!(o.motion, export::Motion::Cpu);
    assert!(!o.fallback && !o.nvdec);
    assert_eq!(o.encoder_name().unwrap(), "libaom-av1");
    assert!(!o.cbr);
    o.encoder = export::Encoder::Nvenc;
    o.speed = 6;
    o.quality = 63;
    assert!(o.validate("webm").is_ok());
    o.speed = 7;
    assert!(o.validate("mp4").is_err());
    o.speed = 3;
    o.quality = 0;
    assert!(o.validate("mp4").is_err());
    o.quality = 23;
    o.cbr = true;
    assert!(o.validate("mp4").is_err());
    o.bitrate = 3000;
    assert!(o.validate("mp4").is_ok());
    for (codec, format) in [
        ("vp9", "webm"),
        ("prores", "mov"),
        ("mpeg4", "avi"),
        ("h264", "webm"),
        ("av1", "mov"),
    ] {
        o.codec = codec.into();
        assert!(o.validate(format).is_err());
    }
}
#[test]
fn interpolation_and_fallback_policy() {
    use export::{Encoder, Motion};
    let mut o = options("av1", 48000);
    o.motion = Motion::Amd;
    assert!(o.validate_input(24000).is_ok());
    assert!(o.validate_input(30000).is_err());
    let p = Path::new("test");
    let mut s = spec();
    s.format = "mp4".into();
    let has = |o: &export::Export, f: &str| {
        o.command(&s, p, p, p, p, s.generated_size())
            .unwrap()
            .get_args()
            .any(|a| a.to_string_lossy().contains(f))
    };
    assert!(has(&o, "frc_amf=profile=high"));
    assert!(has(&o, "hwdownload,format=nv12"));
    let mut failed = o.clone();
    failed.encoder = Encoder::Nvenc;
    failed.fallback = true;
    assert!(failed
        .retry_software("src: amf\n[vost#0:0/av1_nvenc @ 0x0] Could not open encoder before EOF"));
    assert!(failed.motion == Motion::Cpu && failed.nvenc());
    o.motion = Motion::Nvidia;
    o.fps = 59940;
    assert!(o.validate_input(60000).is_err());
    assert!(has(&o, "fruc_vulkan=fps=60000/1001:perf=medium"));
    assert!(!o.retry_software("fruc_vulkan"));
    o.fallback = true;
    o.nvdec = true;
    o.encoder = Encoder::Nvenc;
    o.quality = 63;
    o.speed = 6;
    assert!(!o.retry_software("No space left on device"));
    assert!(!o.retry_software("已取消"));
    assert!(o.retry_software("av1_nvenc: cannot initialize"));
    assert_eq!(
        (o.motion, o.nvdec, o.encoder),
        (Motion::Nvidia, true, Encoder::Cpu)
    );
    assert!(o.validate("mp4").is_ok());
    assert!(o.retry_software("cuda: decode error"));
    assert!(o.retry_software("fruc_vulkan initialization"));
    assert_eq!((o.motion, o.nvdec), (Motion::Cpu, false));
    assert!(!o.retry_software("failed"));
}
#[test]
#[ignore = "Run test.ps1 to build the subprocess fixture"]
fn motion_retries_only_failed_stage() {
    let (st, root) = fixture("fallback");
    let media = root.join("tools/media");
    fs::create_dir_all(&media).unwrap();
    fs::copy(
        std::env::var("H3_TEST_HELPER").unwrap(),
        media.join(if cfg!(windows) {
            "ffmpeg.exe"
        } else {
            "ffmpeg"
        }),
    )
    .unwrap();
    let mut s = spec();
    s.format = "mp4".into();
    let mut o = options("av1", 60000);
    o.motion = export::Motion::Nvidia;
    o.encoder = export::Encoder::Nvenc;
    o.fallback = true;
    s.export = Some(o);
    let id = st.enqueue(s).unwrap();
    let worker = st.clone();
    let t = thread::spawn(move || worker.run());
    let start = Instant::now();
    let j = loop {
        let j = st.lock().jobs[0].clone();
        if !j.active() {
            break j;
        }
        assert!(start.elapsed() < Duration::from_secs(12));
        thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(j.status, "done", "{}", j.error);
    assert_eq!(j.spec.export.unwrap().motion, export::Motion::Nvidia);
    let used = j.actual_export.unwrap();
    assert!(used.nvenc() && used.motion == export::Motion::Cpu);
    assert_eq!(fs::read(j.output).unwrap(), b"retry ok");
    let log = fs::read_to_string(st.log(id)).unwrap();
    assert_eq!(log.matches("DiT 1/2").count(), 1);
    assert_eq!(log.matches("回退重试").count(), 1);
    st.close();
    t.join().unwrap();
    fs::remove_dir_all(root).unwrap();
}
#[test]
fn nvenc_arguments_are_explicit() {
    let mut s = spec();
    s.format = "mp4".into();
    let path = Path::new("test");
    for (codec, name) in [
        ("av1", "av1_nvenc"),
        ("h264", "h264_nvenc"),
        ("hevc", "hevc_nvenc"),
    ] {
        let mut o = options(codec, 60000);
        o.encoder = export::Encoder::Nvenc;
        o.depth = 10;
        o.speed = 6;
        for (bitrate, cbr) in [(0, false), (3200, false), (5800, true)] {
            o.bitrate = bitrate;
            o.cbr = cbr;
            let cmd = o
                .command(&s, path, path, path, path, s.generated_size())
                .unwrap();
            let args = cmd
                .get_args()
                .map(|s| s.to_str().unwrap())
                .collect::<Vec<_>>();
            let has = |a, b| args.windows(2).any(|w| w == [a, b]);
            assert!(has("-c:v", name) && has("-pix_fmt", "p010le") && has("-preset", "p7"));
            assert!(has("-rc", if cbr { "cbr" } else { "vbr" }));
            assert_eq!(has("-cq", "18"), bitrate == 0);
            assert_eq!(args.contains(&"-maxrate"), cbr);
            assert_eq!(has("-tag:v", "hvc1"), codec == "hevc");
            assert!(!args
                .iter()
                .any(|k| matches!(*k, "-cpu-used" | "-crf" | "-x265-params" | "-row-mt")));
        }
    }
}
#[test]
#[ignore = "Use test.ps1 -Nvenc on a compatible GPU"]
fn hardware_nvenc() {
    let dir = std::env::temp_dir().join(format!("h3-hardware-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let (exe, input) = sample_size(&dir, "320x192");
    let mut s = spec();
    s.frames = 22;
    s.format = "mp4".into();
    s.width = 320;
    s.height = 192;
    let mut failures = vec![];
    for (codec, depth, bitrate, cbr) in [
        ("av1", 10, 0, false),
        ("hevc", 10, 1600, false),
        ("h264", 8, 1500, true),
        ("h264", 10, 0, false),
    ] {
        let mut o = options(codec, 24000);
        o.encoder = export::Encoder::Nvenc;
        o.speed = 3;
        o.depth = depth;
        o.bitrate = bitrate;
        o.cbr = cbr;
        let out = dir.join(format!("nvenc-{codec}-{depth}.mp4"));
        let status = o
            .command(&s, &exe, &input, &out, &dir, s.generated_size())
            .unwrap()
            .output()
            .unwrap();
        if !status.status.success() {
            failures.push(format!(
                "{codec} {depth} bit {}",
                String::from_utf8_lossy(&status.stderr)
            ));
            continue;
        }
        let check = Command::new(&exe)
            .args(["-hide_banner", "-threads", "1", "-i"])
            .arg(&out)
            .args(["-map", "0:v", "-progress", "pipe:1", "-f", "null", "-"])
            .output()
            .unwrap();
        let info = String::from_utf8_lossy(&check.stderr);
        let stream = info
            .lines()
            .find(|l| l.contains("Video:"))
            .unwrap_or_default();
        assert!(
            check.status.success() && stream.contains(&format!("Video: {codec}")),
            "{info}"
        );
        assert!(
            stream.contains(if depth == 10 {
                "yuv420p10le"
            } else {
                "yuv420p("
            }),
            "{info}"
        );
        assert!(String::from_utf8_lossy(&check.stdout)
            .lines()
            .any(|s| s.trim() == "frame=22"));
        eprintln!("{} {stream}", o.encoder_name().unwrap());
    }
    fs::remove_dir_all(dir).unwrap();
    assert!(failures.is_empty(), "{failures:?}");
}
#[test]
#[ignore = "Use test.ps1 -OpticalFlow on a compatible NVIDIA GPU"]
fn hardware_optical_flow() {
    let dir = std::env::temp_dir().join(format!("h3-flow-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let (exe, input) = sample_size(&dir, "320x192");
    let mut s = spec();
    s.frames = 22;
    s.width = 320;
    s.height = 192;
    s.format = "mp4".into();
    let first = dir.join("flow-av1.mp4");
    for (src, out, codec, rate, depth, dec, enc) in [
        (
            &input,
            first.clone(),
            "av1",
            60000,
            10,
            false,
            export::Encoder::Nvenc,
        ),
        (
            &input,
            dir.join("ntsc.mp4"),
            "h264",
            59940,
            8,
            false,
            export::Encoder::Cpu,
        ),
        (
            &first,
            dir.join("decode.mp4"),
            "hevc",
            120000,
            10,
            true,
            export::Encoder::Nvenc,
        ),
    ] {
        let mut o = options(codec, rate);
        o.encoder = enc;
        o.nvdec = dec;
        o.depth = depth;
        o.motion = export::Motion::Nvidia;
        let r = o
            .command(&s, &exe, src, &out, &dir, s.generated_size())
            .unwrap()
            .output()
            .unwrap();
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
        let check = Command::new(&exe)
            .args(["-hide_banner", "-threads", "2", "-i"])
            .arg(&out)
            .args([
                "-map",
                "0:v",
                "-fps_mode",
                "passthrough",
                "-f",
                "framemd5",
                "-",
            ])
            .output()
            .unwrap();
        let info = String::from_utf8_lossy(&check.stderr);
        assert!(
            check.status.success()
                && info.contains(&format!("Video: {codec}"))
                && info.contains("Audio: aac"),
            "{info}"
        );
        let hashes = String::from_utf8_lossy(&check.stdout);
        let fps_label = match rate {
            59940 => "59.94 fps",
            60000 => "60 fps",
            120000 => "120 fps",
            _ => unreachable!(),
        };
        assert!(
            info.lines()
                .find(|l| l.contains("Video:"))
                .unwrap()
                .contains(fps_label),
            "{info}"
        );
        let frames = hashes
            .lines()
            .filter(|l| l.starts_with("0,"))
            .collect::<Vec<_>>();
        assert_eq!(frames.len() as u64, o.frame_count(&s), "{info}");
        let unique = frames
            .iter()
            .filter_map(|l| l.split(',').last())
            .collect::<std::collections::HashSet<_>>()
            .len();
        assert!(unique > 22);
        eprintln!(
            "{} NVDEC={dec}, {rate} mFPS, {} frames, {unique} distinct",
            o.encoder_name().unwrap(),
            frames.len()
        );
    }
    fs::remove_dir_all(dir).unwrap();
}
