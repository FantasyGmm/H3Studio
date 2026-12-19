use super::*;
use pipeline::{decoder, flow, hdr_vulkan, helper, vqe};
use source::{capture, process};
use std::{fs, sync::Mutex};

#[derive(Default, Serialize, Deserialize, Clone, Debug)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub vendor: String,
    pub index: u32,
    pub dxgi: u32,
    pub encoders: Vec<String>,
    pub decoders: Vec<String>,
    pub scalers: Vec<Scaler>,
    pub motion: Vec<Motion>,
    pub hdr: Vec<Hdr>,
    pub vqe: bool,
    pub tests: Vec<Test>,
}
#[derive(Default, Serialize, Deserialize, Clone, Debug)]
pub struct Test {
    pub key: String,
    pub format: String,
    pub detail: String,
    pub ok: bool,
}
#[derive(Default, Serialize, Deserialize, Clone, Debug)]
pub struct Catalog {
    pub stamp: String,
    pub ffmpeg: String,
    pub devices: Vec<Device>,
    pub cpu: bool,
    pub cpu_hdr: bool,
    pub cpu_motion: bool,
    pub sdr: bool,
}

fn automatic(o: &Export) -> bool {
    o.encoder == Encoder::Auto
        || o.decoder() == Decoder::Auto
        || o.motion == Motion::Auto
        || o.fx.hdr == Hdr::Auto
        || o.resize.is_some_and(|r| r.method == Scaler::Auto)
}
pub fn resolve(
    o: &mut Export,
    src: &Source,
    root: &Path,
    data: &Path,
    running: &dyn Fn() -> bool,
) -> Res<()> {
    if src.hdr() && o.fx.hdr != Hdr::Sdr {
        o.fx.hdr = Hdr::Off;
    }
    if !o.gpu() || !automatic(o) && o.fx.device.is_empty() {
        return Ok(());
    }
    let catalog = probe_catalog(root, data, false, running, &|_, _| {})?;
    choose(o, src, &catalog)
}
pub fn choose(o: &mut Export, src: &Source, c: &Catalog) -> Res<()> {
    let key = format!("{}:{}", o.codec, o.depth);
    let decode = format!("{}:{}", src.codec, if src.ten { 10 } else { 8 });
    let requested = match (
        o.encoder,
        o.decoder(),
        o.motion,
        o.resize.map(|r| r.method),
        o.fx.hdr,
    ) {
        (Encoder::Nvenc, ..) => "nvidia",
        (Encoder::Amf, ..) => "amd",
        (Encoder::Qsv, ..) => "intel",
        (_, Decoder::Nvdec, ..) => "nvidia",
        (_, Decoder::Amf, ..) => "amd",
        (_, Decoder::Qsv, ..) => "intel",
        (_, _, Motion::Nvidia | Motion::Vfx, ..) => "nvidia",
        (_, _, Motion::Amd, ..) => "amd",
        (_, _, Motion::Qsv | Motion::Vpl, ..) => "intel",
        (_, _, _, Some(Scaler::Cuda | Scaler::Rtx | Scaler::RtxDriver | Scaler::Vfx), _) => {
            "nvidia"
        }
        (_, _, _, Some(Scaler::Amd), _) => "amd",
        (_, _, _, Some(Scaler::Qsv | Scaler::Vpl), _) => "intel",
        (_, _, _, _, Hdr::Vfx) => "nvidia",
        _ if o.fx.vqe > 0 => "amd",
        _ => "",
    };
    let selected = c
        .devices
        .iter()
        .filter(|d| o.fx.device.is_empty() || o.fx.device == d.id)
        .max_by_key(|d| {
            (d.vendor == requested) as usize * 100
                + (d.encoders.contains(&key) as usize) * 4
                + (d.decoders.contains(&decode) as usize)
                + (d.motion.contains(&Motion::Vfx) as usize) * 2
                + d.scalers.len()
        });
    if let Some(d) = selected {
        o.fx.index = d.index;
        o.fx.dxgi = d.dxgi;
    } else if !o.fx.device.is_empty() && o.gpu() {
        return Err("指定的硬件设备已移除".into());
    }
    let fallback = o.fallback;
    let d = selected.cloned().unwrap_or_default();
    if o.encoder == Encoder::Auto {
        o.encoder = match d.vendor.as_str() {
            "nvidia" if d.encoders.contains(&key) => Encoder::Nvenc,
            "amd" if d.encoders.contains(&key) => {
                o.speed = o.speed.min(2);
                Encoder::Amf
            }
            "intel" if d.encoders.contains(&key) => Encoder::Qsv,
            _ if fallback => {
                o.cbr = false;
                o.speed = 2;
                Encoder::Cpu
            }
            _ => return Err("[encode] 无可用硬件编码器".into()),
        };
    }
    if o.fx.decoder == Decoder::Auto {
        o.fx.decoder = match d.vendor.as_str() {
            "nvidia" if d.decoders.contains(&decode) => Decoder::Nvdec,
            "amd" if d.decoders.contains(&decode) => Decoder::Amf,
            "intel" if d.decoders.contains(&decode) => Decoder::Qsv,
            _ if fallback => Decoder::Cpu,
            _ => return Err("[decode] 无可用硬件解码器".into()),
        };
    }
    let motion_supported = |m: &Motion| {
        d.motion.contains(m)
            && !(*m == Motion::Vpl
                && src.rate == (24, 1)
                && o.fps == 60000
                && d.tests.iter().any(|t| t.key == "vpl:motion:24:60" && !t.ok))
            && !d
                .tests
                .iter()
                .any(|t| !t.ok && t.key == format!("motion:{m:?}:{}", o.depth))
    };
    if o.motion == Motion::Auto {
        o.motion = [Motion::Vfx, Motion::Vpl, Motion::Nvidia, Motion::Amd]
            .into_iter()
            .find(|m| {
                motion_supported(m)
                    && (*m != Motion::Amd || o.double_rate(src.rate))
                    && (!src.hdr() || *m == Motion::Nvidia)
            })
            .or(fallback.then_some(Motion::Cpu))
            .ok_or("[motion] 无可用硬件插帧方式")?;
    }
    let scale_ok = |m: &Scaler| {
        d.scalers.contains(m)
            && !d
                .tests
                .iter()
                .any(|t| !t.ok && t.key == format!("scale:{m:?}:{}", o.depth))
    };
    if let Some(r) = o.resize.as_mut().filter(|r| r.method == Scaler::Auto) {
        r.method = [
            Scaler::Vfx,
            Scaler::Vpl,
            Scaler::RtxDriver,
            Scaler::Rtx,
            Scaler::Amd,
            Scaler::Cuda,
            Scaler::Qsv,
            Scaler::Vulkan,
        ]
        .into_iter()
        .find(|m| {
            scale_ok(m) && (!src.hdr() || matches!(m, Scaler::Cuda | Scaler::Qsv | Scaler::Vulkan))
        })
        .or(fallback.then_some(Scaler::Cpu))
        .ok_or("[scale] 无可用硬件缩放方式")?;
    }
    if o.fx.hdr == Hdr::Auto {
        o.fx.hdr = [Hdr::Vfx, Hdr::Vulkan]
            .into_iter()
            .find(|m| d.hdr.contains(m))
            .or(fallback.then_some(Hdr::Cpu))
            .ok_or("[hdr] 无可用硬件 HDR 转换")?;
    }
    if !o.gpu() {
        return Ok(());
    }
    if o.hardware()
        && (!d.encoders.contains(&key)
            || !matches!(
                (d.vendor.as_str(), o.encoder),
                ("nvidia", Encoder::Nvenc) | ("amd", Encoder::Amf) | ("intel", Encoder::Qsv)
            ))
    {
        return Err("[encode] 指定设备不支持该编码或位深".into());
    }
    if o.decoder() != Decoder::Cpu
        && (!d.decoders.contains(&decode)
            || !matches!(
                (d.vendor.as_str(), o.decoder()),
                ("nvidia", Decoder::Nvdec) | ("amd", Decoder::Amf) | ("intel", Decoder::Qsv)
            ))
    {
        return Err("[decode] 硬件解码不支持源片格式".into());
    }
    if o.gpu_motion() && !motion_supported(&o.motion) {
        return Err("[motion] 设备不支持指定插帧".into());
    }
    if o.resize
        .is_some_and(|r| r.method != Scaler::Cpu && !scale_ok(&r.method))
    {
        return Err("[scale] 设备不支持指定放大".into());
    }
    if matches!(o.fx.hdr, Hdr::Vulkan | Hdr::Vfx) && !d.hdr.contains(&o.fx.hdr) {
        return Err("[hdr] 设备不支持指定 HDR".into());
    }
    if o.fx.vqe > 0 && !d.vqe {
        return Err("[vqe] 不支持 AMD VQE，跳过画质增强".into());
    }
    if o.gpu() {
        o.fx.device = d.id;
    }
    Ok(())
}

// DXGI may enumerate the same board twice (e.g. a virtual display).
// CUDA ordinals are not DXGI indices. Match by LUID, persist the board UUID.
#[cfg(windows)]
fn cuda_devices() -> Option<Vec<(String, String, u32)>> {
    let path = PathBuf::from(std::env::var_os("SystemRoot")?).join("System32/nvcuda.dll");
    unsafe {
        use libloading::Library;
        let lib = Library::new(path).ok()?;
        let init = lib
            .get::<unsafe extern "system" fn(u32) -> i32>(b"cuInit\0")
            .ok()?;
        let count = lib
            .get::<unsafe extern "system" fn(*mut i32) -> i32>(b"cuDeviceGetCount\0")
            .ok()?;
        let luid = lib
            .get::<unsafe extern "system" fn(*mut u8, *mut u32, i32) -> i32>(b"cuDeviceGetLuid\0")
            .ok()?;
        let uuid = lib
            .get::<unsafe extern "system" fn(*mut u8, i32) -> i32>(b"cuDeviceGetUuid\0")
            .ok()?;
        let mut n = 0;
        if init(0) != 0 || count(&mut n) != 0 {
            return None;
        }
        let mut cards = vec![];
        for i in 0..n.min(32) {
            let (mut a, mut b, mut mask) = ([0u8; 8], [0u8; 16], 0);
            if luid(a.as_mut_ptr(), &mut mask, i) != 0 || uuid(b.as_mut_ptr(), i) != 0 {
                continue;
            }
            let k = u64::from_le_bytes(a);
            let id = format!("luid_0x{:08x}_0x{:08x}_", k >> 32, k as u32);
            cards.push((
                id,
                format!("cuda-{:032x}", u128::from_be_bytes(b)),
                i as u32,
            ));
        }
        (!cards.is_empty()).then_some(cards)
    }
}
fn enumerate() -> Vec<Device> {
    let mut out: Vec<Device> = vec![];
    #[cfg(windows)]
    let cuda = cuda_devices();
    #[cfg(windows)]
    for (dxgi, v, id, name) in crate::monitor::gpu_devices() {
        let vendor = match v {
            0x10de => "nvidia",
            0x1002 => "amd",
            0x8086 => "intel",
            _ => "other",
        };
        let (id, index) = if let Some(cards) = cuda.as_ref().filter(|_| vendor == "nvidia") {
            let Some((_, uid, index)) = cards.iter().find(|(luid, _, _)| id.ends_with(luid)) else {
                continue;
            };
            (uid.clone(), *index)
        } else {
            (id, out.iter().filter(|d| d.vendor == vendor).count() as u32)
        };
        out.push(Device {
            id,
            name,
            vendor: vendor.into(),
            index,
            dxgi,
            ..Default::default()
        });
    }
    #[cfg(not(windows))]
    {
        let a = crate::accelerators();
        for (vendor, yes) in [
            ("nvidia", a.nvdec),
            ("amd", a.amd),
            ("intel", cfg!(target_os = "linux")),
            ("other", a.vulkan),
        ] {
            if yes && (vendor != "other" || out.is_empty()) {
                out.push(Device {
                    id: vendor.into(),
                    name: vendor.into(),
                    vendor: vendor.into(),
                    ..Default::default()
                });
            }
        }
    }
    out
}
static PROBING: Mutex<()> = Mutex::new(());
pub fn catalog(root: &Path, data: &Path, refresh: bool) -> Res<Catalog> {
    probe_catalog(root, data, refresh, &|| true, &|_, _| {})
}
type Report<'a> = &'a dyn Fn(&Catalog, &str);
pub fn probe_catalog(
    root: &Path,
    data: &Path,
    refresh: bool,
    running: &dyn Fn() -> bool,
    report: Report<'_>,
) -> Res<Catalog> {
    let _guard = loop {
        if !running() {
            return Err("已取消".into());
        }
        match PROBING.try_lock() {
            Ok(g) => break g,
            Err(std::sync::TryLockError::Poisoned(p)) => break p.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => {
                std::thread::sleep(std::time::Duration::from_millis(45))
            }
        }
    };
    let Ok(exe) = ffmpeg(root) else {
        return Ok(Catalog::default());
    };
    let devices = enumerate();
    let cache = data.join("cache");
    fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
    let file = cache.join("export-devices.json");
    let mut stamp = format!("v5:{devices:?}");
    if devices.iter().any(|d| d.vendor == "intel") {
        stamp.push_str(":vpl60");
    }
    let mut paths = vec![
        exe.with_file_name("libvpl.dll"),
        exe.clone(),
        helper(&exe, "vfx"),
        helper(&exe, "vpl"),
        root.join("tools/vfx/nvvfx/libs/NVVideoEffects.dll"),
    ];
    for item in [
        "nvVFXTrueHDR.dll",
        "nvVFXVideoSuperRes.dll",
        "nvVFXVideoFrameGeneration.dll",
    ] {
        paths.push(root.join("tools/vfx/nvvfx/libs").join(item));
    }
    if let Some(sys) = std::env::var_os("SystemRoot") {
        for dll in [
            "nvEncodeAPI64.dll",
            "amfrt64.dll",
            "nvcuda.dll",
            "libvpl.dll",
            "libmfx-gen.dll",
            "vulkan-1.dll",
        ] {
            paths.push(Path::new(&sys).join("System32").join(dll));
        }
    }
    for p in paths {
        stamp.push_str(&format!(
            "{:?}",
            fs::metadata(p).and_then(|m| m.modified()).ok()
        ));
    }
    if !refresh {
        if let Ok(bytes) = fs::read(&file) {
            if let Ok(c) = serde_json::from_slice::<Catalog>(&bytes) {
                if c.stamp == stamp {
                    return Ok(c);
                }
            }
        }
    }
    let dir = cache.join(format!(
        "probe-{}-{}",
        std::process::id(),
        getrandom::u32().map_err(|e| e.to_string())?
    ));
    fs::create_dir(&dir).map_err(|e| e.to_string())?;
    // An interrupted model load should not discard proven codec support.
    let codecs = cache.join("export-codecs.json");
    let cached = if refresh {
        None
    } else {
        fs::read(&codecs)
            .ok()
            .and_then(|b| serde_json::from_slice::<Catalog>(&b).ok())
            .filter(|c| c.stamp == stamp)
    };
    let checkpoint = cached.is_none().then_some(codecs.as_path());
    let base = cached.unwrap_or(Catalog {
        devices,
        stamp,
        ..Default::default()
    });
    if checkpoint.is_none() {
        report(&base, "检测视频滤镜");
    }
    let result = measure(&exe, &dir, base, checkpoint, running, report);
    let _ = fs::remove_dir_all(&dir);
    if !running() {
        return Err("已取消".into());
    }
    if let Ok(ref c) = result {
        if fs::write(file, serde_json::to_vec(c).unwrap()).is_ok() {
            let _ = fs::remove_file(&codecs);
        }
    }
    result
}
fn measure(
    exe: &Path,
    dir: &Path,
    mut c: Catalog,
    checkpoint: Option<&Path>,
    running: &dyn Fn() -> bool,
    report: Report<'_>,
) -> Res<Catalog> {
    let mut cmd = process(exe, dir);
    cmd.args(["-nostdin", "-hide_banner", "-filters"]);
    let (out, _) = capture(cmd, 8, running)?;
    let text = String::from_utf8_lossy(&out);
    let has = |name: &str| {
        text.lines()
            .any(|l| l.split_whitespace().nth(1) == Some(name))
    };
    let mut cmd = process(exe, dir);
    cmd.arg("-version");
    let version = capture(cmd, 5, running)
        .map(|(b, _)| {
            String::from_utf8_lossy(&b)
                .lines()
                .next()
                .unwrap_or("")
                .to_string()
        })
        .unwrap_or_default();
    c.ffmpeg = version;
    c.cpu = has("scale");
    c.cpu_hdr = has("zscale") && has("lut3d");
    c.sdr = has("zscale") && has("tonemap");
    c.cpu_motion = has("minterpolate");
    if let Some(file) = checkpoint {
        report(&c, "检测编解码");
        for i in 0..c.devices.len() {
            if !running() {
                return Err("已取消".into());
            }
            Probe {
                exe,
                dir,
                dev: &mut c.devices[i],
                running,
            }
            .codecs();
            if i + 1 < c.devices.len() {
                report(&c, "检测编解码");
            }
        }
        if !running() {
            return Err("已取消".into());
        }
        let _ = fs::write(file, serde_json::to_vec(&c).unwrap());
        report(&c, "检测视频滤镜");
    }
    for dev in &mut c.devices {
        if !running() {
            return Err("已取消".into());
        }
        Probe {
            exe,
            dir,
            dev,
            running,
        }
        .filters(&text);
    }
    if has("zscale") {
        for i in 0..c.devices.len() {
            let nv = c.devices[i].vendor == "nvidia";
            if !nv && c.devices[i].vendor != "intel" {
                continue;
            }
            for (effect, description) in [
                (
                    "motion",
                    if nv {
                        "检测 RTX VFG"
                    } else {
                        "检测 VPL 插帧"
                    },
                ),
                ("hdr", "检测 TrueHDR"),
                (
                    "scale",
                    if nv {
                        "检测 RTX VSR"
                    } else {
                        "检测 VPL 超分"
                    },
                ),
            ] {
                if !running() {
                    return Err("已取消".into());
                }
                if !nv && effect == "hdr" {
                    continue;
                }
                report(&c, description);
                Probe {
                    exe,
                    dir,
                    dev: &mut c.devices[i],
                    running,
                }
                .effect(nv, effect);
            }
        }
    }
    Ok(c)
}
struct Probe<'a> {
    exe: &'a Path,
    dir: &'a Path,
    dev: &'a mut Device,
    running: &'a dyn Fn() -> bool,
}
impl Probe<'_> {
    fn record(&mut self, key: String, format: &str, result: Res<String>) -> bool {
        let ok = result.is_ok();
        let detail = result.unwrap_or_else(|s| s).chars().take(500).collect();
        self.dev.tests.push(Test {
            key,
            format: format.into(),
            ok,
            detail,
        });
        ok
    }
    fn generator(&self) -> Command {
        let mut c = process(self.exe, self.dir);
        c.args([
            "-hide_banner",
            "-nostdin",
            "-v",
            "error",
            "-xerror",
            "-y",
            "-filter_threads",
            "1",
            "-threads",
            "2",
        ]);
        c
    }
    fn sample(cmd: &mut Command) {
        cmd.args([
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=640x384:rate=24:duration=0.25",
        ]);
    }
    fn qsv(&self, cmd: &mut Command) {
        let init = if cfg!(windows) {
            format!(
                "qsv=qs:hw,child_device_type=d3d11va,child_device={}",
                self.dev.dxgi
            )
        } else {
            "qsv=qs:hw".into()
        };
        cmd.args(["-init_hw_device", &init, "-filter_hw_device", "qs"]);
    }
    fn codecs(&mut self) {
        let (enc, dec) = match self.dev.vendor.as_str() {
            "nvidia" => (Encoder::Nvenc, Decoder::Nvdec),
            "amd" => (Encoder::Amf, Decoder::Amf),
            "intel" => (Encoder::Qsv, Decoder::Qsv),
            _ => return,
        };
        if enc == Encoder::Amf && self.dev.index > 0 {
            return;
        }
        for codec in ["h264", "hevc", "av1", "vp9"] {
            for depth in [8, 10] {
                let key = format!("{codec}:{depth}");
                let file = self.dir.join(format!("{codec}-{depth}.mkv"));
                let pix = if depth == 10 { "p010le" } else { "nv12" };
                if codec != "vp9" && !(depth == 10 && codec == "h264" && enc != Encoder::Nvenc) {
                    let result = (|| -> Res<String> {
                        let mut o:Export=serde_json::from_value(serde_json::json!({"encoder":enc,"codec":codec,"fps":24000,"quality":22,"bitrate":0,"speed":1,"gop":0,"depth":depth,"audio":0,"profile":2,"keep":false})).map_err(|e|e.to_string())?;
                        o.fx.index = self.dev.index;
                        let mut cmd = self.generator();
                        if enc == Encoder::Qsv {
                            self.qsv(&mut cmd);
                        }
                        Self::sample(&mut cmd);
                        cmd.args(["-frames:v", "3", "-threads:v", "2"]);
                        o.encode(&mut cmd, "mkv")?;
                        cmd.arg(&file);
                        capture(cmd, 12, self.running)?;
                        let src = Source::read(self.exe, &file, self.dir, self.running)?;
                        if src.codec != codec || src.ten != (depth == 10) || src.frames != 3 {
                            return Err("编码结果与请求不符".into());
                        }
                        Ok(format!("{} · 640×384 / 24 fps", o.encoder_name()?))
                    })();
                    if self.record(format!("encode:{key}"), pix, result) {
                        self.dev.encoders.push(key.clone());
                    }
                }
                if !self.dev.encoders.contains(&key) {
                    let mut cmd = self.generator();
                    Self::sample(&mut cmd);
                    cmd.args([
                        "-frames:v",
                        "3",
                        "-c:v",
                        match codec {
                            "hevc" => "libx265",
                            "av1" => "libaom-av1",
                            "vp9" => "libvpx-vp9",
                            _ => "libx264",
                        },
                        "-threads",
                        "2",
                        "-pix_fmt",
                        if depth == 10 {
                            "yuv420p10le"
                        } else {
                            "yuv420p"
                        },
                    ]);
                    if codec == "hevc" {
                        cmd.args([
                            "-x265-params",
                            "pools=1:frame-threads=1",
                            "-preset",
                            "ultrafast",
                        ]);
                    }
                    if matches!(codec, "av1" | "vp9") {
                        cmd.args(["-cpu-used", "8"]);
                    }
                    cmd.arg(&file);
                    if capture(cmd, 12, self.running).is_err() {
                        continue;
                    }
                }
                let mut cmd = self.generator();
                if dec == Decoder::Qsv {
                    self.qsv(&mut cmd);
                }
                if decoder(&mut cmd, dec, self.dev.index, codec).is_err() {
                    continue;
                }
                let download = if dec == Decoder::Nvdec {
                    ""
                } else {
                    "hwdownload,"
                };
                cmd.arg("-i").arg(&file).args([
                    "-vf",
                    &format!("{download}format={pix}"),
                    "-frames:v",
                    "2",
                    "-f",
                    "framecrc",
                    "pipe:1",
                ]);
                let result = capture(cmd, 12, self.running).and_then(|(b, _)| {
                    if String::from_utf8_lossy(&b)
                        .lines()
                        .filter(|l| l.starts_with("0,"))
                        .count()
                        == 2
                    {
                        Ok("640×384 / 24 fps".into())
                    } else {
                        Err("无解码帧".into())
                    }
                });
                if self.record(format!("decode:{key}"), pix, result) {
                    self.dev.decoders.push(key);
                }
            }
        }
    }
    fn filter(&mut self, key: &str, f: &str, pix: &str) -> bool {
        let mut cmd = self.generator();
        if f.contains("_qsv") {
            self.qsv(&mut cmd);
        }
        if f.contains("fruc_vulkan") {
            cmd.args([
                "-init_hw_device",
                "vulkan=flow:NVIDIA",
                "-filter_hw_device",
                "flow",
            ]);
        }
        Self::sample(&mut cmd);
        cmd.args([
            "-vf",
            f,
            "-frames:v",
            "3",
            "-threads:v",
            "2",
            "-f",
            "framecrc",
            "pipe:1",
        ]);
        let result = capture(cmd, 18, self.running).and_then(|(v, _)| {
            let s = String::from_utf8_lossy(&v);
            let n = s.lines().filter(|l| l.starts_with("0,")).count();
            if key.starts_with("motion:") && !key.contains("Qsv") {
                let crc = s
                    .lines()
                    .filter(|l| l.starts_with("0,"))
                    .filter_map(|l| l.rsplit(',').next())
                    .collect::<Vec<_>>();
                if crc.len() < 3 || crc[0] == crc[1] || crc[1] == crc[2] {
                    return Err("未检测到有效中间帧".into());
                }
            }
            if n < 2 {
                return Err("未产生足够的测试帧".into());
            }
            Ok(s.lines()
                .filter(|l| l.starts_with("#dimensions") || l.starts_with("#tb"))
                .collect::<Vec<_>>()
                .join(" "))
        });
        self.record(key.into(), pix, result)
    }
    fn filters(&mut self, text: &str) {
        let has = |s: &str| text.lines().any(|l| l.split_whitespace().nth(1) == Some(s));
        let nv = self.dev.vendor == "nvidia";
        let amd = self.dev.vendor == "amd" && self.dev.index == 0;
        let intel = self.dev.vendor == "intel";
        let mut methods = supported_scalers(
            text,
            &crate::Accelerators {
                nvdec: nv,
                amd,
                vulkan: true,
                ..Default::default()
            },
        );
        if intel && has("scale_qsv") {
            methods.push(Scaler::Qsv);
        }
        for m in methods.into_iter().filter(|m| *m != Scaler::Cpu) {
            let mut supported = false;
            for ten in [false, true] {
                let filter = Resize {
                    method: m,
                    percent: 200,
                }
                .filter([1280, 768], ten)
                .replace(
                    "hwupload_cuda,",
                    &format!("hwupload_cuda=device={},", self.dev.index),
                );
                let depth = if ten { 10 } else { 8 };
                supported |= self.filter(
                    &format!("scale:{m:?}:{depth}"),
                    &filter,
                    if ten { "p010le" } else { "nv12" },
                );
            }
            if supported {
                self.dev.scalers.push(m);
            }
        }
        for (m, yes, filter) in [
            (Motion::Nvidia, nv, "fruc_vulkan"),
            (Motion::Amd, amd, "frc_amf"),
            (Motion::Qsv, intel, "vpp_qsv"),
        ] {
            if yes && has(filter) {
                let mut supported = false;
                for depth in [8, 10] {
                    supported |= self.filter(
                        &format!("motion:{m:?}:{depth}"),
                        &flow(m, FlowQuality::Medium, depth == 10, "48/1"),
                        &format!("{depth} bit · 24→48"),
                    );
                }
                if supported {
                    self.dev.motion.push(m);
                }
            }
        }
        if amd && has("vqe_amf") {
            self.dev.vqe = self.filter("vqe", &vqe(10), "nv12");
        }
        if has("libplacebo") && self.filter("hdr:vulkan", hdr_vulkan(), "10-bit PQ") {
            self.dev.hdr.push(Hdr::Vulkan);
        }
    }
    fn effect(&mut self, nv: bool, effect: &str) {
        let result = self.native(nv, effect, if effect == "motion" { 48 } else { 24 });
        if self.record(
            format!("{}:{effect}", if nv { "vfx" } else { "vpl" }),
            if nv { "RGB10A2" } else { "nv12" },
            result,
        ) {
            match effect {
                "scale" => self
                    .dev
                    .scalers
                    .push(if nv { Scaler::Vfx } else { Scaler::Vpl }),
                "motion" => {
                    if !nv {
                        let test = self.native(false, effect, 60);
                        self.record("vpl:motion:24:60".into(), "nv12", test);
                    }
                    self.dev
                        .motion
                        .push(if nv { Motion::Vfx } else { Motion::Vpl })
                }
                _ => self.dev.hdr.push(Hdr::Vfx),
            }
        }
    }
    fn native(&self, nv: bool, effect: &str, fps: i32) -> Res<String> {
        let exe = helper(self.exe, if nv { "vfx" } else { "vpl" });
        if !exe.is_file() {
            return Err("未安装可选组件".into());
        }
        let file = self.dir.join("probe.raw");
        let mut cmd = self.generator();
        Self::sample(&mut cmd);
        cmd.args([
            "-frames:v",
            if fps == 60 { "4" } else { "3" },
            "-pix_fmt",
            if nv { "x2bgr10le" } else { "nv12" },
            "-f",
            "rawvideo",
        ])
        .arg(&file);
        capture(cmd, 8, self.running)?;
        let (w, h) = if effect == "scale" {
            (1280, 768)
        } else {
            (640, 384)
        };
        let frames = if fps == 60 {
            10
        } else if effect == "motion" {
            6
        } else {
            3
        };
        let mut cmd = process(&exe, self.dir);
        cmd.args(
            [
                if nv { self.dev.index } else { self.dev.dxgi } as i32,
                640,
                384,
                w,
                h,
                if effect == "motion" { 1 } else { -1 },
                if effect == "scale" { 18 } else { 0 },
                100,
                if effect == "hdr" { 1000 } else { 0 },
                24,
                1,
                fps,
                1,
                frames,
            ]
            .map(|a| a.to_string()),
        );
        cmd.stdin(fs::File::open(&file).map_err(|e| e.to_string())?);
        let (raw, log) = source::capture_io(cmd, 45, self.running)?;
        let size = (w * h) as usize * if nv { 4 } else { 3 } / if nv { 1 } else { 2 };
        if raw.len() != size * frames as usize {
            return Err("处理帧数或尺寸不匹配".into());
        }
        if effect == "motion"
            && (raw[..size] == raw[size..2 * size]
                || raw[size..2 * size] == raw[2 * size..3 * size])
        {
            return Err("中间帧与原帧重复".into());
        }
        Ok(format!(
            "640×384 → {w}×{h} · 24→{} fps · {}",
            fps,
            log.trim()
        ))
    }
}
