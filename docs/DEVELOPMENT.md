# 开发与测试

[返回首页](../README.md) · [创作与导出](USAGE.md)

## 工程结构

| 位置 | 用途 |
| --- | --- |
| `ui/` | 原生前端，包含创作页、设置弹窗、作品库和预览区。Tauri 在编译时嵌入静态文件 |
| `studio/src/main.rs` | 应用生命周期、文件选择、前端命令及媒体文件访问授权 |
| `studio/src/engine.rs` | 模型与素材检查、H3 命令生成、引擎日志解析 |
| `studio/src/extensions.rs`、`ui/extensions.js` | 引擎能力检测、采样增强、超分模型检查及输出尺寸 |
| `studio/src/worker.rs` | 通过标准输入输出使用可选的常驻协议，隔离进程缓存 |
| [`ci/engine.lock`](../ci/engine.lock)、[`ci/engine.sh`](../ci/engine.sh) | 引擎提交锁定与 Windows、macOS 构建步骤 |
| `studio/src/queue.rs` | 队列持久化、进程管理、取消及失败重试 |
| `studio/src/export.rs` | FFmpeg 参数、编解码、帧率转换和回退策略 |
| `studio/src/monitor/`、`ui/monitor.js` | 后台采样线程、可选显卡驱动接口、标题栏和历史曲线 |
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

## 内置引擎与外部引擎

引擎代码保存在 [codex/studio-bf16-extensions](https://github.com/FantasyGmm/h3-ncnn-vulkan/tree/codex/studio-bf16-extensions)。分支从 [BF16 加载与内存规划](https://github.com/FantasyGmm/h3-ncnn-vulkan/commit/152e5f6cf7931c708a6b82be16b7e2a1db01219b) 延伸，包含 [采样扩展和 Windows 中文路径修复](https://github.com/FantasyGmm/h3-ncnn-vulkan/commit/1080bff)。CI 检出 `ci/engine.lock` 指定的 40 位提交，由 `ci/engine.sh` 应用[原生帧数补丁](../ci/engine-native.patch)，保留原始时间频率并将单段帧数限制为 345 帧。缓存键包含补丁内容。打包前核对 REVISION 中的底版提交、补丁 Git blob ID、引擎帮助参数与常驻协议。更新引擎时先在引擎分支验证改动，再单独更新锁文件。如果上游更换了 ncnn，需同步检查工作流中的子模块版本。

CMake 将 `h3_core` 编为静态库。隔离的 C++ 进程通过函数 `h3::generate` 调用它。Rust 管理进程、队列和导出，单次任务可走 CLI，常驻任务通过标准输入输出的 `RUN` 协议传递参数。这样可以在取消时终止推理进程，避免驱动崩溃连带退出界面，也允许 x86 GUI 调用 x64 工作进程。Rust 进程不加载第三方引擎 DLL。

Windows 打包位置为 `runtime/h3/`，原有 `engine/` 目录保留。Mac 使用应用包内的 `Contents/Helpers/h3-ncnn-vulkan`，许可证和提交号位于 `Contents/Resources/h3/`。启动时优先保留已选择的路径。功能探测只读取帮助文本，实际模型、设备与显存限制仍由推理时的检查决定。

手动构建 Windows 引擎时，在安装了 GCC、静态 OpenMP 库（`mingw-w64-ucrt-x86_64-libgomp`）、CMake、Ninja、NASM、make、Perl 和 diffutils 的 MSYS2 UCRT64 终端从 Studio 根目录运行以下命令。输出位于 `engine-install`，不会替换工作区正在使用的引擎。

```bash
git -c core.autocrlf=false clone --no-checkout https://github.com/FantasyGmm/h3-ncnn-vulkan.git engine-checkout
git -C engine-checkout -c core.autocrlf=false checkout --detach "$(cat ci/engine.lock)"
git -C engine-checkout -c core.autocrlf=false submodule update --init --recursive
RUNNER_OS=Windows bash ci/engine.sh
cp -r /ucrt64/share/licenses/libgomp engine-install/share/licenses/
python ci/check_engine.py engine-install
python ci/media.py engine-install/media
python ci/check_media.py engine-install/media
python ci/package.py x86_64-pc-windows-msvc --bin-dir build/release --engine-install engine-install
```

## 自动构建

[Desktop packages](../.github/workflows/desktop.yml) 在推送到 `main` 或 `ci/**`、推送 `v*` 标签及提交到 `main` 的拉取请求时运行。工作流进入默认分支后也可从 Actions 页面手动运行。

CI 为 Windows x64 和 macOS arm64 分别构建工作进程，按平台、引擎提交及构建脚本内容缓存。Windows x86 与 x64 包共享同一个 x64 工作进程。每个平台检查前端脚本，编译发布版并用辅助进程运行后端测试。CI 不下载模型，也不运行依赖 FFmpeg 或显卡的测试。[打包脚本](../ci/package.py) 检查工作进程、许可证、可执行文件架构和归档完整性。构建摘要列出 SHA-256，桌面包保留 30 天。

为减少 Apple Silicon 运行器排队导致的构建取消，自动构建使用 Intel Mac 交叉编译 arm64 应用和测试程序，在 Intel Mac 上运行同一套后端测试。打包时用 `lipo` 核实应用架构。手动构建时可勾选 `Build and test on Apple Silicon` 直接在 Apple Silicon 上编译和运行测试。

## 发布正式版

同步更新 `studio/Cargo.toml`、`studio/Cargo.lock` 和 `studio/tauri.conf.json` 的版本，在 `docs/releases/v版本号.md` 编写发布说明。将改动合并进 main 后，给要发布的提交打上对应的 `v主版本.次版本.修订号` 标签并推送。

标签构建的三个任务全部成功后，发布任务会检查版本、文件和摘要，再一起将两个 ZIP 和一个 DMG 发布到 [GitHub Releases](https://github.com/FantasyGmm/H3Studio/releases)。发布页列出三个文件的 SHA-256。普通分支推送、拉取请求和手动构建只生成临时产物。

## Windows 测试

```powershell
.\test.ps1
.\test.ps1 -Monitor
.\test.ps1 -Nvenc -OpticalFlow
.\test.ps1 -EngineModel '模型目录的绝对路径'
```

- 默认测试会构建一个独立的辅助进程，验证参数传递、进度、排队、取消、任务恢复和回退，无需 H3 权重。
- `-Monitor` 增加只读硬件采样测试。单独查看读数可使用 `cargo test --release --locked --manifest-path studio/Cargo.toml -- hardware_monitor_live --ignored --nocapture`。
- 提供 `tools/media/ffmpeg.exe` 后，会自动加入真实转码与重新导出测试。未提供时，脚本会明确跳过这两项。
- `-Nvenc` 启用 NVIDIA 编码测试，包括 H.264 10 bit，部分显卡不支持此模式。`-OpticalFlow` 需要带 [fruc_vulkan](https://ffmpeg.org/ffmpeg-filters.html#fruc_005fvulkan) 的 FFmpeg，以及支持该扩展、NVENC 和 NVDEC 的驱动与显卡。
- `desktop-test` 是内部 Windows 界面测试功能，依赖指定的虚拟桌面和独立测试目录。默认阻止真实 H3 生成，只有显式设置 `H3_TEST_RENDER=1` 才允许在隔离队列中生成。正式构建使用默认功能集。

## 监控数据来源

独立的 Rust 线程用 sysinfo 获取系统信息，不枚举每个进程。采样结果由 Tauri 事件推送到窗口。切换刷新间隔会唤醒等待中的线程并重新计算下次采样时间。悬停、打开面板和调整窗口只读取现有样本。

| 平台 | 来源与限制 |
| --- | --- |
| Windows | 通过 GetSystemTimes 获取单处理器组 CPU 时间，PDH 获取磁盘吞吐。需要 GPU 回退时根据 DXGI 适配器标识匹配性能计数器，同一引擎按进程相加，再取繁忙程度最高的引擎 |
| Windows、Linux | 依次尝试 NVIDIA NVML、AMD 的 Windows ADLX 或 Linux AMD SMI、Intel Level Zero Sysman。读取首个可用接口的第一块设备。按需加载系统驱动库，缺失时仍可运行 |
| macOS | 使用 IOKit 读取驱动公开的 GPU 利用率，Apple Silicon 只显示统一内存。驱动未公开的传感器不会显示 |

网络数据汇总系统报告的非回环接口，使用 VPN 或虚拟网卡时可能包含同一流量的多次转发。CPU 频率取系统报告的各核心最高值。硬件编解码利用率为设备级数据，会包含其他应用的负载。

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

Windows x64 上已用 FFmpeg 9.1 Full 和 RTX 5080 验证队列、扩展参数、硬件编解码、监控、光流插帧和回退。使用替代引擎验证不同模型目录之间的进程切换、断线回退、显式拒绝与恢复。界面测试覆盖亮暗主题、两种窗口尺寸、取消、重新排队、重新导出和成片播放。

可选的 `-EngineModel` 测试需要扩展版引擎、FFmpeg 和足够的显存。它在临时目录中创建独立队列，生成两条短片，并取消第三个任务。Windows x64 已实测 BF16 加载、中文提示词与路径、草稿、稀疏注意力、滑窗融合、逐步预览、严格显存拒绝分页、常驻进程复用与显存释放。单独使用 WebM 视频和 WAV 音频作为同一任务的参考素材也已通过引擎生成和完整解码。3D 超分已验证参数和模型文件检查，仍需配套权重验证出片。AMD AMF 成功插帧仍需 AMD 实机测试。

## 可选的视频处理组件

Rust 队列读取原片的帧索引、时间基、像素格式和色彩，通过系统管道串接 FFmpeg 与原生辅助进程。每个任务使用独立缓存，音频从原片映射。编码完成后核对尺寸、帧数、时间轴、编码及 HDR 属性，成功后才将临时文件改名。每次回退仅重建导出流程。设备测试缓存位于 `data/cache/export-devices.json`，保存小帧试验、版本信息和失败原因，不代表所有分辨率的性能上限。

Windows x64 下使用 MinGW-w64 UCRT 的 g++、binutils、CMake、Ninja 和 Python 构建辅助程序。脚本校验 Intel VPL 源码的 SHA-256，编译开源调度库并附带 MIT 许可。可通过 `--vpl-archive` 传入本地的 libvpl 2.17.0 源码 ZIP。构建不要求安装显卡 SDK。两种 Windows 界面均调用 64 位辅助程序。macOS 继续使用独立的 FFmpeg 路径。

```powershell
python ci/media.py tools/media
python ci/check_media.py tools/media
```

运行库安装见[视频增强](VIDEO.md)。本地集成测试可设置 `H3_MEDIA_VERIFY` 指向独立测试目录，`H3_SOURCE` 指定其中的 24 FPS SDR 视频。使用含音频的 H.264 8 位短片，确保测试目录可写。用 `H3_CASES` 选择案例，`H3_REPROBE` 可强制重新探测。示例针对已安装 VFX 的 RTX 设备，缺少 Intel、AMD 运行库时还可运行 `single,preflight,hdrfail,failure,strict,cancel` 故障测试。

```powershell
. .\env.ps1
$env:H3_MEDIA_VERIFY = "$root\work\enhance"
$env:H3_SOURCE = "街区 短片.mp4"
$env:H3_CASES = "plain,cpu,vsr,vfg,fraction,truehdr,full,vulkan,lut,auto"
cargo test --locked --release --manifest-path studio/Cargo.toml real_enhancement -- --include-ignored --nocapture
```

Windows x64 已在 RTX 5080 上实测 VSR、VFG、TrueHDR、硬件编解码、通用 Vulkan 和 CPU 导出。AMD、Intel 的命令构造、模拟能力、界面过滤和硬件缺失时的回退均有测试，其原生硬件效果仍需相应显卡验证。
