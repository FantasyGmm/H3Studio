mod pipeline;
pub mod probe;
pub mod source;
use crate::engine::{Res, Spec};
use serde::{Deserialize, Serialize};
use source::Source;
use std::{
    path::{Path, PathBuf},
    process::Command,
};

pub const CONTAINERS: &[&str] = &["mp4", "mov", "mkv", "webm", "avi", "ts"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scaler {
    Cpu,
    Cuda,
    Vulkan,
    Amd,
    Rtx,
    RtxDriver,
    Auto,
    Vfx,
    Vpl,
    Qsv,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Resize {
    pub method: Scaler,
    pub percent: u32,
}
impl Resize {
    fn filter(self, [w, h]: [u32; 2], ten: bool) -> String {
        let pix = if ten { "p010le" } else { "nv12" };
        let planar = if ten { "yuv420p10le" } else { "yuv420p" };
        let rgb = if ten { "rgba64le" } else { "rgba" };
        match self.method{
            Scaler::Qsv=>format!("format={pix},hwupload=extra_hw_frames=32,scale_qsv=w={w}:h={h}:mode=hq:format={pix},hwdownload,format={pix}"),
            Scaler::Vfx|Scaler::Vpl|Scaler::Auto=>unreachable!("native scaler passed to FFmpeg"),
            Scaler::Cpu=>format!("scale=w={w}:h={h}:flags=lanczos"),
            Scaler::Cuda=>format!("format={pix},hwupload_cuda,scale_cuda=w={w}:h={h}:interp_algo=lanczos,hwdownload,format={pix}"),
            Scaler::Vulkan=>format!("libplacebo=w={w}:h={h}:upscaler=ewa_lanczos:format={planar}"),
            Scaler::Amd if cfg!(windows)&& !ten =>format!("format=rgba,sr_amf=w={w}:h={h}:format=rgba:algorithm=sr1-1,hwdownload,format=rgba,format=rgb24"),
            Scaler::Amd=>format!("format={pix},sr_amf=w={w}:h={h}:algorithm=sr1-0,hwdownload,format={pix}"),
            Scaler::Rtx|Scaler::RtxDriver=>{
                let model=if self.method==Scaler::RtxDriver{"vsr_drv_cuda"}else{"vsr_cuda"};
                format!("format={rgb},hwupload_cuda,{model}=w={w}:h={h}:quality=3,hwdownload,format={rgb}")
            }
        }
    }
}

pub(crate) fn supported_scalers(text: &str, drivers: &crate::Accelerators) -> Vec<Scaler> {
    let has = |name: &str| {
        text.lines()
            .any(|l| l.split_whitespace().nth(1) == Some(name))
    };
    let cuda = drivers.nvdec && has("hwupload_cuda") && has("hwdownload");
    [
        (Scaler::Cpu, has("scale")),
        (Scaler::Cuda, cuda && has("scale_cuda")),
        (Scaler::Vulkan, drivers.vulkan && has("libplacebo")),
        (
            Scaler::Amd,
            drivers.amd && has("sr_amf") && has("hwdownload"),
        ),
        (Scaler::Rtx, cuda && has("vsr_cuda")),
        (Scaler::RtxDriver, cuda && has("vsr_drv_cuda")),
    ]
    .into_iter()
    .filter_map(|(m, b)| b.then_some(m))
    .collect()
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Encoder {
    #[default]
    Cpu,
    Nvenc,
    Auto,
    Amf,
    Qsv,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Motion {
    #[default]
    Off,
    Cpu,
    Nvidia,
    Amd,
    Auto,
    Vfx,
    Vpl,
    Qsv,
}
fn read_motion<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Motion, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Saved {
        Legacy(bool),
        Named(Motion),
    }
    Ok(match Saved::deserialize(d)? {
        Saved::Legacy(false) => Motion::Off,
        Saved::Legacy(true) => Motion::Cpu,
        Saved::Named(m) => m,
    })
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FlowQuality {
    Fast,
    #[default]
    Medium,
    Slow,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Decoder {
    #[default]
    Cpu,
    Auto,
    Nvdec,
    Amf,
    Qsv,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Hdr {
    #[default]
    Off,
    Auto,
    Vfx,
    Vulkan,
    Cpu,
    Sdr,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Effects {
    pub decoder: Decoder,
    pub hdr: Hdr,
    pub strict_hdr: bool,
    pub peak: u32,
    pub vsr_quality: u32,
    pub strength: u32,
    pub vqe: u32,
    pub device: String,
    #[serde(skip)]
    pub index: u32,
    #[serde(skip)]
    pub dxgi: u32,
}
impl Default for Effects {
    fn default() -> Self {
        Self {
            decoder: Decoder::Cpu,
            hdr: Hdr::Off,
            strict_hdr: false,
            peak: 1000,
            vsr_quality: 18,
            strength: 100,
            vqe: 0,
            device: String::new(),
            index: 0,
            dxgi: 0,
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Export {
    #[serde(flatten)]
    pub fx: Effects,
    #[serde(default)]
    pub resize: Option<Resize>,
    #[serde(default)]
    pub encoder: Encoder,
    #[serde(default)]
    pub cbr: bool,
    pub codec: String,
    // Integer milliframes/s. NTSC labels map to exact rational time bases below.
    pub fps: u32,
    #[serde(default, deserialize_with = "read_motion")]
    pub motion: Motion,
    #[serde(default)]
    pub flow_quality: FlowQuality,
    #[serde(default)]
    pub fallback: bool,
    #[serde(default)]
    pub nvdec: bool,
    pub quality: u32,
    pub bitrate: u32,
    pub speed: usize,
    pub gop: u32,
    pub depth: u32,
    pub audio: u32,
    pub profile: usize,
    pub keep: bool,
}
impl Export {
    pub fn output_size(&self, input: [u32; 2]) -> Res<[u32; 2]> {
        let Some(o) = self.resize else {
            return Ok(input);
        };
        if !matches!(o.percent, 150 | 200 | 300 | 400) || input.iter().any(|&n| n == 0 || n > 8192)
        {
            return Err("请检查放大倍率和源视频尺寸".into());
        }
        let size = input.map(|n| ((n * o.percent + 100) / 200) * 2);
        if size.iter().any(|&n| n > 8192) {
            return Err("放大后宽高不能超过 8192 像素".into());
        }
        Ok(size)
    }
    pub fn validate_input(&self, from: u32) -> Res<()> {
        if self.motion != Motion::Off && self.fps <= from {
            return Err("插帧需要高于源视频的输出帧率".into());
        }
        if self.motion == Motion::Amd && !self.double_rate(source::rate(from)) {
            return Err("AMD AMF 插帧仅支持两倍帧率".into());
        }
        Ok(())
    }
    pub fn decoder(&self) -> Decoder {
        if self.nvdec {
            Decoder::Nvdec
        } else {
            self.fx.decoder
        }
    }
    pub fn hardware(&self) -> bool {
        self.encoder != Encoder::Cpu
    }
    pub fn gpu_motion(&self) -> bool {
        !matches!(self.motion, Motion::Cpu | Motion::Off)
    }
    pub fn gpu(&self) -> bool {
        self.hardware()
            || self.decoder() != Decoder::Cpu
            || self.gpu_motion()
            || self.fx.vqe > 0
            || self.resize.is_some_and(|r| r.method != Scaler::Cpu)
            || matches!(self.fx.hdr, Hdr::Vfx | Hdr::Vulkan | Hdr::Auto)
    }
    pub fn stage(&self) -> String {
        let mut s = Vec::new();
        if self.motion != Motion::Off {
            s.push(match self.motion {
                Motion::Cpu => "CPU 插帧",
                Motion::Nvidia => "NVIDIA 光流",
                Motion::Amd => "AMF 插帧",
                Motion::Qsv => "QSV 帧率转换",
                Motion::Vpl => "Intel AI 插帧",
                Motion::Vfx => "RTX VFG",
                _ => "自动插帧",
            });
        }
        if self.fx.vqe > 0 {
            s.push("AMF VQE");
        }
        if let Some(r) = self.resize {
            s.push(match r.method {
                Scaler::Cpu => "CPU 放大",
                Scaler::Cuda => "CUDA 放大",
                Scaler::Vulkan => "Vulkan 放大",
                Scaler::Amd => "AMD 超分",
                Scaler::Qsv => "Intel 硬件缩放",
                Scaler::Vpl => "Intel AI 超分",
                Scaler::Auto => "自动放大",
                _ => "RTX VSR",
            });
        }
        if self.fx.hdr != Hdr::Off {
            s.push(match self.fx.hdr {
                Hdr::Vfx => "RTX TrueHDR",
                Hdr::Vulkan => "Vulkan HDR",
                Hdr::Cpu => "CPU HDR",
                Hdr::Sdr => "HDR 转 SDR",
                _ => "HDR",
            });
        }
        s.push(match self.encoder {
            Encoder::Cpu => "CPU 编码",
            Encoder::Nvenc => "NVENC 编码",
            Encoder::Amf => "AMF 编码",
            Encoder::Qsv => "QSV 编码",
            Encoder::Auto => "自动编码",
        });
        s.join(" · ")
    }
    pub fn retry_software(&mut self, failure: &str) -> bool {
        if !self.fallback {
            return false;
        }
        let text = failure.to_ascii_lowercase();
        let has = |keys: &[&str]| keys.iter().any(|s| text.contains(s));
        if has(&[
            "no space left",
            "permission denied",
            "access is denied",
            "disk full",
            "read-only file system",
            "file exists",
            "invalid data found",
            "corrupt",
            "invalid nal",
            "moov atom not found",
            "error opening input",
            "已取消",
            "已存在",
            "引擎启动失败",
            "权限",
            "空间不足",
            "数据损坏",
        ]) {
            return false;
        }
        let decode = self.decoder() != Decoder::Cpu;
        let motion = self.gpu_motion();
        let scale = self.resize.is_some_and(|r| r.method != Scaler::Cpu);
        let hdr = matches!(self.fx.hdr, Hdr::Vfx | Hdr::Vulkan | Hdr::Auto);
        let vqe = self.fx.vqe > 0;
        let encode = self.hardware();
        let encoding = text.lines().any(|l| {
            !l.starts_with("[vost#")
                && !l.contains("before eof")
                && (l.contains("_nvenc")
                    || l.contains("_qsv @")
                    || l.contains("_amf @")
                    || l.contains("nvencode")
                    || l.contains("no nvenc capable"))
        });
        let stage = if encode
            && self.encoder == Encoder::Qsv
            && self.decoder() != Decoder::Qsv
            && self.motion != Motion::Qsv
            && !self.resize.is_some_and(|r| r.method == Scaler::Qsv)
            && has(&["qsv=qs:", "[qsv @"])
        {
            5
        } else if decode
            && has(&[
                "[decode]",
                "_cuvid",
                "hwaccel",
                "decode error",
                "decoder",
                "device setup failed",
            ])
        {
            0
        } else if vqe && has(&["vqe_amf", "[vqe]"]) {
            1
        } else if hdr && has(&["truehdr", "[hdr]", "inverse_tonemapping"]) {
            2
        } else if scale
            && has(&[
                "[scale]",
                "videosuperres",
                "scale_qsv",
                "scale_cuda",
                "vsr_cuda",
                "vsr_drv_cuda",
                "sr_amf",
                "hwupload_cuda",
            ])
        {
            3
        } else if motion
            && has(&[
                "[motion]",
                "videoframegeneration",
                "fruc_vulkan",
                "optical flow",
                "frc_amf",
                "vpp_qsv",
                "src: amf",
                "vulkan=flow",
            ])
        {
            4
        } else if encode
            && (encoding || has(&["[encode]", "error while opening encoder", "unknown encoder"]))
        {
            5
        } else if hdr && has(&["libplacebo", "vulkan", "hdr"]) {
            2
        } else if scale && has(&["libplacebo", "vulkan"]) {
            3
        } else if decode {
            0
        } else if motion {
            4
        } else if vqe {
            1
        } else if scale {
            3
        } else if hdr {
            2
        } else if encode {
            5
        } else {
            return false;
        };
        match stage {
            0 => {
                self.nvdec = false;
                self.fx.decoder = Decoder::Cpu;
            }
            1 => self.fx.vqe = 0,
            2 => self.fx.hdr = Hdr::Cpu,
            3 => self.resize.as_mut().unwrap().method = Scaler::Cpu,
            4 => self.motion = Motion::Cpu,
            _ => {
                self.encoder = Encoder::Cpu;
                self.cbr = false;
                self.speed = 2;
                self.quality = self.quality.min(51);
            }
        }
        true
    }
    pub fn nvenc(&self) -> bool {
        self.encoder == Encoder::Nvenc
    }
    pub fn encoder_name(&self) -> Res<&'static str> {
        match (self.encoder, self.codec.as_str()) {
            (Encoder::Amf, "h264") => Ok("h264_amf"),
            (Encoder::Amf, "hevc") => Ok("hevc_amf"),
            (Encoder::Amf, "av1") => Ok("av1_amf"),
            (Encoder::Qsv, "h264") => Ok("h264_qsv"),
            (Encoder::Qsv, "hevc") => Ok("hevc_qsv"),
            (Encoder::Qsv, "av1") => Ok("av1_qsv"),
            (Encoder::Auto, "h264" | "hevc" | "av1") => Ok("auto"),
            (Encoder::Nvenc, "av1") => Ok("av1_nvenc"),
            (Encoder::Nvenc, "hevc") => Ok("hevc_nvenc"),
            (Encoder::Nvenc, "h264") => Ok("h264_nvenc"),
            (Encoder::Nvenc, _) => Err("NVENC 仅支持 H.264、H.265 和 AV1".into()),
            (Encoder::Cpu, "h264") => Ok("libx264"),
            (Encoder::Cpu, "hevc") => Ok("libx265"),
            (Encoder::Cpu, "av1") => Ok("libaom-av1"),
            (Encoder::Cpu, "vp9") => Ok("libvpx-vp9"),
            (Encoder::Cpu, "prores") => Ok("prores_ks"),
            (Encoder::Cpu, "mpeg4") => Ok("mpeg4"),
            _ => Err("视频编码不受支持".into()),
        }
    }
    pub fn validate(&self, format: &str) -> Res<()> {
        self.encoder_name()?;
        if !(400..=2000).contains(&self.fx.peak)
            || !(16..=19).contains(&self.fx.vsr_quality)
            || self.fx.strength > 100
            || self.fx.vqe != 0 && !(2..=40).contains(&self.fx.vqe)
            || self.fx.device.len() > 160
        {
            return Err("请检查视频增强参数".into());
        }
        if !matches!(self.fx.hdr, Hdr::Off | Hdr::Sdr)
            && (self.depth != 10
                || !matches!(self.codec.as_str(), "av1" | "hevc")
                || !matches!(format, "mp4" | "mov" | "mkv" | "webm" | "ts"))
        {
            return Err("HDR 需要 H.265 或 AV1 的 10 位输出".into());
        }
        if matches!(self.encoder, Encoder::Amf | Encoder::Qsv)
            && self.codec == "h264"
            && self.depth == 10
        {
            return Err("当前编码方式不支持 H.264 10 位".into());
        }
        if self.fx.strict_hdr && self.fx.hdr == Hdr::Sdr {
            return Err("HDR 转 SDR 不能同时要求 HDR 输出".into());
        }
        if self.fx.decoder != Decoder::Cpu && self.nvdec {
            return Err("重复的解码设置".into());
        }
        if self.cbr && (!self.hardware() || self.bitrate == 0) {
            return Err("固定码率需要选择硬件编码 并指定视频码率".into());
        }
        let max_quality = if self.nvenc() && self.codec == "av1" {
            63
        } else {
            51
        };
        if self.hardware() && self.bitrate == 0 && self.quality == 0 {
            return Err("硬件编码的质量值须大于 0".into());
        }
        let codecs: &[&str] = match format {
            "mp4" => &["h264", "hevc", "av1"],
            "mov" => &["h264", "hevc", "prores"],
            "mkv" => &["h264", "hevc", "av1", "vp9"],
            "webm" => &["vp9", "av1"],
            "avi" => &["mpeg4"],
            "ts" => &["h264", "hevc"],
            _ => &[],
        };
        if !codecs.contains(&self.codec.as_str()) {
            return Err("该封装不支持所选视频编码".into());
        }
        if !(1000..=120000).contains(&self.fps)
            || self.speed
                > match self.encoder {
                    Encoder::Cpu => 4,
                    Encoder::Amf => 2,
                    _ => 6,
                }
            || self.gop > 2000
            || self.profile > 3
            || self.quality > max_quality
            || self.bitrate > 500000
            || (self.bitrate > 0 && self.bitrate < 100)
            || ![0, 96, 128, 160, 192, 256, 320].contains(&self.audio)
            || !(self.depth == 8
                || self.depth == 10
                    && matches!(
                        self.codec.as_str(),
                        "h264" | "av1" | "hevc" | "vp9" | "prores"
                    ))
        {
            return Err("请检查帧率、画质和码率范围".into());
        }
        if self.codec == "mpeg4" && self.bitrate == 0 && !(1..=31).contains(&self.quality) {
            return Err("MPEG-4 的质量值须在 1 至 31 之间".into());
        }
        Ok(())
    }
    pub fn rate(&self) -> (u64, u64) {
        source::rate(self.fps)
    }
    pub fn frame_count(&self, s: &Spec) -> u64 {
        let (n, d) = self.rate();
        ((s.total_frames() * n + 12 * d) / (24 * d)).max(1)
    }
    #[cfg(test)]
    pub fn command(
        &self,
        s: &Spec,
        exe: &Path,
        input: &Path,
        output: &Path,
        cache: &Path,
        input_size: [u32; 2],
    ) -> Res<Command> {
        let src = Source {
            size: input_size,
            rate: (24, 1),
            duration: s.total_frames() as f64 / 24.,
            frames: s.total_frames(),
            codec: "av1".into(),
            matrix: 1,
            primaries: 1,
            transfer: 1,
            ..Default::default()
        };
        let mut cmds = self.pipeline(&s.format, exe, input, output, cache, &src)?;
        if cmds.len() != 1 {
            return Err("需要原生视频处理组件".into());
        }
        Ok(cmds.remove(0).1)
    }
    pub(super) fn encode(&self, cmd: &mut Command, format: &str) -> Res<()> {
        let codec = self.codec.as_str();
        let encoder = self.encoder_name()?;
        let pix = if codec == "prores" {
            "yuv422p10le"
        } else if self.hardware() {
            if self.depth == 10 {
                "p010le"
            } else {
                "nv12"
            }
        } else if self.depth == 10 {
            "yuv420p10le"
        } else {
            "yuv420p"
        };
        cmd.args(["-c:v", encoder, "-pix_fmt", pix]);
        if self.gop > 0 && codec != "prores" {
            cmd.arg("-g").arg(self.gop.to_string());
        }
        if codec == "hevc" && matches!(format, "mp4" | "mov") {
            cmd.args(["-tag:v", "hvc1"]);
        }
        if self.nvenc() {
            cmd.arg("-gpu").arg(self.fx.index.to_string());
            cmd.arg("-preset")
                .arg(format!("p{}", self.speed + 1))
                .args(["-tune", "hq"]);
            if self.depth == 10 {
                match codec {
                    "h264" => {
                        cmd.args(["-profile:v", "high10"]);
                    }
                    "hevc" => {
                        cmd.args(["-profile:v", "main10"]);
                    }
                    _ => (),
                }
            }
            if self.bitrate == 0 {
                // NVENC uses target quality in VBR mode. Zero bitrate removes FFmpeg's default target.
                cmd.args(["-rc", "vbr", "-b:v", "0", "-cq"])
                    .arg(self.quality.to_string());
            } else {
                let rate = format!("{}k", self.bitrate);
                cmd.args(["-rc", if self.cbr { "cbr" } else { "vbr" }, "-b:v", &rate]);
                if self.cbr {
                    cmd.args(["-maxrate", &rate, "-bufsize"])
                        .arg(format!("{}k", self.bitrate * 2));
                }
            }
        } else if self.encoder == Encoder::Amf {
            let preset = ["speed", "balanced", "quality"][self.speed];
            cmd.args(["-quality", preset, "-usage", "transcoding"]);
            if self.bitrate == 0 {
                let q = if codec == "av1" {
                    self.quality * 4
                } else {
                    self.quality
                }
                .to_string();
                cmd.args(["-rc", "cqp", "-qp_i", &q, "-qp_p", &q]);
                if codec == "h264" {
                    cmd.args(["-qp_b", &q]);
                }
            } else {
                let target = format!("{}k", self.bitrate);
                cmd.args([
                    "-rc",
                    if self.cbr { "cbr" } else { "vbr_peak" },
                    "-b:v",
                    &target,
                    "-maxrate",
                    &format!("{}k", self.bitrate * if self.cbr { 1 } else { 2 }),
                    "-bufsize",
                    &format!("{}k", self.bitrate * 2),
                ]);
            }
        } else if self.encoder == Encoder::Qsv {
            cmd.args([
                "-preset",
                [
                    "veryfast", "faster", "fast", "medium", "slow", "slower", "veryslow",
                ][self.speed],
            ]);
            if self.bitrate == 0 {
                cmd.arg("-global_quality").arg(self.quality.to_string());
            } else {
                let rate = format!("{}k", self.bitrate);
                cmd.args([
                    "-b:v",
                    &rate,
                    "-maxrate",
                    &format!("{}k", self.bitrate * if self.cbr { 1 } else { 2 }),
                ]);
                if self.cbr {
                    cmd.args(["-minrate", &rate]);
                }
            }
        } else if codec == "prores" {
            cmd.arg("-profile:v").arg(self.profile.to_string());
        } else {
            if self.bitrate > 0 {
                cmd.arg("-b:v").arg(format!("{}k", self.bitrate));
            } else {
                if matches!(codec, "vp9" | "av1") {
                    cmd.args(["-b:v", "0"]);
                }
                cmd.arg(if codec == "mpeg4" { "-q:v" } else { "-crf" })
                    .arg(self.quality.to_string());
            }
            match codec {
                "h264" | "hevc" => {
                    cmd.args([
                        "-preset",
                        ["ultrafast", "veryfast", "medium", "slow", "veryslow"][self.speed],
                    ]);
                    if codec == "hevc" {
                        cmd.args(["-x265-params", "pools=2:frame-threads=2:log-level=error"]);
                    }
                }
                "vp9" | "av1" => {
                    cmd.args([
                        "-row-mt",
                        "1",
                        "-cpu-used",
                        ["8", "6", "4", "3", "2"][self.speed],
                    ]);
                }
                _ => (),
            }
        }
        Ok(())
    }
    pub(super) fn mux(
        &self,
        cmd: &mut Command,
        format: &str,
        output: &Path,
        external_audio: bool,
    ) -> Res<()> {
        let codec = self.codec.as_str();
        if self.audio == 0 {
            cmd.arg("-an");
        } else {
            let audio = match format {
                "webm" => "libopus",
                "avi" => "libmp3lame",
                "mov" if codec == "prores" => "pcm_s24le",
                _ => "aac",
            };
            cmd.args([
                "-map",
                if external_audio { "1:a:0?" } else { "0:a:0?" },
                "-c:a",
                audio,
                "-ar",
                "48000",
                "-af",
                "asetpts=PTS-STARTPTS",
            ]);
            if audio != "pcm_s24le" {
                cmd.arg("-b:a").arg(format!("{}k", self.audio));
            }
        }
        if matches!(format, "mp4" | "mov") {
            cmd.args(["-movflags", "+faststart"]);
        }
        cmd.arg(output);
        Ok(())
    }
}

pub fn ffmpeg(root: &Path) -> Res<PathBuf> {
    let name = if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };
    let path = root.join("tools/media").join(name);
    if path.is_file() {
        return Ok(path);
    }
    #[cfg(not(windows))]
    if let Some(dir) = std::env::var_os("PATH") {
        for d in std::env::split_paths(&dir).filter(|d| d.is_absolute()) {
            if d.join(name).is_file() {
                return Ok(d.join(name));
            }
        }
    }
    // Apps started from Finder generally don't inherit Homebrew's PATH.
    #[cfg(target_os = "macos")]
    {
        let brew = Path::new("/opt/homebrew/bin/ffmpeg");
        if brew.is_file() {
            return Ok(brew.to_owned());
        }
    }
    Err(format!("缺少编码器 · {}", path.display()))
}

impl Spec {
    pub fn total_frames(&self) -> u64 {
        self.frames.saturating_sub(1) as u64 * self.segments() as u64 + 1
    }
    pub fn engine_format(&self) -> &str {
        if self.export.is_some() {
            "mkv"
        } else {
            &self.format
        }
    }
}
