use crate::engine::{Paths, Res, Spec};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

#[derive(Default, Clone, Debug, Serialize)]
pub struct Capabilities {
    pub flags: BTreeSet<String>,
    pub keyframes: bool,
    pub references: bool,
    pub detected: bool,
    preview: bool,
    pub serve: bool,
    draft: bool,
    sparse: bool,
    window: bool,
    strict: bool,
    scale: bool,
    size: bool,
}
impl Capabilities {
    pub fn parse(help: &str) -> Self {
        let flags: BTreeSet<String> = help
            .split_whitespace()
            .map(|s| {
                s.trim_matches(['[', ']', ','])
                    .split('=')
                    .next()
                    .unwrap_or_default()
            })
            .filter(|s| {
                s.starts_with('-')
                    && s.len() > 1
                    && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
            })
            .map(str::to_owned)
            .collect();
        let has = |flag: &str| flags.contains(flag);
        let modes = help.to_ascii_lowercase();
        Self {
            // These are required to reproduce a queued job's canvas, timing and seed.
            detected: ["-p", "-o", "-m", "-s", "-f", "-r"].into_iter().all(has),
            keyframes: has("-t") && modes.contains("fl2va"),
            references: has("-t") && modes.contains("ref2va"),
            preview: has("--preview-dir"),
            serve: has("--serve"),
            draft: has("--draft-scale") && has("--draft-steps"),
            sparse: has("--sparse-attn"),
            window: has("--md-window") && has("--md-overlap") && has("--md-blend"),
            strict: has("--strict-vram"),
            scale: has("--latent-upscaler") && has("--upscale-scale"),
            size: has("--latent-upscaler") && has("--upscale-size"),
            flags,
        }
    }
    pub fn preview(&self) -> bool {
        self.preview
    }
    pub fn has(&self, flag: &str) -> bool {
        self.flags.contains(flag)
    }
    pub fn validate_spec(&self, s: &Spec) -> Res<()> {
        self.check(&s.extensions)?;
        if !self.detected {
            return Err("未识别到兼容的 H3 引擎，请检查引擎路径和运行依赖".into());
        }
        for (requested, supported, name) in [
            (s.mode == "fl2va", self.keyframes, "关键帧"),
            (s.mode == "ref2va", self.references, "参考素材"),
            (s.count("image") > 0, self.has("-i"), "图片输入"),
            (s.count("last") > 0, self.has("--last-image"), "尾帧"),
            (
                s.count("audio") > 0,
                self.has("--reference-audio"),
                "音频参考",
            ),
            (
                s.count("video") > 0,
                self.has("--reference-video"),
                "视频参考",
            ),
            (s.count("lora") > 0, self.has("--lora"), "LoRA"),
            (
                s.assets.iter().any(|a| a.kind == "lora" && a.scale != 1.),
                self.has("--lora-scale"),
                "LoRA 强度",
            ),
            (s.steps > 0, self.has("-l"), "指定采样点"),
            (s.gpu >= 0, self.has("-g"), "指定 GPU"),
            (s.rough > 0, self.has("--rough-mode"), "粗略模式"),
            (s.ram > 0, self.has("--ram-budget"), "内存上限"),
            (s.vram > 0, self.has("--vram-budget"), "显存上限"),
            (s.kv != 6144, self.has("--kv-cache-mib"), "K/V 缓存"),
            (
                s.mode == "ref2va" && s.image_edge != 2048,
                self.has("--reference-short-edge"),
                "参考图短边",
            ),
            (
                s.mode == "ref2va" && s.video_edge != 768,
                self.has("--reference-video-short-edge"),
                "参考视频短边",
            ),
        ] {
            if requested && !supported {
                return Err(format!("当前引擎不支持{name}，请切换引擎或调整任务"));
            }
        }
        Ok(())
    }
    pub fn check(&self, ext: &Extensions) -> Res<()> {
        let up = ext.upscale.as_ref();
        for (selected, available, name) in [
            (ext.draft.is_some(), self.draft, "草稿"),
            (ext.sparse > 0, self.sparse, "稀疏注意力"),
            (ext.window.is_some(), self.window, "滑窗"),
            (ext.strict, self.strict, "严格显存"),
            (
                up.is_some_and(|u| u.scale.is_some()),
                self.scale,
                "超分倍率",
            ),
            (up.is_some_and(|u| u.size.is_some()), self.size, "超分尺寸"),
        ] {
            if selected && !available {
                return Err(format!("当前引擎不支持{name}，请更换引擎或关闭该选项"));
            }
        }
        Ok(())
    }
}

impl Paths {
    pub fn engine_command(&self, cache: &Path) -> Command {
        let mut cmd = Command::new(&self.engine);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        cmd.current_dir(cache);
        for key in ["H3_WEIGHT_TMPDIR", "TEMP", "TMP", "TMPDIR"] {
            cmd.env(key, cache);
        }
        cmd
    }

    pub fn capabilities(&self, cache: &Path) -> Capabilities {
        if !self.engine_file() {
            return Capabilities::default();
        }
        let Ok(mut child) = self
            .engine_command(cache)
            .arg("-h")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
        else {
            return Capabilities::default();
        };
        // Some forks write help to stderr. Drain both pipes before waiting, and
        // bound the wait so an incompatible executable cannot block the queue.
        fn read_help(stream: impl Read + Send + 'static) -> thread::JoinHandle<Vec<u8>> {
            thread::spawn(move || {
                let mut bytes = Vec::new();
                let _ = stream.take(256 * 1024).read_to_end(&mut bytes);
                bytes
            })
        }
        let stdout = read_help(child.stdout.take().unwrap());
        let stderr = read_help(child.stderr.take().unwrap());
        let start = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(_)) if stdout.is_finished() && stderr.is_finished() => break,
                Ok(_) if start.elapsed() < Duration::from_secs(5) => {
                    thread::sleep(Duration::from_millis(10))
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Capabilities::default();
                }
            }
        }
        let output = [
            stdout.join().unwrap_or_default(),
            stderr.join().unwrap_or_default(),
        ]
        .join(&b'\n');
        Capabilities::parse(&String::from_utf8_lossy(&output))
    }
}

#[derive(Default, Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Extensions {
    pub draft: Option<Draft>,
    pub sparse: u32,
    pub window: Option<Window>,
    pub strict: bool,
    pub serve: bool,
    pub upscale: Option<Upscale>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Draft {
    pub scale: f32,
    pub steps: u32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Window {
    pub frames: u32,
    pub overlap: u32,
    pub blend: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Upscale {
    pub dir: PathBuf,
    pub scale: Option<f32>,
    pub size: Option<[u32; 2]>,
}

fn scaled(dim: u32, scale: f32) -> u32 {
    (dim as f32 * scale / 32.).round() as u32 * 32
}

impl Spec {
    pub fn generated_size(&self) -> [u32; 2] {
        let base = [self.width, self.height];
        match &self.extensions.upscale {
            None => base,
            Some(up) => up
                .size
                .unwrap_or_else(|| base.map(|v| scaled(v, up.scale.unwrap_or(1.)))),
        }
    }
}

// DWD adapters select the engine's own decoder and bypass final latent upscaling.
// Only inspect the bounded SafeTensors header, never load the weights here.
fn uses_dwd(path: &Path) -> bool {
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut length = [0u8; 8];
    if file.read_exact(&mut length).is_err() {
        return false;
    }
    let len = u64::from_le_bytes(length);
    if len > 16 * 1024 * 1024 {
        return false;
    }
    let mut metadata = Vec::new();
    if file.take(len).read_to_end(&mut metadata).is_err() {
        return false;
    }
    serde_json::from_slice::<std::collections::BTreeMap<String, serde::de::IgnoredAny>>(&metadata)
        .is_ok_and(|keys| keys.keys().any(|key| key.starts_with("dwd_")))
}

impl Extensions {
    pub fn requires_flags(&self) -> bool {
        self.draft.is_some()
            || self.sparse > 0
            || self.window.is_some()
            || self.strict
            || self.upscale.is_some()
    }
    pub fn validate(&self, s: &Spec) -> Res<()> {
        let mut draft_steps = 0;
        if let Some(d) = &self.draft {
            if !(d.scale > 0. && d.scale < 1.)
                || [s.width, s.height]
                    .iter()
                    .all(|&v| scaled(v, d.scale).max(64) >= v)
            {
                return Err("草稿比例须在 0 和 1 之间，且能缩小画布".into());
            }
            draft_steps = if d.steps == 0 {
                s.steps.saturating_sub(1) / 2
            } else {
                d.steps
            };
            if d.steps > 998 || s.steps != 0 && (s.steps < 3 || draft_steps > s.steps - 2) {
                return Err("草稿需要至少 3 个采样点，并保留至少一步细化".into());
            }
        }
        if self.sparse > 345 {
            return Err("稀疏窗口最多 345 个潜帧".into());
        }
        if let Some(w) = &self.window {
            if w.frames < 22 || w.frames >= s.frames || (w.frames - 5) % 17 != 0 {
                return Err("滑窗须小于单段帧数，从 22 帧起每档增加 17 帧".into());
            }
            if w.overlap == 0
                || w.overlap >= w.frames
                || !matches!(w.blend.as_str(), "pin" | "warmup" | "average")
            {
                return Err("重叠帧须大于 0 且小于滑窗长度，请检查融合方式".into());
            }
            if s.mode != "t2va"
                && !(s.mode == "fl2va"
                    && s.count("image") == 1
                    && s.count("last") + s.count("audio") == 0
                    && w.blend != "average")
            {
                return Err("滑窗支持文生视频或仅首帧，平均融合仅支持文生视频".into());
            }
            if w.blend == "warmup" && s.steps > 0 && s.steps < draft_steps + 3 {
                return Err("预热融合需要保留至少两步全尺寸采样".into());
            }
        }
        if let Some(up) = &self.upscale {
            if self.window.is_none()
                && s.assets
                    .iter()
                    .any(|a| a.kind == "lora" && uses_dwd(&a.path))
            {
                return Err("DWD 解码会跳过最终超分，请关闭超分或移除 DWD LoRA".into());
            }
            let [width, height] = match (up.scale, up.size) {
                (Some(k), None) if k > 1. && k <= 4. => [scaled(s.width, k), scaled(s.height, k)],
                (None, Some(size)) => size,
                _ => return Err("超分请选择一种方式，倍率须大于 1 且不超过 4".into()),
            };
            if width < s.width
                || height < s.height
                || [width, height] == [s.width, s.height]
                || [width, height].iter().any(|v| *v > 4096 || v % 32 != 0)
            {
                return Err("超分尺寸须放大画布，宽高为 32 的倍数且不超过 4096".into());
            }
            if !up.dir.is_absolute() || !up.dir.is_dir() {
                return Err("请选择 3D 潜空间超分模型目录".into());
            }
            for stem in ["upscaler_in", "upscaler_out"] {
                for suffix in ["param", "bin"] {
                    let file = format!("{stem}.ncnn.{suffix}");
                    if !up.dir.join(&file).is_file() {
                        return Err(format!("超分目录缺少 {file}"));
                    }
                }
            }
        }
        Ok(())
    }
    pub fn append(&self, cmd: &mut Command) {
        if let Some(d) = &self.draft {
            cmd.arg("--draft-scale").arg(d.scale.to_string());
            if d.steps > 0 {
                cmd.arg("--draft-steps").arg(d.steps.to_string());
            }
        }
        if self.sparse > 0 {
            cmd.arg("--sparse-attn").arg(self.sparse.to_string());
        }
        if let Some(w) = &self.window {
            cmd.arg("--md-window")
                .arg(w.frames.to_string())
                .arg("--md-overlap")
                .arg(w.overlap.to_string())
                .arg("--md-blend")
                .arg(&w.blend);
        }
        if self.strict {
            cmd.arg("--strict-vram");
        }
        if let Some(up) = &self.upscale {
            cmd.arg("--latent-upscaler").arg(&up.dir);
            if let Some(k) = up.scale {
                cmd.arg("--upscale-scale").arg(k.to_string());
            } else if let Some([w, h]) = up.size {
                cmd.arg("--upscale-size").arg(format!("{w},{h}"));
            }
        }
    }
}
