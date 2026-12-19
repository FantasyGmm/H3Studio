use super::*;
use crate::extensions::{Capabilities, Draft, Upscale, Window};

#[test]
fn limited_engines_only_receive_advertised_options() {
    let caps = Capabilities::parse(
        "Usage: h3-ncnn-vulkan -p TEXT -m DIR -o PATH -t t2va -s SIZE -f N -l N -r SEED",
    );
    let mut s = spec();
    assert!(caps.detected && !caps.keyframes && !caps.references);
    caps.validate_spec(&s).unwrap();
    let paths = Paths::defaults(Path::new("."));
    let cmd = s.command(&paths, Path::new("out.webm"), Path::new("."), None, &caps);
    assert!(!cmd
        .get_args()
        .any(|arg| arg.to_string_lossy().starts_with("--")));
    s.vram = 8000;
    assert!(caps.validate_spec(&s).unwrap_err().contains("显存上限"));
    s.vram = 0;
    s.extensions.strict = true;
    assert!(caps.validate_spec(&s).unwrap_err().contains("严格显存"));
    assert!(!Capabilities::parse("file not found").detected);
}

#[test]
fn engines_without_scheduler_control_use_their_own_schedule() {
    let required = "-m -p -o -s -f -r";
    for flag in required.split_whitespace() {
        assert!(!Capabilities::parse(&required.replace(flag, "")).detected);
    }
    let caps = Capabilities::parse(required);
    let mut s = spec();
    assert!(caps.detected);
    assert!(caps.validate_spec(&s).unwrap_err().contains("采样点"));
    s.steps = 0;
    caps.validate_spec(&s).unwrap();
    let paths = Paths::defaults(Path::new("."));
    let cmd = s.command(&paths, Path::new("out.webm"), Path::new("."), None, &caps);
    assert!(!cmd.get_args().any(|arg| arg == "-l"));
}

#[test]
fn new_installs_prefer_bundled_and_saved_external_paths_win() {
    let (st, root) = fixture("bundled");
    let external = st.lock().paths.clone();
    st.set_paths(external.clone()).unwrap();
    let dir = root.join("runtime/h3");
    fs::create_dir_all(&dir).unwrap();
    let exe = dir.join(binary());
    fs::write(&exe, []).unwrap();
    assert_eq!(Paths::defaults(&root).engine, exe);
    let loaded = Studio::load(&root, root.join("data"));
    assert_eq!(loaded.lock().paths.engine, external.engine);
    let mut alt = external.clone();
    alt.engine = root.join(if cfg!(windows) {
        "h3-ncnn-vulkan-legacy.EXE"
    } else {
        "h3-ncnn-vulkan-legacy"
    });
    fs::write(&alt.engine, []).unwrap();
    assert!(alt.engine_file());
    alt.engine = root.join("other.exe");
    fs::write(&alt.engine, []).unwrap();
    assert!(!alt.engine_file());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn old_jobs_and_partial_help_are_safe() {
    let mut json = serde_json::to_value(spec()).unwrap();
    json.as_object_mut().unwrap().remove("extensions");
    let mut s: Spec = serde_json::from_value(json).unwrap();
    assert!(!s.extensions.requires_flags() && !s.extensions.serve);
    assert!(!args(&s)
        .iter()
        .any(|v| v.starts_with("--draft") || v == "--strict-vram"));
    let caps = Capabilities::parse("--preview-dir-old --serve-other --draft-scale --md-window");
    assert!(!caps.serve && !caps.preview());
    s.extensions.serve = true;
    assert!(caps.check(&s.extensions).is_ok());
    s.extensions.draft = Some(Draft {
        scale: 0.5,
        steps: 2,
    });
    assert!(caps.check(&s.extensions).is_err());
    assert!(Capabilities::parse("--draft-scale VALUE\n--draft-steps N")
        .check(&s.extensions)
        .is_ok());
}

#[test]
fn sampling_flags_and_combinations() {
    let mut s = spec();
    s.extensions.strict = true;
    s.extensions.sparse = 2;
    s.extensions.draft = Some(Draft {
        scale: 0.5,
        steps: 3,
    });
    s.extensions.window = Some(Window {
        frames: 39,
        overlap: 22,
        blend: "warmup".into(),
    });
    s.extensions.serve = true;
    assert!(s.validate().is_ok());
    let a = args(&s);
    assert!(!a.iter().any(|x| x == "--serve"));
    assert!(a.iter().any(|x| x == "--strict-vram"));
    for pair in [
        ["--draft-scale", "0.5"],
        ["--draft-steps", "3"],
        ["--sparse-attn", "2"],
        ["--md-window", "39"],
        ["--md-overlap", "22"],
        ["--md-blend", "warmup"],
    ] {
        assert!(a.windows(2).any(|w| w == pair));
    }
    s.steps = 5;
    assert!(s.validate().is_err());
    s.steps = 6;
    assert!(s.validate().is_ok());
    s.frames = 39;
    assert!(s.validate().is_err());
    s.frames = 56;
    s.extensions.window.as_mut().unwrap().overlap = 39;
    assert!(s.validate().is_err());
    s.extensions.window.as_mut().unwrap().overlap = 22;
    s.extensions.window.as_mut().unwrap().blend = "bad".into();
    assert!(s.validate().is_err());
    s.extensions.window = None;
    s.steps = 2;
    assert!(s.validate().is_err());
    s.steps = 0;
    s.extensions.draft.as_mut().unwrap().scale = 1.;
    assert!(s.validate().is_err());
}

#[test]
fn upscale_options_and_model_files() {
    let (_, root) = fixture("scale");
    let mut s = spec();
    s.extensions.upscale = Some(Upscale {
        dir: root.clone(),
        scale: Some(2.),
        size: None,
    });
    assert!(s.validate().unwrap_err().contains("upscaler_in"));
    for stem in ["upscaler_in", "upscaler_out"] {
        for extension in ["bin", "param"] {
            fs::write(root.join(format!("{stem}.ncnn.{extension}")), b"test").unwrap();
        }
    }
    assert!(s.validate().is_ok());
    assert!(args(&s).windows(2).any(|v| v == ["--upscale-scale", "2"]));
    let lora = root.join("dwd.safetensors");
    let header = br#"{"dwd_norm_out.linear.weight":{}}"#;
    fs::write(
        &lora,
        [(header.len() as u64).to_le_bytes().as_slice(), header].concat(),
    )
    .unwrap();
    s.assets = vec![Asset {
        path: lora,
        ..asset("lora")
    }];
    assert!(s.validate().unwrap_err().contains("DWD"));
    s.assets.clear();
    assert!(!args(&s).contains(&"--upscale-size".into()));
    for k in [1., 0., 4.1, 1.001] {
        s.extensions.upscale.as_mut().unwrap().scale = Some(k);
        assert!(s.validate().is_err());
    }
    s.extensions.upscale = Some(Upscale {
        dir: root.clone(),
        scale: Some(2.),
        size: Some([1664, 960]),
    });
    assert!(s.validate().is_err());
    s.extensions.upscale.as_mut().unwrap().scale = None;
    assert!(s.validate().is_ok());
    assert!(args(&s)
        .windows(2)
        .any(|v| v == ["--upscale-size", "1664,960"]));
    assert!(!args(&s).contains(&"--upscale-scale".into()));
    for size in [
        None,
        Some([832, 480]),
        Some([1000, 720]),
        Some([4192, 960]),
        Some([1600, 448]),
    ] {
        s.extensions.upscale.as_mut().unwrap().size = size;
        assert!(s.validate().is_err());
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn progress_handles_draft_preview_and_window_formats() {
    let mut p = Progress::default();
    for (line, stage, n, m) in [
        ("DiT[draft 128x96] 1/3 0.97 s", "草稿", 1, 3),
        ("[PREVIEW] step=2/3 sigma=0.96 path=ignored", "去噪", 2, 3),
        ("DiT[MD pin win 1/2, beat 1/1] 15.73 s", "滑窗", 1, 2),
        (
            "DiT[MD warmup win 2/2 (fl2va-cond), beat 1/1] 1.23 s",
            "滑窗",
            2,
            2,
        ),
        ("DiT[MD warmup polish 9/9] 0.73 s", "滑窗细化", 9, 9),
        ("DiT[MD average 2 wins] 1/9 1.2 s", "滑窗平均", 1, 9),
    ] {
        p.read(line);
        assert_eq!((p.stage.as_str(), p.step, p.total), (stage, n, m));
    }
    assert_eq!(p.seconds, 1.2);
    p.read("latent upscaler 3D: 16x10 -> 32x20");
    assert_eq!(p.stage, "潜空间超分");
}

#[test]
#[ignore = "Run test.ps1 to compile the worker fixture"]
fn worker_switches_models_handles_errors_and_releases_cache() {
    let (st, root) = fixture("常驻");
    let mut s = spec();
    s.extensions.serve = true;
    s.extensions.draft = Some(Draft {
        scale: 0.5,
        steps: 1,
    });
    s.prompt = "中文\n\\n和换行\r\n结束".into();
    let first = st.enqueue(s.clone()).unwrap();
    let repeat = st.enqueue(s.clone()).unwrap();
    let mut paths = st.lock().paths.clone();
    paths.model = root.join("模型 二");
    fs::create_dir_all(paths.model.join("text_encoder")).unwrap();
    fs::write(
        paths.model.join("text_encoder/text_encoder.ncnn.param"),
        b"test",
    )
    .unwrap();
    st.set_paths(paths.clone()).unwrap();
    let second = st.enqueue(s.clone()).unwrap();
    let old = Studio::load(&root, root.join("data"));
    assert!(old.lock().paused);
    assert_eq!(
        old.lock().jobs[0]
            .spec
            .extensions
            .draft
            .as_ref()
            .unwrap()
            .steps,
        1
    );
    s.prompt = "disconnect".into();
    let crash = st.enqueue(s.clone()).unwrap();
    s.prompt = "reject".into();
    let error = st.enqueue(s.clone()).unwrap();
    s.prompt = "stall".into();
    let stalled = st.enqueue(s.clone()).unwrap();
    s.prompt = "recovered".into();
    let last = st.enqueue(s).unwrap();
    let worker = st.clone();
    let t = thread::spawn(move || worker.run());
    let job = |id| st.lock().jobs.iter().find(|j| j.id == id).unwrap().clone();
    let read = |id| fs::read_to_string(job(id).output).unwrap();
    let start = Instant::now();
    while job(stalled).progress.stage != "文本编码" {
        assert!(start.elapsed() < Duration::from_secs(15));
        thread::sleep(Duration::from_millis(30));
    }
    st.action("pause", 0).unwrap();
    st.action("cancel", stalled).unwrap();
    while job(stalled).active() {
        assert!(start.elapsed() < Duration::from_secs(18));
        thread::sleep(Duration::from_millis(30));
    }
    assert_eq!(job(last).status, "queued");
    st.action("resume", 0).unwrap();
    while job(last).active() {
        assert!(start.elapsed() < Duration::from_secs(22));
        thread::sleep(Duration::from_millis(30));
    }
    st.close();
    t.join().unwrap();
    assert_eq!(read(first), read(repeat));
    assert!(read(first).ends_with("中文\n\\n和换行\r\n结束"));
    assert!(read(second).contains(paths.model.to_str().unwrap()));
    assert_ne!(read(first).lines().next(), read(second).lines().next());
    assert_eq!(read(crash), "queue test marker");
    assert!(fs::read_to_string(st.log(crash))
        .unwrap()
        .contains("回退单进程"));
    assert!(job(error).error.contains("refused") && !job(error).output.exists());
    assert_eq!(job(stalled).status, "cancelled");
    assert_eq!(job(last).status, "done");
    assert_eq!(fs::read_dir(st.data.join("cache")).unwrap().count(), 0);
    fs::remove_dir_all(root).unwrap();
}
