use std::{env, fs, thread, time::Duration};
fn main() {
    let args: Vec<_> = env::args().collect();
    if args.get(1).is_some_and(|arg| arg == "-h") {
        eprintln!("--preview-dir DIR");
        return;
    }
    let value = |s| &args[args.iter().position(|a| a == s).unwrap() + 1];
    if args.iter().any(|a| a == "-vf") {
        let target = args.last().unwrap();
        if value("-vf").contains("fruc_vulkan") {
            fs::write(target, b"incomplete").unwrap();
            eprintln!("fruc_vulkan: optical flow not supported");
            std::process::exit(1)
        }
        assert!(value("-vf").contains("minterpolate"));
        assert_eq!(value("-c:v"), "av1_nvenc");
        assert!(!std::path::Path::new(target).exists());
        fs::write(target, b"retry ok").unwrap();
        return;
    }
    eprintln!("loading text_encoder/text_encoder");
    if args.iter().any(|arg| arg == "--preview-dir") {
        let frames = std::path::Path::new(value("--preview-dir"));
        fs::write(
            frames.join("step_01.png"),
            include_bytes!("../studio/icons/icon.png"),
        )
        .unwrap();
    }
    eprintln!("DiT 1/2 0.27 s");
    match value("-p").as_str() {
        "encode" => {
            assert!(value("-o").ends_with(".source.mkv"));
            fs::copy(
                std::path::Path::new(value("-m")).join("test.mkv"),
                value("-o"),
            )
            .unwrap();
        }
        "stall" => thread::sleep(Duration::from_secs(20)),
        "fail" => {
            eprintln!("test failure");
            std::process::exit(1)
        }
        _ => fs::write(value("-o"), b"queue test marker").unwrap(),
    }
}
