use std::{
    env, fs,
    io::{self, BufRead, Write},
    thread,
    time::Duration,
};

fn serve() {
    let mut input = io::stdin().lock().lines();
    println!("H3_SERVE_READY");
    io::stdout().flush().unwrap();
    while let Some(Ok(line)) = input.next() {
        if line == "QUIT" {
            return;
        }
        let n: usize = line.strip_prefix("RUN ").unwrap().parse().unwrap();
        let args: Vec<_> = input
            .by_ref()
            .take(n)
            .map(|line| {
                let s = line.unwrap();
                let mut chars = s.chars();
                let mut value = String::new();
                while let Some(c) = chars.next() {
                    value.push(if c == '\\' {
                        match chars.next().unwrap() {
                            'r' => '\r',
                            'n' => '\n',
                            c => c,
                        }
                    } else {
                        c
                    });
                }
                value
            })
            .collect();
        let value = |s| &args[args.iter().position(|a| a == s).unwrap() + 1];
        let dst = value("-o");
        match value("-p").as_str() {
            "disconnect" => {
                fs::write(dst, b"partial").unwrap();
                return;
            }
            "reject" => println!("H3_SERVE_ERR refused"),
            "stall" => {
                eprintln!("loading text_encoder");
                thread::sleep(Duration::from_secs(20));
            }
            text => {
                eprintln!("DiT[MD warmup win 1/2, beat 1/1] 1.20 s");
                fs::write(
                    dst,
                    format!("{}\n{}\n{text}", std::process::id(), value("-m")),
                )
                .unwrap();
                println!("H3_SERVE_OK");
            }
        }
        io::stdout().flush().unwrap();
    }
}
fn main() {
    let args: Vec<_> = env::args().collect();
    if args.get(1).is_some_and(|arg| arg == "--serve") {
        return serve();
    }
    if args.get(1).is_some_and(|arg| arg == "-h") {
        eprintln!("-m -p -o -s -f -r -l -t t2va fl2va ref2va -i -g --ram-budget --vram-budget --rough-mode --kv-cache-mib");
        eprintln!("--preview-dir DIR --serve --draft-scale --draft-steps --sparse-attn --md-window --md-overlap --md-blend --strict-vram --latent-upscaler --upscale-size --upscale-scale");
        return;
    }
    let value = |s| &args[args.iter().position(|a| a == s).unwrap() + 1];
    if args.iter().any(|a| a=="framecrc"){
        let (codec, fps, total) = if value("-i").contains(".partial.") {("av1",60,310)} else {("vp9",24,124)};
        eprintln!("Video: {codec}, yuv420p, 832x480, {fps} fps");
        println!("#tb 0: 1/{fps}\n#dimensions 0: 832x480\n#codec_id 0: {codec}");
        for i in 0..total { println!("0, {i}, {i}, 1, 100, 0x0"); }
        return;
    }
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
            assert!(value("-o").ends_with(".render.mkv"));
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
        _ => {
            assert!(!std::path::Path::new(value("-o")).exists());
            fs::write(value("-o"), b"queue test marker").unwrap()
        }
    }
}
