# 开发与测试

[返回首页](../README.md) · [创作与导出](USAGE.md)

## 工程结构

| 位置 | 用途 |
| --- | --- |
| `ui/` | 原生前端，包含创作页、设置弹窗、作品库和预览区。Tauri 在编译时嵌入静态文件 |
| `studio/src/main.rs` | 应用生命周期、文件选择、前端命令及媒体文件访问授权 |
| `studio/src/engine.rs` | 模型与素材检查、H3 命令生成、引擎日志解析 |
| `studio/src/queue.rs` | 队列持久化、进程管理、取消及失败重试 |
| `studio/src/export.rs` | FFmpeg 参数、编解码、帧率转换和回退策略 |
| `studio/src/tests.rs`、`tests/helper.rs` | Rust 测试与替代引擎的测试进程 |
| `studio/vendor/embed-resource/` | 基于 3.0.12 的本地补丁，移除依赖 vswhom 的 Visual Studio 查找回退，保留 RC 与 SDK 查找及原许可证 |

## 构建

请使用近期版本的 Rust stable，并按 [Tauri 平台前置条件](https://v2.tauri.app/start/prerequisites/) 安装系统依赖。项目使用已提交的 `studio/Cargo.lock`。在 Windows 上可直接运行根目录的 `build.ps1`。脚本把构建产物放入 `build/`，把临时文件放入 `work/tmp/`，并将可执行文件复制到仓库根目录。更新正在运行的程序前请先退出应用。

普通源码检出会使用本机工具链和 Cargo 缓存。如果目录中已有完整的便携工具链、SDK、链接库和离线缓存，`env.ps1` 会通过 `tools/local/bin/cargo.exe` 检测并启用这套环境。脚本不会全局安装软件。

也可直接使用 Cargo。示例中的 `--target-dir build` 让开发版可执行文件从项目根目录查找引擎与数据。

```sh
cargo build --release --locked --manifest-path studio/Cargo.toml --target-dir build
cargo test --release --locked --manifest-path studio/Cargo.toml --target-dir build
cargo fmt --manifest-path studio/Cargo.toml --check
```

Linux 和 macOS 使用 `engine/h3-ncnn-vulkan` 与 `tools/media/ffmpeg`，也支持从 PATH 查找 FFmpeg。macOS 还会检查 `/opt/homebrew/bin/ffmpeg`。请确认引擎和 FFmpeg 具有执行权限。

## 自动构建

[Desktop packages](../.github/workflows/desktop.yml) 在推送到 `main` 或 `ci/**`、推送 `v*` 标签及提交到 `main` 的拉取请求时运行。工作流进入默认分支后也可从 Actions 页面手动运行。

每个平台检查前端脚本，编译发布版并用辅助进程运行后端测试。CI 不下载模型，也不运行依赖 FFmpeg 或显卡的测试。[打包脚本](../ci/package.py) 检查 Windows 可执行文件架构和 ZIP 完整性，或检查 macOS 架构、本地签名和 DMG 完整性。构建摘要列出 SHA-256，产物保留 30 天。

## Windows 测试

```powershell
.\test.ps1
.\test.ps1 -Nvenc -OpticalFlow
```

- 默认测试会构建一个独立的辅助进程，验证参数传递、进度、排队、取消、任务恢复和回退，无需 H3 权重。
- 提供 `tools/media/ffmpeg.exe` 后，会自动加入真实转码与重新导出测试。未提供时，脚本会明确跳过这两项。
- `-Nvenc` 启用 NVIDIA 编码测试，包括 H.264 10 bit，部分显卡不支持此模式。`-OpticalFlow` 需要带 [fruc_vulkan](https://ffmpeg.org/ffmpeg-filters.html#fruc_005fvulkan) 的 FFmpeg，以及支持该扩展、NVENC 和 NVDEC 的驱动与显卡。
- `desktop-test` 是内部 Windows 界面测试功能，依赖指定的虚拟桌面和独立测试目录。它会阻止真实 H3 生成任务执行。正式构建使用默认功能集。

## 数据与任务

默认使用可执行文件旁的工作目录。macOS 应用包使用 `~/Library/Application Support/H3 Studio/`。应用首次运行会查找 `models/h3/`，该目录不存在时也可通过环境变量 `H3_MODEL_DIR` 指定绝对路径。界面中已保存的路径优先。

| 位置 | 内容 |
| --- | --- |
| `data/studio.json` | 设置、队列、任务参数和原始素材路径 |
| `data/logs/` | 每个任务的引擎和转码日志 |
| `data/cache/` | 任务临时目录，结束后清理 |
| `data/output/` | 默认输出目录 |
| `data/webview/` | WebView 本地数据 |

除原生输出外，新任务先由 H3 写出无损 MKV，再由 FFmpeg 转为目标格式。编码失败时保留已生成的母片，重试导出无需重跑模型。重新导出优先使用保留的母片，否则读已有成片。临时输出完成后才会改名为最终文件。程序重启后，等待中的任务需手动继续。

## 已验证范围

Windows x64 上已用 FFmpeg 9.1 Full 和 RTX 5080 验证 17 项测试，包括 10 组软件导出组合、硬件编解码、光流插帧和回退。短片检查覆盖 59.94、60 和 120 FPS。界面测试覆盖两种窗口尺寸、三种创作模式、设置弹窗、取消、重新导出和成片播放。

真实 H3 引擎已验证内存估算并运行到 DiT 阶段。尚未完成整段模型推理到成片的端到端验证。AMD AMF 的不可用回退路径经过验证，成功插帧仍需 AMD 实机测试。
