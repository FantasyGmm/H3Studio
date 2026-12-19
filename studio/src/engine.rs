use serde::{Deserialize, Serialize};
use std::{
    io::Read,
    path::{Path, PathBuf},
    process::Command,
};

pub type Res<T> = Result<T, String>;

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Paths {
    pub engine: PathBuf,
    pub model: PathBuf,
    pub output: PathBuf,
}
impl Paths {
    pub fn bundled_engine(root: &Path) -> Option<PathBuf> {
        #[cfg(target_os = "macos")]
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent().filter(|p| p.ends_with("Contents/MacOS")) {
                let worker = dir.parent()?.join("Helpers").join(binary());
                if worker.is_file() {
                    return Some(worker);
                }
            }
        }
        let worker = root.join("runtime").join("h3").join(binary());
        worker.is_file().then_some(worker)
    }
    pub fn defaults(root: &Path) -> Self {
        let local = root.join("models/h3");
        let model = if local.is_dir() {
            local
        } else {
            std::env::var_os("H3_MODEL_DIR")
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .unwrap_or(local)
        };
        Self {
            engine: Self::bundled_engine(root)
                .unwrap_or_else(|| root.join("engine").join(binary())),
            model,
            output: root.join("data").join("output"),
        }
    }
    pub fn engine_file(&self) -> bool {
        let Some(name) = self.engine.file_name().and_then(|s| s.to_str()) else {
            return false;
        };
        let name = name.to_ascii_lowercase();
        let stem = if cfg!(windows) {
            let Some(stem) = name.strip_suffix(".exe") else {
                return false;
            };
            stem
        } else {
            name.as_str()
        };
        // Accept side-by-side versioned builds without launching unrelated files.
        let Some(suffix) = stem.strip_prefix("h3-ncnn-vulkan") else {
            return false;
        };
        (suffix.is_empty() || suffix.starts_with(['-', '_', '.', ' ']))
            && self.engine.is_absolute()
            && self.engine.is_file()
    }
    pub fn check(&self) -> Res<()> {
        if !self.engine_file() {
            return Err(format!("请选择 {}", binary()));
        }
        if !self.model.is_absolute()
            || !self
                .model
                .join("text_encoder/text_encoder.ncnn.param")
                .is_file()
        {
            return Err("请选择包含 text_encoder 的 h3 模型目录".into());
        }
        if !self.output.is_absolute() {
            return Err("请选择输出目录".into());
        }
        std::fs::create_dir_all(&self.output).map_err(|e| format!("无法创建输出目录 · {e}"))
    }
}

pub fn binary() -> &'static str {
    if cfg!(windows) {
        "h3-ncnn-vulkan.exe"
    } else {
        "h3-ncnn-vulkan"
    }
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Asset {
    pub kind: String,
    pub path: PathBuf,
    #[serde(default)]
    pub scale: f32,
    #[serde(default)]
    pub embedded: bool,
}

// H3 gives a video with an Opus or PCM track a separate <Audio n> label.
// Match the Matroska CodecID element, not arbitrary text in the file.
pub fn embedded_audio(path: &Path) -> bool {
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    let mut header = Vec::new();
    if file.take(1024 * 1024).read_to_end(&mut header).is_err() {
        return false;
    }
    header.windows(8).any(|v| {
        v[0] == 0x86 && (v[1] & 0x80) != 0 && (&v[2..] == b"A_OPUS" || &v[2..] == b"A_PCM/")
    })
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Spec {
    pub mode: String,
    pub prompt: String,
    pub width: u32,
    pub height: u32,
    pub frames: u32,
    pub steps: u32,
    pub seed: u64,
    pub format: String,
    #[serde(default)]
    pub export: Option<crate::export::Export>,
    pub gpu: i32,
    pub ram: u32,
    pub vram: u32,
    pub rough: u32,
    pub kv: u32,
    pub image_edge: u32,
    pub video_edge: u32,
    pub assets: Vec<Asset>,
    pub live: bool,
    #[serde(default)]
    pub extensions: crate::extensions::Extensions,
}

pub fn extension(path: &Path) -> String {
    path.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}

pub fn filters(kind: &str) -> &'static [&'static str] {
    match kind {
        "image" | "last" => &["png", "jpg", "jpeg", "webp"],
        "audio" => &["wav", "webm", "mkv"],
        "video" => &["webm", "mkv"],
        "lora" => &["safetensors"],
        _ => &[],
    }
}

impl Spec {
    pub fn count(&self, kind: &str) -> usize {
        self.assets.iter().filter(|a| a.kind == kind).count()
    }
    pub fn segments(&self) -> usize {
        if self.mode == "fl2va" {
            (self.count("image") + self.count("last"))
                .saturating_sub(1)
                .max(1)
        } else {
            1
        }
    }
    pub fn validate(&self) -> Res<()> {
        let s = self;
        if s.prompt.trim().is_empty() || s.prompt.contains('\0') {
            return Err("请输入提示词".into());
        }
        if ![s.width, s.height]
            .iter()
            .all(|v| (32..=4096).contains(v) && v % 32 == 0)
        {
            return Err("宽高须为 32 至 4096 之间的 32 的倍数".into());
        }
        if !(22..=345).contains(&s.frames) || (s.frames - 5) % 17 != 0 {
            return Err("帧数应为 22 至 345，每档相隔 17 帧".into());
        }
        if s.steps == 1
            || s.steps > 1000
            || s.gpu < -1
            || s.rough > 3
            || s.kv == 0
            || !(32..=4096).contains(&s.image_edge)
            || !(32..=768).contains(&s.video_edge)
            || (s.export.is_none() && !matches!(s.format.as_str(), "webm" | "mkv"))
        {
            return Err("请检查采样与输出参数".into());
        }
        if let Some(export) = &s.export {
            export.validate(&s.format)?;
        }
        let (i, l, v, a) = (
            s.count("image"),
            s.count("last"),
            s.count("video"),
            s.count("audio"),
        );
        match s.mode.as_str() {
            "t2va" if i + l + v + a == 0 => (),
            "fl2va" if v == 0 && l <= 1 && a <= 1 && i + l + a > 0 => (),
            "ref2va" if i + v + a > 0 && i <= 9 && l == 0 && v <= 3 && a <= 3 => (),
            "fl2va" => return Err("请添加关键帧或一份参考音频".into()),
            "ref2va" => return Err("请添加素材，最多 9 张图片、3 段视频和 3 份音频".into()),
            _ => return Err("素材与生成模式不匹配".into()),
        }
        for a in &s.assets {
            if !a.path.is_absolute()
                || !a.path.is_file()
                || !filters(&a.kind).contains(&extension(&a.path).as_str())
                || !a.scale.is_finite()
            {
                return Err(format!("素材不存在或格式不支持 · {}", a.path.display()));
            }
        }
        s.extensions.validate(s)
    }
    pub fn command(
        &self,
        paths: &Paths,
        output: &Path,
        cache: &Path,
        preview: Option<&Path>,
        caps: &crate::extensions::Capabilities,
    ) -> Command {
        let mut cmd = paths.engine_command(cache);
        cmd.arg("-m")
            .arg(&paths.model)
            .args(["-p", self.prompt.trim()])
            .arg("-s")
            .arg(format!("{},{}", self.width, self.height))
            .arg("-r")
            .arg(self.seed.to_string())
            .arg("-o")
            .arg(output);
        if caps.has("-t") {
            cmd.args(["-t", &self.mode]);
        }
        for _ in 0..self.segments() {
            cmd.arg("-f").arg(self.frames.to_string());
        }
        if self.steps > 0 && caps.has("-l") {
            cmd.arg("-l").arg(self.steps.to_string());
        }
        if self.gpu >= 0 {
            cmd.arg("-g").arg(self.gpu.to_string());
        }
        for (flag, value) in [
            ("--ram-budget", self.ram),
            ("--vram-budget", self.vram),
            ("--rough-mode", self.rough),
            ("--kv-cache-mib", self.kv),
        ] {
            if caps.has(flag) {
                cmd.arg(flag).arg(value.to_string());
            }
        }
        if self.mode == "ref2va" {
            for (flag, value) in [
                ("--reference-short-edge", self.image_edge),
                ("--reference-video-short-edge", self.video_edge),
            ] {
                if caps.has(flag) {
                    cmd.arg(flag).arg(value.to_string());
                }
            }
        }
        for a in &self.assets {
            let flag = match a.kind.as_str() {
                "image" => "-i",
                "last" => "--last-image",
                "video" => "--reference-video",
                "audio" => "--reference-audio",
                "lora" => "--lora",
                _ => unreachable!(),
            };
            cmd.arg(flag).arg(&a.path);
            if a.kind == "lora" && caps.has("--lora-scale") {
                cmd.arg("--lora-scale").arg(a.scale.to_string());
            }
        }
        self.extensions.append(&mut cmd);
        if let Some(dir) = preview {
            cmd.arg("--preview-dir").arg(dir);
        }
        cmd
    }
}

#[derive(Default, Clone, Serialize, Deserialize, Debug)]
pub struct Progress {
    pub stage: String,
    pub step: u32,
    pub total: u32,
    pub segment: u32,
    pub seconds: f32,
    pub peak: String,
    pub device: String,
}
fn fraction(s: &str) -> Option<(u32, u32)> {
    let (a, b) = s.split_whitespace().next()?.split_once('/')?;
    let n = a.parse().ok()?;
    let m = b.trim_end_matches([',', ']']).parse().ok()?;
    (n <= m && m > 0).then_some((n, m))
}
impl Progress {
    pub fn read(&mut self, line: &str) {
        let l = line.trim();
        if let Some((head, _)) = l.split_once("]  queueC=") {
            self.device = head.trim_start_matches('[').to_owned()
        }
        if let Some(s) = l.strip_prefix("Estimated selected peak ") {
            self.peak = s.to_owned()
        }
        let sample = if let Some(s) = l.strip_prefix("video VAE ") {
            Some(("音视频解码", s))
        } else if let Some(s) = l.strip_prefix("[PREVIEW] step=") {
            Some(("去噪", s))
        } else if let Some((label, rest)) = l.strip_prefix("DiT[").and_then(|s| s.split_once("] "))
        {
            if label.starts_with("draft ") {
                Some(("草稿", rest))
            } else if label.starts_with("MD average ") {
                Some(("滑窗平均", rest))
            } else if let Some(s) = label.strip_prefix("MD warmup polish ") {
                Some(("滑窗细化", s))
            } else if label.starts_with("MD ") {
                label.split_once(" win ").map(|(_, s)| ("滑窗", s))
            } else {
                None
            }
        } else {
            l.strip_prefix("DiT ").map(|s| ("去噪", s))
        };
        if let Some((stage, (n, m))) = sample.and_then(|(stage, s)| fraction(s).map(|v| (stage, v)))
        {
            self.stage = stage.into();
            self.step = n;
            self.total = m;
            if stage == "音视频解码" {
                self.seconds = 0.;
                return;
            }
            self.seconds = l
                .split_whitespace()
                .rev()
                .nth(1)
                .and_then(|x| x.parse().ok())
                .unwrap_or(0.);
            return;
        }
        if let Some((n, _)) = l.strip_prefix("FL2VA segment ").and_then(fraction) {
            self.segment = n;
            self.step = 0;
            self.stage = "去噪".into();
        }
        let stage = if l.starts_with("latent upscaler 3D") {
            "潜空间超分"
        } else if l.starts_with("Flat-VRAM MultiDiffusion") {
            self.step = 0;
            self.total = 0;
            "滑窗"
        } else if l.starts_with("loading text_encoder") {
            "文本编码"
        } else if l.starts_with("loading vision")
            || l.starts_with("loading vae/encoder")
            || l.starts_with("loading audio_vae/encoder")
        {
            "素材编码"
        } else if l.starts_with("conditioning ")
            || l.starts_with("loading transformer") && l.contains("modulations")
        {
            "准备采样"
        } else if l.starts_with("modulation bank ") || l.starts_with("loading transformer") {
            "加载 DiT"
        } else if l.starts_with("DiT load ") || l.starts_with("packed rows ") {
            "去噪"
        } else if l.starts_with("DiT total ")
            || l.starts_with("loading vae/decoder")
            || l.starts_with("loading audio_vae/decoder")
        {
            self.step = 0;
            self.total = 0;
            self.seconds = 0.;
            "音视频解码"
        } else if l.starts_with("VAE and media") {
            "封装成片"
        } else {
            return;
        };
        self.stage = stage.into();
    }
}
