# H3 Studio

基于 **Tauri 2 + Rust** 的本地视频生成桌面应用，为 [nihui/h3-ncnn-vulkan](https://github.com/nihui/h3-ncnn-vulkan) 提供中文图形界面。支持文生视频、关键帧和多模态参考素材，可以在同一个窗口管理队列、预览成片和重新导出。

[创作与导出](docs/USAGE.md) · [视频增强与硬件配置](docs/VIDEO.md) · [MCP 接入](docs/MCP.md) · [构建与测试](docs/DEVELOPMENT.md) · [上游引擎](https://github.com/nihui/h3-ncnn-vulkan/releases)

![H3 Studio 创作界面，左侧是生成参数，右侧是预览区与任务队列](docs/images/home.png)

首次启动时主题跟随系统。点击右上角设置旁的太阳或月亮切换亮色与暗色，应用会记住选择。

<details>
<summary>查看暗色主题</summary>

![H3 Studio 暗色主题](docs/images/dark.png)

</details>

## 功能

- **创作**　指定首尾帧和中间帧，组合图片、参考视频、音频与 LoRA。支持从已有任务复用参数。
- **队列**　串行生成，支持暂停队列、取消任务、查看日志及恢复等待中的任务。引擎支持时可显示逐步预览。
- **导出放大**　在导出或重新导出时选择 1.5× 至 4× 放大，菜单只显示当前环境可用的放大方式。
- **Agent 控制**　设置里可开启本机 MCP，配置复制到客户端后可从 Agent 加任务、查进度、取消、重试或重新导出。
- **内置引擎**　从 [BF16 优化与扩展分支](https://github.com/FantasyGmm/h3-ncnn-vulkan/tree/codex/studio-bf16-extensions) 的[锁定提交](ci/engine.lock)应用 [原生帧数补丁](ci/engine-native.patch)后构建。支持草稿与细化、稀疏注意力、滑窗、严格显存、常驻进程和 3D 潜空间超分。切换到其他 H3 引擎后，不支持的项目会变灰。
- **硬件监控**　标题栏显示负载环和趋势线，点击查看显存、温度、功耗、频率、磁盘、网络与编解码数据。可选择显示项目、设置固定刷新间隔或关闭采集。
- **导出**　支持 MP4、MOV、MKV、WebM、AVI、MPEG-TS，输出帧率可设为 1 至 120 FPS。可保留无损母片，方便多次导出。
- **硬件加速**　独立选择解码、插帧、超分、HDR 和编码。支持 NVIDIA VFX、NVDEC / NVENC、AMD AMF、Intel VPL / QSV 和通用 Vulkan 路径。界面只显示当前环境可用的选项，可一键切换纯 CPU 或按环节自动回退。详见[视频增强](docs/VIDEO.md)。

## 下载桌面应用

在 [最新正式版](https://github.com/FantasyGmm/H3Studio/releases/latest) 的 Assets 中下载对应平台的文件。发布页提供 SHA-256 校验值。1.6.0 起的 CI 安装包包含引擎。模型和 FFmpeg 需单独准备。1.7.0 起 Windows 包同时提供处理程序和 Intel VPL 开源调度库。RTX AI 增强需另装 [NVIDIA VFX 运行库](docs/VIDEO.md#windows-安装)。旧版用户可保留原来的模型、引擎和数据。

| 平台 | 使用方式 |
| --- | --- |
| Windows x64 | 推荐使用。解压到可写目录，按下方第 2 步准备运行文件 |
| Windows x86 | 32 位 GUI 配 64 位引擎。使用内置引擎仍需 64 位 Windows |
| macOS arm64 | Apple Silicon，macOS 13 起。打开 DMG，将应用拖入「应用程序」。仅做了本地签名，未经 Apple 公证。工作目录为 `~/Library/Application Support/H3 Studio/` |

## Windows 快速开始

使用安装包时直接跳到第 2 步。源码构建可选用现有 H3 可执行文件，或按[构建文档](docs/DEVELOPMENT.md)编译锁定版本。

### 1. 构建应用

按 [Tauri Windows 环境说明](https://v2.tauri.app/start/prerequisites/) 准备 Rust stable MSVC、Microsoft C++ Build Tools、Windows SDK 与 WebView2。在 PowerShell 中运行以下命令。前端使用原生 HTML、CSS 和 JavaScript，无需安装 Node.js。

```powershell
git clone https://github.com/FantasyGmm/H3Studio.git
cd H3Studio
.\build.ps1
```

首次构建需要联网获取 Cargo 依赖。完成后，项目根目录会生成 `H3 Studio.exe`。

### 2. 准备运行文件

| 组件 | 默认位置 | 获取与配置 |
| --- | --- | --- |
| H3 引擎 | `runtime/h3/h3-ncnn-vulkan.exe` | CI 包自带。纯 GUI 构建也可读 `engine/h3-ncnn-vulkan.exe`。在设置中选择[其他 H3 引擎](https://github.com/nihui/h3-ncnn-vulkan/releases)，或点击「使用内置」恢复 |
| H3 模型 | `models/h3/` | 按 [上游模型清单](https://github.com/nihui/h3-ncnn-vulkan#prepare-model-files) 准备对应模式的文件。已有模型可选择包含 `text_encoder/` 的目录 |
| FFmpeg | `tools/media/ffmpeg.exe` | 默认 MP4 导出需要。可用 [Gyan FFmpeg 9.1 Full](https://github.com/GyanD/codexffmpeg/releases/tag/9.1)。原生 VP9 的 WebM 和 MKV 可直接由 H3 输出 |

### 3. 生成第一段视频

启动 `H3 Studio.exe`，在右上角设置中检查引擎、模型和输出目录。选择「文生视频」，输入提示词，设置分辨率和时长，按 **Ctrl + Enter** 加入队列。

「高级设置」和「导出设置」位于生成按钮上方。两个窗口都在点击「应用」后保存本次参数，取消、关闭或按 Esc 会放弃未应用的修改。想要插帧时，先把输出帧率调高到源片帧率以上。

## 运行范围

Windows x64 已验证真实 H3 生成、逐步预览、队列、常驻进程与 FFmpeg 导出。Windows x86 和 macOS arm64 由 CI 单独构建，尚未在这些平台验证模型推理。Linux 尚未验证。完整范围见 [开发文档](docs/DEVELOPMENT.md)。

模型文件很大，首次使用前请检查上游的内存与磁盘要求。应用将提示词、任务记录、素材路径和日志保存在本机 `data/`，分享项目或报告问题前请检查其中的个人信息。H3 可能在模型目录中生成采样缓存。

## 相关项目

H3 Studio 是独立的图形前端。推理由 [h3-ncnn-vulkan](https://github.com/nihui/h3-ncnn-vulkan) 完成，转码调用 [FFmpeg](https://ffmpeg.org/)。仓库中的 [embed-resource](studio/vendor/embed-resource/) 保留了[原 MIT 许可](studio/vendor/embed-resource/LICENSE)。引擎、模型和外部工具各自的许可见对应上游项目。
