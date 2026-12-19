use super::*;
use std::{
    fs,
    io::{Read, Write},
    process::Stdio,
    thread,
    time::{Duration, Instant},
};

pub fn process(exe: &Path, cache: &Path) -> Command {
    let mut cmd = Command::new(exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08004000);
    }
    cmd.current_dir(cache);
    for key in ["TEMP", "TMP", "TMPDIR", "CUDA_CACHE_PATH", "XDG_CACHE_HOME"] {
        cmd.env(key, cache);
    }
    if let Some(parent) = cache.parent().filter(|p| p.ends_with("cache")) {
        let cuda = parent.join("cuda");
        if fs::create_dir_all(&cuda).is_ok() {
            cmd.env("CUDA_CACHE_PATH", cuda);
        }
    }
    cmd
}
// Read both pipes concurrently. Polling lets cancellation interrupt probing as well.
pub fn capture(
    mut cmd: Command,
    seconds: u64,
    running: impl Fn() -> bool,
) -> Res<(Vec<u8>, String)> {
    cmd.stdin(Stdio::null());
    capture_io(cmd, seconds, running)
}
pub fn capture_io(
    mut cmd: Command,
    seconds: u64,
    running: impl Fn() -> bool,
) -> Res<(Vec<u8>, String)> {
    if !running() {
        return Err("已取消".into());
    }
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("启动失败 · {e}"))?;
    fn drain(mut pipe: impl Read + Send + 'static, limit: usize) -> thread::JoinHandle<Vec<u8>> {
        thread::spawn(move || {
            let mut buf = [0; 16384];
            let mut v = Vec::new();
            while let Ok(n) = pipe.read(&mut buf) {
                if n == 0 {
                    break;
                }
                v.extend_from_slice(&buf[..n.min(limit - v.len())]);
            }
            v
        })
    }
    let stdout = drain(child.stdout.take().unwrap(), 64 << 20);
    let stderr = drain(child.stderr.take().unwrap(), 128 << 10);
    let start = Instant::now();
    let result = loop {
        if !running() {
            break Err("已取消".to_string());
        }
        if start.elapsed() > Duration::from_secs(seconds) {
            break Err("探测超时".to_string());
        }
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => thread::sleep(Duration::from_millis(20)),
            Err(e) => break Err(e.to_string()),
        }
    };
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let bytes = stdout.join().unwrap_or_default();
    let log = String::from_utf8_lossy(&stderr.join().unwrap_or_default()).into_owned();
    if !result?.success() {
        return Err(log
            .lines()
            .rev()
            .take(10)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n")
            .chars()
            .take(900)
            .collect());
    }
    if bytes.len() == 64 << 20 {
        return Err("视频索引超出长度限制".into());
    }
    Ok((bytes, log))
}

#[derive(Debug, Clone, Default)]
pub struct Source {
    pub size: [u32; 2],
    pub rate: (u64, u64),
    pub frames: u64,
    pub codec: String,
    pub matrix: u32,
    pub primaries: u32,
    pub transfer: u32,
    pub full: bool,
    pub ten: bool,
    pub pts: Vec<f64>,
    pub duration: f64,
}
pub fn rate(fps: u32) -> (u64, u64) {
    match fps {
        23976 => (24000, 1001),
        29970 => (30000, 1001),
        59940 => (60000, 1001),
        119880 => (120000, 1001),
        n if n % 1000 == 0 => ((n / 1000).into(), 1),
        n => (n.into(), 1000),
    }
}
impl Source {
    pub fn hdr(&self) -> bool {
        matches!(self.transfer, 16 | 18)
    }
    pub fn fps(&self) -> u32 {
        ((self.rate.0 * 1000 + self.rate.1 / 2) / self.rate.1) as u32
    }
    pub fn target(&self, o: &Export) -> u64 {
        let (n, d) = o.rate();
        (self.duration * n as f64 / d as f64).round().max(1.) as u64
    }
    pub fn read(exe: &Path, path: &Path, cache: &Path, running: impl Fn() -> bool) -> Res<Self> {
        // No frame payload is decoded or buffered here. Sort PTS to handle B-frames.
        let mut cmd = process(exe, cache);
        cmd.args(["-hide_banner", "-nostdin", "-nostats", "-xerror", "-i"])
            .arg(path)
            .args(["-map", "0:v:0", "-c:v", "copy", "-f", "framecrc", "pipe:1"]);
        let (out, log) =
            capture(cmd, 45, running).map_err(|e| format!("读取视频索引失败 · {e}"))?;
        let video = log
            .lines()
            .find(|l| l.contains("Video:"))
            .ok_or("缺少视频流")?;
        Self::parse(&String::from_utf8_lossy(&out), video)
    }
    fn parse(text: &str, video: &str) -> Res<Self> {
        let header = |key: &str| {
            text.lines()
                .take(20)
                .find_map(|l| l.strip_prefix(key))
                .map(str::trim)
        };
        let pair = |key: &str, c| -> Res<(u64, u64)> {
            let (a, b) = header(key)
                .and_then(|s| s.split_once(c))
                .ok_or("缺少源视频信息")?;
            let a = a.parse::<u64>().unwrap_or(0);
            let b = b.parse::<u64>().unwrap_or(0);
            if a == 0 || b == 0 || a > u32::MAX as u64 || b > u32::MAX as u64 {
                return Err("源视频参数有误".into());
            }
            Ok((a, b))
        };
        let (w, h) = pair("#dimensions 0: ", 'x')?;
        if w > 8192 || h > 8192 {
            return Err("源视频超过 8192 像素".into());
        }
        let (n, d) = pair("#tb 0: ", '/')?;
        let tick = n as f64 / d as f64;
        let mut stamps: Vec<(i64, i64)> = text
            .lines()
            .filter(|l| l.starts_with("0,"))
            .filter_map(|l| {
                let mut a = l.split(',').skip(2);
                Some((
                    a.next()?.trim().parse().ok()?,
                    a.next()?.trim().parse().ok()?,
                ))
            })
            .collect();
        stamps.sort_unstable();
        let frames = stamps.len() as u64;
        let start = stamps.first().ok_or("视频中没有可读取的帧")?.0;
        let mut pts: Vec<f64> = stamps
            .iter()
            .map(|(p, _)| p.saturating_sub(start) as f64 * tick)
            .collect();
        let label = video
            .split(" fps")
            .next()
            .and_then(|v| v.split_whitespace().last())
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.);
        let mut nominal = rate((label * 1000.).round() as u32);
        // FFmpeg prints 24000/1001 as 23.98. Use packet timing to disambiguate.
        if frames > 1 {
            let last = *pts.last().unwrap();
            for k in [23976, 29970, 59940, 119880] {
                let (r, t) = rate(k);
                if (last - (frames - 1) as f64 * t as f64 / r as f64).abs() < tick * 0.51 + 1e-7
                    && (label - r as f64 / t as f64).abs() < 0.01
                {
                    nominal = (r, t);
                    break;
                }
            }
        }
        let mut seconds = pts.last().unwrap() + stamps.last().unwrap().1.max(0) as f64 * tick;
        if stamps.last().unwrap().1 <= 0 && label > 0. {
            seconds += 1. / label;
        }
        if !(0.001..=86400.).contains(&seconds) {
            return Err("视频时长有误".into());
        }
        let tolerance = tick * 1.1 + 1e-6;
        let cfr = nominal.0 > 0
            && pts.iter().enumerate().all(|(i, t)| {
                (*t - i as f64 * nominal.1 as f64 / nominal.0 as f64).abs() <= tolerance
            });
        let rate = if cfr {
            pts.clear();
            seconds = frames as f64 * nominal.1 as f64 / nominal.0 as f64;
            nominal
        } else {
            rate((frames as f64 / seconds * 1000.).round().max(1.) as u32)
        };
        let rgb = video.contains("gbr") || video.contains("rgb");
        let wide = video.contains("bt2020");
        let transfer = if video.contains("smpte2084") {
            16
        } else if video.contains("arib-std-b67") {
            18
        } else if video.contains("linear") {
            8
        } else if video.contains("iec61966-2-1") {
            13
        } else if video.contains("bt470m") {
            4
        } else {
            1
        };
        Ok(Self {
            size: [w as u32, h as u32],
            rate,
            frames,
            codec: header("#codec_id 0: ").unwrap_or("").into(),
            pts,
            duration: seconds,
            matrix: if rgb {
                0
            } else if wide {
                9
            } else if video.contains("smpte170m") || video.contains("bt470bg") {
                6
            } else {
                1
            },
            primaries: if wide || matches!(transfer, 16 | 18) {
                9
            } else {
                1
            },
            transfer,
            full: rgb || video.contains("(pc"),
            ten: video.contains("10le") || video.contains("p010") || video.contains("12le"),
        })
    }
}

// ITU-R BT.2446-1 §4.2, Table 4. Full-range SDR BT.2020 RGB to 1000-nit PQ.
pub fn expand(rgb: [f64; 3]) -> [f64; 3] {
    let y = 0.2627 * rgb[0] + 0.6780 * rgb[1] + 0.0593 * rgb[2];
    let a = y * 255.;
    let exp = if a <= 70. {
        1.8712e-5 * a * a - 2.7334e-3 * a + 1.3141
    } else {
        2.8305e-6 * a * a - 7.4622e-4 * a + 1.2528
    };
    let l = a.powf(exp);
    let gain = if y > 0. { 1.075 * l / y } else { 1. };
    rgb.map(|v| {
        let light = ((l + (v - y) * gain) / 1000.).clamp(0., 1.).powf(2.4) / 10.;
        let p = light.powf(2610. / 16384.);
        ((3424. / 4096. + 2413. / 128. * p) / (1. + 2392. / 128. * p)).powf(2523. / 32.)
    })
}
pub fn lut(cache: &Path) -> Res<()> {
    let mut file = std::io::BufWriter::new(
        fs::File::create(cache.join("expand.cube")).map_err(|e| e.to_string())?,
    );
    writeln!(file, "LUT_3D_SIZE 49").map_err(|e| e.to_string())?;
    for b in 0..49 {
        for g in 0..49 {
            for r in 0..49 {
                let [x, y, z] = expand([r, g, b].map(|v| v as f64 / 48.));
                writeln!(file, "{x:.7} {y:.7} {z:.7}").map_err(|e| e.to_string())?;
            }
        }
    }
    file.flush().map_err(|e| e.to_string())
}
