use super::*;
use export::{source::Source, Decoder, Encoder, Hdr, Motion, Resize, Scaler};
#[test]
#[ignore = "requires H3_MEDIA_VERIFY fixtures and RTX VFX"]
fn real_enhancement() {
    let Some(testdir) = std::env::var_os("H3_MEDIA_VERIFY") else {
        return;
    };
    let dir = PathBuf::from(testdir);
    let src = dir.join(std::env::var("H3_SOURCE").unwrap_or("街区 短片.mp4".into()));
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let data = dir.join("qa");
    fs::create_dir_all(data.join("cache")).unwrap();
    fs::create_dir_all(data.join("logs")).unwrap();
    let refresh = std::env::var_os("H3_REPROBE").is_some();
    let checkpoint = data.join("cache/export-codecs.json");
    let saw_codecs = std::cell::Cell::new(false);
    let cat = export::probe::probe_catalog(root, &data, refresh, &|| true, &|partial, stage| {
        if stage == "检测视频滤镜" {
            let saved: export::probe::Catalog =
                serde_json::from_slice(&fs::read(&checkpoint).unwrap()).unwrap();
            assert_eq!(saved.stamp, partial.stamp);
            for (device, previous) in partial.devices.iter().zip(&saved.devices) {
                assert_eq!(device.encoders, previous.encoders);
                assert_eq!(device.decoders, previous.decoders);
                assert!(
                    device.scalers.is_empty() && device.motion.is_empty() && device.hdr.is_empty()
                );
            }
            saw_codecs.set(true);
        }
    })
    .unwrap();
    assert!(!refresh || saw_codecs.get());
    assert!(!checkpoint.exists());
    let cached = export::probe::probe_catalog(root, &data, false, &|| true, &|_, _| {
        panic!("unchanged hardware should use the completed probe");
    })
    .unwrap();
    assert_eq!(cat.stamp, cached.stamp);
    for d in &cat.devices {
        eprintln!(
            "{} {:?} {:?} {:?} {:?} {:?}",
            d.name, d.encoders, d.decoders, d.scalers, d.motion, d.hdr
        );
    }
    let run = dir.join(format!("run-{}", std::process::id()));
    fs::create_dir_all(run.join("logs")).unwrap();
    fs::create_dir_all(run.join("cache")).unwrap();
    fs::copy(
        data.join("cache/export-devices.json"),
        run.join("cache/export-devices.json"),
    )
    .unwrap();
    let input = Source::read(&export::ffmpeg(root).unwrap(), &src, &run, || true).unwrap();
    let studio = Studio::load(root, run.clone());
    let mut s = spec();
    s.frames = input.frames as u32;
    s.width = input.size[0];
    s.height = input.size[1];
    s.format = "mp4".into();
    s.export = Some(options("h264", 24000));
    {
        let mut st = studio.lock();
        st.paths.output = run.clone();
        let paths = st.paths.clone();
        st.jobs.push(queue::Job {
            id: 1,
            spec: s,
            paths,
            output: src,
            status: "done".into(),
            progress: Default::default(),
            started: 0,
            ended: 0,
            error: String::new(),
            preview: None,
            source: None,
            master: None,
            encoded: None,
            actual_export: None,
            source_fps: None,
            source_size: None,
            fallback_reasons: vec![],
            target_frames: None,
        });
    }
    let st = studio.clone();
    let worker = thread::spawn(move || st.run());
    let cases = [
        ("plain", 24000, Motion::Off, None, Hdr::Off),
        ("cpu", 48000, Motion::Cpu, Some(Scaler::Cpu), Hdr::Off),
        ("vsr", 24000, Motion::Off, Some(Scaler::Vfx), Hdr::Off),
        ("vfg", 48000, Motion::Vfx, None, Hdr::Off),
        ("smooth", 60000, Motion::Vfx, None, Hdr::Off),
        ("fraction", 59940, Motion::Vfx, None, Hdr::Off),
        ("truehdr", 24000, Motion::Off, None, Hdr::Vfx),
        ("full", 60000, Motion::Vfx, Some(Scaler::Vfx), Hdr::Vfx),
        ("vulkan", 24000, Motion::Off, None, Hdr::Vulkan),
        ("lut", 24000, Motion::Off, None, Hdr::Cpu),
        ("auto", 60000, Motion::Auto, Some(Scaler::Auto), Hdr::Auto),
        ("failure", 24000, Motion::Off, None, Hdr::Off),
        ("single", 24000, Motion::Off, Some(Scaler::Vpl), Hdr::Off),
        ("hdrfail", 24000, Motion::Off, None, Hdr::Vfx),
        ("preflight", 24000, Motion::Off, Some(Scaler::Amd), Hdr::Off),
        ("strict", 24000, Motion::Off, None, Hdr::Off),
        ("cancel", 60000, Motion::Vfx, Some(Scaler::Vfx), Hdr::Vfx),
    ];
    let mut failures = vec![];
    for (name, fps, motion, scale, hdr) in cases {
        if let Ok(choice) = std::env::var("H3_CASES") {
            if !choice.split(',').any(|v| v == name) {
                continue;
            }
        }
        let mut o = options(if hdr == Hdr::Off { "h264" } else { "hevc" }, fps);
        o.depth = if hdr == Hdr::Off { 8 } else { 10 };
        o.motion = motion;
        o.fx.hdr = hdr;
        o.resize = scale.map(|method| Resize {
            method,
            percent: 200,
        });
        o.speed = 1;
        if !matches!(name, "plain" | "cpu" | "lut") {
            o.encoder = Encoder::Nvenc;
            o.fx.decoder = Decoder::Nvdec;
        }
        if name == "fraction" {
            o.audio = 0;
        }
        if name == "auto" {
            o.fx.decoder = Decoder::Auto;
            o.encoder = Encoder::Auto;
        }
        if matches!(name, "failure" | "strict") {
            o.fx.decoder = Decoder::Amf;
            o.encoder = Encoder::Qsv;
            o.fallback = name == "failure";
        }
        if matches!(name, "single" | "hdrfail" | "preflight") {
            o.fallback = true;
            if name == "hdrfail" {
                o.encoder = Encoder::Qsv;
                o.fx.strict_hdr = true;
            }
            if name == "preflight" {
                o.fx.device = cat
                    .devices
                    .iter()
                    .find(|d| d.vendor == "nvidia")
                    .unwrap()
                    .id
                    .clone();
            }
        }
        let id = studio.reexport(1, "mp4".into(), o.clone()).unwrap();
        let start = Instant::now();
        let j = loop {
            let job = studio.lock().jobs[0].clone();
            if !job.active() {
                break job;
            }
            if name == "cancel"
                && job.encoded.is_some()
                && start.elapsed() > Duration::from_millis(650)
                && job.status == "running"
            {
                studio.action("cancel", id).unwrap();
            }
            if start.elapsed() > Duration::from_secs(200) {
                studio.action("cancel", id).unwrap();
                break job;
            }
            thread::sleep(Duration::from_millis(60));
        };
        eprintln!(
            "{name} {id} {:.2}s {} {:?} {} {:?}",
            start.elapsed().as_secs_f64(),
            j.status,
            j.target_frames,
            j.error,
            j.fallback_reasons
        );
        let expected = match name {
            "cancel" => "cancelled",
            "strict" => "failed",
            _ => "done",
        };
        if j.status != expected
            || j.output.with_extension("partial.mp4").exists()
            || j.spec.export.as_ref().unwrap().encoder != o.encoder
        {
            failures.push(name);
            continue;
        }
        if name == "failure" && !j.actual_export.as_ref().is_some_and(|o| !o.gpu()) {
            failures.push(name);
        }
        if matches!(name, "single" | "preflight")
            && !j.actual_export.as_ref().is_some_and(|o| {
                o.encoder == Encoder::Nvenc
                    && o.decoder() == Decoder::Nvdec
                    && o.resize.unwrap().method == Scaler::Cpu
            })
        {
            failures.push(name);
        }
        if name == "hdrfail"
            && !j
                .actual_export
                .as_ref()
                .is_some_and(|o| o.encoder == Encoder::Cpu && o.fx.hdr == Hdr::Vfx && o.depth == 10)
        {
            failures.push(name);
        }
        if expected == "done" {
            let dst = run.join(format!("{name}.mp4"));
            fs::copy(&j.output, &dst).unwrap();
            let info = Source::read(&export::ffmpeg(root).unwrap(), &dst, &run, || true).unwrap();
            assert_eq!(info.frames, o.frame_count(&j.spec));
            assert_eq!(info.size, o.output_size(input.size).unwrap());
        }
    }
    studio.close();
    worker.join().unwrap();
    eprintln!("Outputs {}", run.display());
    assert!(failures.is_empty(), "{failures:?}");
}

#[test]
fn vendor_codec_rate_control_and_legacy_decoder() {
    for encoder in [Encoder::Amf, Encoder::Qsv] {
        for codec in ["h264", "hevc", "av1"] {
            let mut s = spec();
            s.format = "mp4".into();
            for (bitrate, cbr) in [(0, false), (2000, true), (3000, false)] {
                let mut o = options(codec, 48000);
                o.encoder = encoder;
                o.bitrate = bitrate;
                o.cbr = cbr;
                let path = Path::new("fixture");
                let cmd = o
                    .command(&s, path, path, path, path, s.generated_size())
                    .unwrap();
                let args = cmd
                    .get_args()
                    .map(|v| v.to_string_lossy())
                    .collect::<Vec<_>>()
                    .join(" ");
                assert!(args.contains(o.encoder_name().unwrap()));
                assert!(!args.contains("-cq ") && !args.contains("-preset p"));
                if bitrate == 0 {
                    assert!(args.contains(if encoder == Encoder::Qsv {
                        "-global_quality"
                    } else {
                        "-qp_i"
                    }));
                } else {
                    assert!(args.contains("-maxrate"));
                }
                o.depth = 10;
                assert_eq!(o.validate("mp4").is_ok(), codec != "h264");
            }
        }
    }
    let mut old = serde_json::to_value(options("hevc", 24000)).unwrap();
    for key in [
        "device",
        "hdr",
        "decoder",
        "vsr_quality",
        "strict_hdr",
        "peak",
        "strength",
        "vqe",
    ] {
        old.as_object_mut().unwrap().remove(key);
    }
    old["nvdec"] = true.into();
    old["motion"] = "nvidia".into();
    let o: export::Export = serde_json::from_value(old).unwrap();
    assert_eq!(o.decoder(), Decoder::Nvdec);
    assert_eq!(o.motion, Motion::Nvidia);
    assert_eq!(o.fx.hdr, Hdr::Off);
}

#[test]
fn automatic_resolution_prefers_one_card_and_respects_exact_rates() {
    use export::probe::{choose, Catalog, Device};
    let c = Catalog {
        devices: vec![
            Device {
                id: "amd0".into(),
                vendor: "amd".into(),
                encoders: vec!["hevc:10".into()],
                decoders: vec!["h264:8".into()],
                scalers: vec![Scaler::Amd],
                motion: vec![Motion::Amd],
                hdr: vec![Hdr::Vulkan],
                vqe: true,
                ..Default::default()
            },
            Device {
                id: "intel0".into(),
                vendor: "intel".into(),
                encoders: vec!["hevc:10".into()],
                decoders: vec!["h264:8".into()],
                scalers: vec![Scaler::Vpl, Scaler::Qsv],
                motion: vec![Motion::Vpl, Motion::Qsv],
                hdr: vec![Hdr::Vulkan],
                dxgi: 2,
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let src = Source {
        rate: (24, 1),
        codec: "h264".into(),
        ..Default::default()
    };
    for (card, encoder, decoder, motion, scale) in [
        ("amd0", Encoder::Amf, Decoder::Amf, Motion::Amd, Scaler::Amd),
        (
            "intel0",
            Encoder::Qsv,
            Decoder::Qsv,
            Motion::Vpl,
            Scaler::Vpl,
        ),
    ] {
        let mut o = options("hevc", 48000);
        o.depth = 10;
        o.fx.device = card.into();
        o.encoder = Encoder::Auto;
        o.fx.decoder = Decoder::Auto;
        o.fx.hdr = Hdr::Auto;
        o.motion = Motion::Auto;
        o.resize = Some(Resize {
            method: Scaler::Auto,
            percent: 200,
        });
        choose(&mut o, &src, &c).unwrap();
        assert_eq!(
            (
                o.encoder,
                o.decoder(),
                o.motion,
                o.resize.unwrap().method,
                o.fx.hdr
            ),
            (encoder, decoder, motion, scale, Hdr::Vulkan)
        );
        if card == "amd0" {
            o.fps = 59940;
            assert!(o.double_rate((30000, 1001)));
            assert!(!o.double_rate((30, 1)));
            o.fps = 60000;
            assert!(o.validate_input(24000).is_err());
            o.motion = Motion::Auto;
            assert!(choose(&mut o, &src, &c).is_err());
            o.fallback = true;
            choose(&mut o, &src, &c).unwrap();
            assert_eq!(o.motion, Motion::Cpu);
        } else {
            assert_eq!(o.fx.dxgi, 2);
        }
        o.fx.device = "gone".into();
        assert!(choose(&mut o, &src, &c).is_err());
    }
}
#[test]
fn retries_drop_one_stage_at_a_time_and_retain_hdr() {
    for enc in [Encoder::Qsv, Encoder::Amf, Encoder::Nvenc] {
        let mut o = options("hevc", 60000);
        o.fallback = true;
        o.fx.decoder = Decoder::Nvdec;
        o.encoder = enc;
        o.fx.hdr = Hdr::Vfx;
        o.depth = 10;
        o.motion = Motion::Vfx;
        o.fx.vqe = 10;
        o.resize = Some(Resize {
            method: Scaler::Vfx,
            percent: 200,
        });
        for e in ["permission denied", "disk full", "corrupt input", "已取消"] {
            assert!(!o.retry_software(e))
        }
        assert!(o.retry_software("[encode] unavailable"));
        assert_eq!(o.fx.hdr, Hdr::Vfx);
        assert_eq!(o.encoder, Encoder::Cpu);
        assert_eq!(o.motion, Motion::Vfx);
        assert!(o.retry_software("VideoFrameGeneration init"));
        assert_eq!(o.motion, Motion::Cpu);
        assert!(o.retry_software("VideoSuperRes load"));
        assert_eq!(o.resize.unwrap().method, Scaler::Cpu);
        assert!(o.retry_software("vqe_amf"));
        assert_eq!(o.fx.vqe, 0);
        assert!(o.retry_software("TrueHDR"));
        assert_eq!(o.fx.hdr, Hdr::Cpu);
        assert!(o.retry_software("[decode]"));
        assert!(!o.gpu());
        assert!(!o.retry_software("unknown"));
        assert_eq!(o.depth, 10);
        assert_eq!(o.fps, 60000);
    }
    let mut o = options("hevc", 60000);
    o.fx.hdr = Hdr::Cpu;
    assert!(o.validate("mp4").is_err());
    o.depth = 10;
    o.validate("mp4").unwrap();
    o.fx.peak = 2200;
    assert!(o.validate("mp4").is_err());
}
#[test]
fn pq_lut_is_monotone_and_white_is_1000_nits() {
    let mut prev = 0.;
    for i in 0..=255 {
        let p = export::source::expand([i as f64 / 255.; 3]);
        assert!(p[0] >= prev && (p[0] - p[2]).abs() < 1e-6);
        prev = p[0];
    }
    assert!((prev - 0.751827).abs() < 0.001);
}
#[test]
fn no_gpu_auto_and_failure_before_spawn() {
    let mut o = options("h264", 48000);
    o.fx.decoder = Decoder::Auto;
    o.encoder = Encoder::Auto;
    o.resize = Some(Resize {
        method: Scaler::Auto,
        percent: 200,
    });
    o.motion = Motion::Auto;
    o.fallback = true;
    let src = Source {
        size: [320, 192],
        rate: (24, 1),
        duration: 1.,
        frames: 24,
        codec: "h264".into(),
        matrix: 1,
        transfer: 1,
        primaries: 1,
        ..Default::default()
    };
    export::probe::choose(&mut o, &src, &Default::default()).unwrap();
    assert!(!o.gpu());
    let path = Path::new("absent/ffmpeg");
    let cmd = o.pipeline("mp4", path, path, path, path, &src).unwrap();
    let args = format!("{:?}", cmd[0].1);
    for k in [
        "-hwaccel",
        "hwupload",
        "hwdownload",
        "vulkan=",
        "_amf",
        "_qsv",
        "_nvenc",
    ] {
        assert!(!args.contains(k));
    }
    o.motion = Motion::Vpl;
    let err = o.pipeline("mp4", path, path, path, path, &src).unwrap_err();
    assert!(err.contains("[motion]"));
    o.fallback = false;
    assert!(!o.retry_software(&err));
    o.fallback = true;
    assert!(o.retry_software(&err));
    assert!(o.pipeline("mp4", path, path, path, path, &src).is_ok());
}

#[test]
fn amf_and_qsv_graphs_use_vendor_filters_and_drop_all_dependencies_on_retry() {
    let src = Source {
        size: [640, 384],
        rate: (24, 1),
        codec: "h264".into(),
        duration: 1.,
        frames: 24,
        ..Default::default()
    };
    for (encoder, decoder, motion, method, keys) in [
        (
            Encoder::Amf,
            Decoder::Amf,
            Motion::Amd,
            Scaler::Amd,
            [
                "h264_amf",
                "frc_amf",
                "vqe_amf=attenuation=0.20",
                "sr_amf",
                "hevc_amf",
            ],
        ),
        (
            Encoder::Qsv,
            Decoder::Qsv,
            Motion::Qsv,
            Scaler::Qsv,
            ["h264_qsv", "vpp_qsv", "qsv=qs:hw", "scale_qsv", "hevc_qsv"],
        ),
    ] {
        let mut o = options("hevc", 48000);
        o.encoder = encoder;
        o.fx.decoder = decoder;
        o.motion = motion;
        o.fallback = true;
        if encoder == Encoder::Amf {
            o.fx.vqe = 20;
        }
        o.resize = Some(Resize {
            method,
            percent: 200,
        });
        let f = Path::new("fixture");
        let cmd =
            |o: &export::Export| format!("{:?}", o.pipeline("mp4", f, f, f, f, &src).unwrap()[0].1);
        let args = cmd(&o);
        for k in keys {
            assert!(args.contains(k), "{args}");
        }
        for k in ["[motion]", "[scale]", "[decode]", "[encode]"] {
            assert!(o.retry_software(k));
        }
        if encoder == Encoder::Amf {
            assert!(o.retry_software("[vqe]"));
        }
        let clean = cmd(&o);
        for k in [
            "qsv",
            "amf",
            "hwdownload",
            "hwupload",
            "init_hw_device",
            "hwaccel",
        ] {
            assert!(!clean.contains(k));
        }
        assert!(
            clean.contains("libx265")
                && clean.contains("minterpolate")
                && clean.contains("lanczos")
        );
    }
}
#[test]
fn cancel_before_probe_and_reject_vendor_mismatch() {
    let src = Source {
        codec: "h264".into(),
        ..Default::default()
    };
    let mut o = options("h264", 24000);
    o.encoder = Encoder::Auto;
    let p = Path::new("unused");
    assert_eq!(
        export::probe::resolve(&mut o, &src, p, p, &|| false).unwrap_err(),
        "已取消"
    );
    o.fx.decoder = Decoder::Amf;
    let c = export::probe::Catalog {
        devices: vec![export::probe::Device {
            vendor: "intel".into(),
            encoders: vec!["h264:8".into()],
            decoders: vec!["h264:8".into()],
            ..Default::default()
        }],
        ..Default::default()
    };
    assert!(export::probe::choose(&mut o, &src, &c)
        .unwrap_err()
        .contains("[decode]"));
}
