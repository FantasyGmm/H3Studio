use super::*;
use source::process;
use std::fs;

pub type Chain = Vec<(&'static str, Command)>;
fn ffmpeg_cmd(exe: &Path, cache: &Path) -> Command {
    let mut c = process(exe, cache);
    c.args([
        "-hide_banner",
        "-nostdin",
        "-n",
        "-loglevel",
        "error",
        "-xerror",
        "-nostats",
        "-filter_threads",
        "2",
        "-threads",
        "2",
    ]);
    c
}
pub fn decoder(cmd: &mut Command, backend: Decoder, index: u32, codec: &str) -> Res<()> {
    match backend {
        Decoder::Cpu => return Ok(()),
        Decoder::Nvdec => {
            cmd.args(["-hwaccel", "cuda", "-hwaccel_device", &index.to_string()]);
        }
        Decoder::Amf | Decoder::Qsv => {
            if !matches!(codec, "h264" | "hevc" | "vp9" | "av1") {
                return Err("[decode] 源编码不支持硬件解码".into());
            }
            let name = if backend == Decoder::Qsv {
                "qsv"
            } else {
                "amf"
            };
            if backend == Decoder::Qsv {
                cmd.args(["-hwaccel_device", "qs"]);
            }
            cmd.args([
                "-hwaccel",
                name,
                "-hwaccel_output_format",
                name,
                "-c:v",
                &format!("{codec}_{name}"),
            ]);
        }
        Decoder::Auto => return Err("[decode] 未选择可用解码器".into()),
    }
    Ok(())
}
pub fn helper(exe: &Path, name: &str) -> PathBuf {
    exe.with_file_name(format!("h3-{name}{}", std::env::consts::EXE_SUFFIX))
}
// Inverse tone mapping spans the full 10,000 nit PQ range. Rescale in linear
// light to the same 1,000 nit output peak as the CPU path.
pub fn hdr_vulkan() -> &'static str {
    "setparams=colorspace=bt709:color_primaries=bt709:color_trc=bt709:range=limited,libplacebo=inverse_tonemapping=1:format=yuv420p10le:colorspace=bt2020nc:color_primaries=bt2020:color_trc=smpte2084:range=tv,zscale=min=2020_ncl:pin=2020:tin=smpte2084:rin=limited:t=linear:m=gbr:r=full:npl=10000,format=gbrpf32le,zscale=min=gbr:pin=2020:tin=linear:rin=full:t=smpte2084:npl=1000:m=2020_ncl:r=limited,format=yuv420p10le"
}
pub fn vqe(value: u32) -> String {
    format!(
        "format=nv12,vqe_amf=attenuation={:.2},hwdownload,format=nv12",
        value as f64 / 100.
    )
}
pub fn flow(method: Motion, quality: FlowQuality, ten: bool, rate: &str) -> String {
    let pix = if ten { "p010le" } else { "nv12" };
    match method{
        Motion::Cpu=>format!("minterpolate=fps={rate}:mi_mode=mci:mc_mode=aobmc:me_mode=bidir:scd=fdiff"),
        Motion::Nvidia=>{
            let perf=match quality{FlowQuality::Fast=>"fast",FlowQuality::Medium=>"medium",FlowQuality::Slow=>"slow"};
            let planar=if ten{"yuv420p10le"}else{"yuv420p"};
            format!("format={planar},hwupload,fruc_vulkan=fps={rate}:perf={perf},hwdownload,format={planar},fps={rate}:round=near")
        }
        Motion::Amd=>{
            let profile=match quality{FlowQuality::Fast=>"low",FlowQuality::Medium=>"high",FlowQuality::Slow=>"super"};
            format!("format={pix},frc_amf=profile={profile},hwdownload,format={pix},fps={rate}:round=near")
        }
        Motion::Qsv=>format!("format={pix},hwupload=extra_hw_frames=32,vpp_qsv=framerate={rate}:format={pix},hwdownload,format={pix},fps={rate}:round=near"),
        Motion::Off=>format!("fps={rate}:round=near"),
        _=>unreachable!("native motion passed to FFmpeg")
    }
}

struct Graph<'a> {
    exe: &'a Path,
    cache: &'a Path,
    source: &'a Source,
    cmd: Command,
    filters: Vec<String>,
    steps: Chain,
    size: [u32; 2],
    rate: (u64, u64),
    total: u64,
}
impl Graph<'_> {
    fn add(&mut self, filter: impl Into<String>) {
        self.filters.push(filter.into());
    }
    fn send(
        &mut self,
        stage: &'static str,
        worker: Command,
        pix: &str,
        size: [u32; 2],
        rate: (u64, u64),
    ) {
        self.cmd.args([
            "-map",
            "0:v:0",
            "-an",
            "-vf",
            &self.filters.join(","),
            "-fps_mode",
            "passthrough",
            "-threads:v",
            "2",
            "-pix_fmt",
            pix,
            "-f",
            "rawvideo",
            "pipe:1",
        ]);
        self.filters.clear();
        let mut next = ffmpeg_cmd(self.exe, self.cache);
        if let Some(device) = self
            .cmd
            .get_args()
            .find(|v| v.to_string_lossy().starts_with("qsv=qs:"))
        {
            next.arg("-init_hw_device")
                .arg(device)
                .args(["-filter_hw_device", "qs"]);
        }
        next.args([
            "-f",
            "rawvideo",
            "-pixel_format",
            pix,
            "-video_size",
            &format!("{}x{}", size[0], size[1]),
            "-framerate",
            &format!("{}/{}", rate.0, rate.1),
            "-i",
            "pipe:0",
        ]);
        self.steps
            .push(("decode", std::mem::replace(&mut self.cmd, next)));
        self.steps.push((stage, worker));
        self.size = size;
        self.rate = rate;
    }
    fn native(&mut self, o: &Export, vfx: bool, motion: bool, scale: bool, hdr: bool) -> Res<()> {
        let name = if vfx { "vfx" } else { "vpl" };
        let path = helper(self.exe, name);
        let stage = if motion {
            "motion"
        } else if scale {
            "scale"
        } else {
            "hdr"
        };
        if !path.is_file() {
            return Err(format!("[{stage}] 缺少组件 h3-{name}"));
        }
        let mut c = process(&path, self.cache);
        let [w, h] = self.size;
        let size = if scale {
            o.output_size(self.size)?
        } else {
            self.size
        };
        let out = if motion { o.rate() } else { self.rate };
        let mode = if !motion {
            -1
        } else {
            match o.flow_quality {
                FlowQuality::Fast => 0,
                FlowQuality::Medium => 1,
                FlowQuality::Slow => 2,
            }
        };
        let quality = if scale { o.fx.vsr_quality } else { 0 };
        let peak = if hdr { o.fx.peak } else { 0 };
        c.args(
            [
                if vfx { o.fx.index } else { o.fx.dxgi },
                w,
                h,
                size[0],
                size[1],
            ]
            .map(|x| x.to_string()),
        )
        .arg(mode.to_string());
        c.args([quality, o.fx.strength, peak].map(|x| x.to_string()))
            .args([self.rate.0, self.rate.1, out.0, out.1, self.total].map(|x| x.to_string()));
        if motion && !self.source.pts.is_empty() {
            if !vfx {
                return Err("[motion] VPL 插帧需要恒定帧率输入".into());
            }
            let file = "source.pts";
            let mut pts = String::new();
            use std::fmt::Write;
            for stamp in &self.source.pts {
                writeln!(pts, "{stamp:.10}").unwrap();
            }
            fs::write(self.cache.join(file), pts).map_err(|e| e.to_string())?;
            c.arg(file);
        }
        if vfx {
            let trc = if hdr { 4 } else { 1 };
            self.add(format!("zscale=min=709:pin=709:tin=709:rin=limited:m=gbr:r=full:p=709:t={trc},format=gbrp10le,format=x2bgr10le"));
            self.send(stage, c, "x2bgr10le", size, out);
            self.add("format=gbrp10le");
            if hdr {
                self.add(pq_yuv());
            } else {
                self.add("zscale=min=gbr:pin=709:tin=709:rin=full:m=709:r=limited:p=709:t=709,format=yuv444p10le");
            }
        } else {
            self.add("format=nv12");
            self.send(stage, c, "nv12", size, out);
        }
        Ok(())
    }
}
fn pq_yuv() -> &'static str {
    "zscale=min=gbr:pin=2020:tin=smpte2084:rin=full:m=2020_ncl:p=2020:t=smpte2084:r=limited,format=yuv420p10le"
}
impl Export {
    pub fn double_rate(&self, (n, d): (u64, u64)) -> bool {
        let (a, b) = self.rate();
        a * d == 2 * b * n
    }
    pub fn pipeline(
        &self,
        format: &str,
        exe: &Path,
        input: &Path,
        output: &Path,
        cache: &Path,
        src: &Source,
    ) -> Res<Chain> {
        self.validate(format)?;
        let o = self;
        let fx = &o.fx;
        let m = o.motion;
        let sc = o.resize.map(|r| r.method);
        let native = matches!(m, Motion::Vfx | Motion::Vpl)
            || matches!(sc, Some(Scaler::Vfx | Scaler::Vpl))
            || fx.hdr == Hdr::Vfx;
        if m == Motion::Auto
            || sc == Some(Scaler::Auto)
            || o.encoder == Encoder::Auto
            || fx.hdr == Hdr::Auto
        {
            return Err("未完成导出能力选择".into());
        }
        if m != Motion::Off && o.fps <= src.fps() {
            return Err("插帧需要高于源视频的帧率".into());
        }
        if m == Motion::Amd && !o.double_rate(src.rate) {
            return Err("[motion] AMD AMF 插帧仅支持两倍帧率".into());
        }
        if src.hdr()
            && (native
                || fx.vqe > 0
                || matches!(m, Motion::Cpu | Motion::Amd | Motion::Qsv)
                || matches!(sc, Some(Scaler::Rtx | Scaler::RtxDriver)))
        {
            return Err("HDR 输入不支持该 SDR 增强路径，请关闭插帧及 SDR 增强".into());
        }
        let hdr = if src.hdr() && fx.hdr != Hdr::Sdr {
            Hdr::Off
        } else {
            fx.hdr
        };
        let enhance = !matches!(hdr, Hdr::Off | Hdr::Sdr);
        if src.transfer == 8 && enhance {
            return Err("线性源片需先转换到 SDR".into());
        }
        let keep = src.hdr() && hdr == Hdr::Off;
        if keep && (o.depth != 10 || !matches!(o.codec.as_str(), "hevc" | "av1" | "vp9" | "prores"))
        {
            return Err("保留 HDR 需要兼容的 10 位编码，或选择 HDR 转 SDR".into());
        }
        if fx.strict_hdr && !keep && !enhance {
            return Err("需要 HDR 输出".into());
        }
        let total = src.target(o);
        let mut g = Graph {
            exe,
            cache,
            source: src,
            cmd: ffmpeg_cmd(exe, cache),
            steps: vec![],
            filters: vec![],
            size: src.size,
            rate: src.rate,
            total,
        };
        let qsv = m == Motion::Qsv
            || sc == Some(Scaler::Qsv)
            || o.encoder == Encoder::Qsv
            || o.decoder() == Decoder::Qsv;
        if qsv && m == Motion::Nvidia {
            return Err("[motion] 此组合需独立的设备上下文，请使用 CPU 插帧".into());
        }
        if qsv {
            let init = if cfg!(windows) {
                format!(
                    "qsv=qs:hw,child_device_type=d3d11va,child_device={}",
                    fx.dxgi
                )
            } else {
                "qsv=qs:hw".into()
            };
            g.cmd
                .args(["-init_hw_device", &init, "-filter_hw_device", "qs"]);
        }
        if m == Motion::Nvidia {
            g.cmd.args([
                "-init_hw_device",
                "vulkan=flow:NVIDIA",
                "-filter_hw_device",
                "flow",
            ]);
        }
        decoder(&mut g.cmd, o.decoder(), fx.index, &src.codec)?;
        g.cmd.arg("-i").arg(input);
        let (n, d) = o.rate();
        let rate = format!("{n}/{d}");
        if matches!(o.decoder(), Decoder::Qsv | Decoder::Amf) {
            g.add(if src.ten {
                "hwdownload,format=p010le"
            } else {
                "hwdownload,format=nv12"
            });
        }
        g.add("setpts=PTS-STARTPTS");
        if keep && src.full {
            g.add("zscale=rin=full:r=limited,format=yuv420p10le");
        } else if src.hdr() && hdr == Hdr::Sdr {
            g.add(format!("zscale=min=2020_ncl:pin=2020:tin={}:rin={}:t=linear:npl=100,format=gbrpf32le,zscale=p=709,tonemap=tonemap=mobius:desat=2,zscale=t=709:m=709:r=limited,format=yuv420p10le",src.transfer,if src.full{"full"}else{"limited"}));
        } else if !src.hdr() && (native || enhance) {
            let pre = match (src.matrix, src.ten) {
                (0, true) => "format=gbrp10le,",
                (0, false) => "format=gbrp,",
                _ => "",
            };
            g.add(format!("{pre}zscale=min={}:pin={}:tin={}:rin={}:m=709:p=709:t=709:r=limited,format=yuv444p10le",src.matrix,src.primaries,src.transfer,if src.full{"full"}else{"limited"}));
        }
        let mut scaled = false;
        let mut mapped = false;
        if matches!(m, Motion::Vfx | Motion::Vpl) {
            let nv = m == Motion::Vfx;
            scaled = fx.vqe == 0 && sc == Some(if nv { Scaler::Vfx } else { Scaler::Vpl });
            mapped = nv && hdr == Hdr::Vfx && fx.vqe == 0 && (scaled || sc.is_none());
            g.native(o, nv, true, scaled, mapped)?;
        } else {
            g.add("tpad=stop_mode=clone:stop_duration=1");
            g.add(flow(m, o.flow_quality, o.depth == 10, &rate));
            g.add(format!("trim=end_frame={total}"));
            g.rate = o.rate();
        }
        if fx.vqe > 0 {
            g.add(vqe(fx.vqe));
        }
        if let Some(resize) = o.resize.filter(|_| !scaled) {
            if matches!(resize.method, Scaler::Vfx | Scaler::Vpl) {
                let nv = resize.method == Scaler::Vfx;
                mapped = nv && hdr == Hdr::Vfx;
                g.native(o, nv, false, true, mapped)?;
            } else {
                g.size = o.output_size(src.size)?;
                let mut f = resize.filter(g.size, o.depth == 10);
                if fx.index != 0 {
                    f = f.replace(
                        "hwupload_cuda,",
                        &format!("hwupload_cuda=device={},", fx.index),
                    );
                }
                g.add(f);
            }
        }
        if !mapped {
            match hdr {
                Hdr::Vfx => g.native(o, true, false, false, true)?,
                Hdr::Vulkan => g.add(hdr_vulkan()),
                Hdr::Cpu => {
                    source::lut(cache)?;
                    g.add("zscale=min=709:pin=709:tin=709:rin=limited:m=gbr:r=full:p=2020:t=709,format=gbrp16le,lut3d=file=expand.cube:interp=tetrahedral");
                    g.add(pq_yuv());
                }
                _ => (),
            }
        }
        let piped = !g.steps.is_empty();
        if piped && o.audio > 0 {
            g.cmd.arg("-i").arg(input);
        }
        if g.filters.is_empty() {
            g.add("null");
        }
        g.cmd.args([
            "-map",
            "0:v:0",
            "-threads:v",
            "3",
            "-vf",
            &g.filters.join(","),
            "-progress",
            "pipe:2",
        ]);
        o.encode(&mut g.cmd, format)?;
        if keep || enhance {
            g.cmd.args([
                "-color_primaries",
                "bt2020",
                "-color_trc",
                if keep && src.transfer == 18 {
                    "arib-std-b67"
                } else {
                    "smpte2084"
                },
                "-colorspace",
                "bt2020nc",
                "-color_range",
                "tv",
            ]);
        } else if hdr == Hdr::Sdr || native {
            g.cmd.args([
                "-color_primaries",
                "bt709",
                "-color_trc",
                "bt709",
                "-colorspace",
                "bt709",
                "-color_range",
                "tv",
            ]);
        }
        o.mux(&mut g.cmd, format, output, piped)?;
        g.steps.push(("encode", g.cmd));
        Ok(g.steps)
    }
}
