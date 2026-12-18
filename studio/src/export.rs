use crate::engine::{Res, Spec};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    process::Command,
};

pub const CONTAINERS: &[&str] = &["mp4", "mov", "mkv", "webm", "avi", "ts"];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Encoder {
    #[default]
    Cpu,
    Nvenc,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Motion {
    #[default]
    Off,
    Cpu,
    Nvidia,
    Amd,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Export {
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
    pub fn validate_input(&self, from: u32) -> Res<()> {
        if self.motion != Motion::Off && self.fps <= from {
            return Err("插帧需要高于源视频的输出帧率".into());
        }
        if self.motion == Motion::Amd && from.checked_mul(2) != Some(self.fps) {
            return Err("AMD AMF 插帧仅支持两倍帧率".into());
        }
        Ok(())
    }
    pub fn gpu_motion(&self) -> bool {
        matches!(self.motion, Motion::Nvidia | Motion::Amd)
    }
    pub fn stage(&self) -> String {
        let method = match self.motion {
            Motion::Off => "",
            Motion::Cpu => "CPU 插帧 · ",
            Motion::Nvidia => "NVIDIA 光流 · ",
            Motion::Amd => "AMD 插帧 · ",
        };
        format!(
            "{method}{} 编码",
            if self.nvenc() { "NVENC" } else { "CPU" }
        )
    }
    pub fn retry_software(&mut self, failure: &str) -> bool {
        if !self.fallback {
            return false;
        }
        let reason = failure.to_ascii_lowercase();
        if [
            "no space left",
            "permission denied",
            "disk full",
            "read-only file system",
            "file exists",
            "已取消",
            "已存在",
            "引擎启动失败",
        ]
        .iter()
        .any(|s| reason.contains(s))
        {
            return false;
        }
        // FFmpeg also names the output encoder when upstream filters deliver
        // no frames. Those downstream EOF messages do not mean NVENC failed.
        let encode_error = reason.lines().any(|l| {
            (l.contains("_nvenc") && !l.starts_with("[vost#") && !l.contains("before eof"))
                || l.contains("nvencode")
                || l.contains("no nvenc capable devices")
        });
        let flow_error = [
            "fruc_vulkan",
            "vulkan=",
            "vulkan @",
            "optical flow",
            "frc_amf",
            "amfrt",
            "src: amf",
            "error reinitializing filters",
            "hwupload",
            "hwdownload",
        ]
        .iter()
        .any(|s| reason.contains(s));
        if self.nvdec && !flow_error && !encode_error {
            self.nvdec = false;
        } else if self.gpu_motion() && (flow_error || !encode_error) {
            self.motion = Motion::Cpu;
        } else if self.nvenc() {
            self.encoder = Encoder::Cpu;
            self.cbr = false;
            self.quality = self.quality.min(51);
            self.speed = 2;
        } else if self.nvdec {
            self.nvdec = false;
        } else if self.gpu_motion() {
            self.motion = Motion::Cpu;
        } else {
            return false;
        }
        true
    }
    pub fn nvenc(&self) -> bool {
        self.encoder == Encoder::Nvenc
    }
    pub fn encoder_name(&self) -> Res<&'static str> {
        match (self.encoder, self.codec.as_str()) {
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
        if self.cbr && (!self.nvenc() || self.bitrate == 0) {
            return Err("固定码率需要选择 NVENC 并指定视频码率".into());
        }
        let max_quality = if self.nvenc() && self.codec == "av1" {
            63
        } else {
            51
        };
        if self.nvenc() && self.bitrate == 0 && self.quality == 0 {
            return Err("NVENC 的 CQ 值须大于 0".into());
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
            || self.speed > if self.nvenc() { 6 } else { 4 }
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
        match self.fps {
            23976 => (24000, 1001),
            29970 => (30000, 1001),
            59940 => (60000, 1001),
            119880 => (120000, 1001),
            n => (n.into(), 1000),
        }
    }
    pub fn frame_count(&self, s: &Spec) -> u64 {
        let (n, d) = self.rate();
        ((s.total_frames() * n + 12 * d) / (24 * d)).max(1)
    }
    pub fn command(
        &self,
        s: &Spec,
        exe: &Path,
        input: &Path,
        output: &Path,
        cache: &Path,
    ) -> Res<Command> {
        self.validate(&s.format)?;
        let mut cmd = Command::new(exe);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS
            cmd.creation_flags(0x08004000);
        }
        cmd.current_dir(cache)
            .env("TEMP", cache)
            .env("TMP", cache)
            .env("TMPDIR", cache)
            .env("CUDA_CACHE_PATH", cache)
            .args([
                "-hide_banner",
                "-nostdin",
                "-n",
                "-loglevel",
                "error",
                "-nostats",
                "-progress",
                "pipe:2",
                "-filter_threads",
                "2",
                "-threads",
                "2",
            ]);
        if self.motion == Motion::Nvidia {
            cmd.args([
                "-init_hw_device",
                "vulkan=flow:NVIDIA",
                "-filter_hw_device",
                "flow",
            ]);
        }
        if self.nvdec {
            cmd.args(["-hwaccel", "cuda"]);
        }
        cmd.arg("-i")
            .arg(input)
            .args(["-map", "0:v:0", "-threads:v", "3"]);
        let (n, d) = self.rate();
        let rate = format!("{n}/{d}");
        let convert = match self.motion {
            Motion::Cpu => {
                format!("minterpolate=fps={rate}:mi_mode=mci:mc_mode=aobmc:me_mode=bidir")
            }
            Motion::Nvidia => {
                let perf = match self.flow_quality {
                    FlowQuality::Fast => "fast",
                    FlowQuality::Medium => "medium",
                    FlowQuality::Slow => "slow",
                };
                let planar = if self.codec == "prores" {
                    "yuv422p10le"
                } else if self.depth == 10 {
                    "yuv420p10le"
                } else {
                    "yuv420p"
                };
                // FRUC can retain the source sample duration on its last frame.
                // Normalize durations on the requested time base before trimming.
                format!("format={planar},hwupload,fruc_vulkan=fps={rate}:perf={perf},hwdownload,format={planar},fps={rate}:round=near")
            }
            Motion::Amd => {
                let profile = match self.flow_quality {
                    FlowQuality::Fast => "low",
                    FlowQuality::Medium => "high",
                    FlowQuality::Slow => "super",
                };
                let pix = if self.depth == 10 { "p010le" } else { "nv12" };
                format!("format={pix},frc_amf=profile={profile},hwdownload,format={pix},fps={rate}:round=near")
            }
            Motion::Off => format!("fps={rate}:round=near"),
        };
        // Extend the final sample so minterpolate can flush its lookahead. Bound video
        // by frame count instead of -shortest to preserve fractional-rate endings.
        let vf = format!(
            "setpts=PTS-STARTPTS,tpad=stop_mode=clone:stop_duration=1,{convert},trim=end_frame={}",
            self.frame_count(s)
        );
        cmd.arg("-vf").arg(vf);
        let codec = self.codec.as_str();
        let encoder = self.encoder_name()?;
        let pix = if codec == "prores" {
            "yuv422p10le"
        } else if self.nvenc() {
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
        if codec == "hevc" && matches!(s.format.as_str(), "mp4" | "mov") {
            cmd.args(["-tag:v", "hvc1"]);
        }
        if self.nvenc() {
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
        if self.audio == 0 {
            cmd.arg("-an");
        } else {
            let audio = match s.format.as_str() {
                "webm" => "libopus",
                "avi" => "libmp3lame",
                "mov" if codec == "prores" => "pcm_s24le",
                _ => "aac",
            };
            cmd.args([
                "-map",
                "0:a:0?",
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
        if matches!(s.format.as_str(), "mp4" | "mov") {
            cmd.args(["-movflags", "+faststart"]);
        }
        cmd.arg(output);
        Ok(cmd)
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
