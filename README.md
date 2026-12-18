# H3 Studio

基于 **Tauri 2 + Rust** 的本地视频生成桌面应用，为 [nihui/h3-ncnn-vulkan](https://github.com/nihui/h3-ncnn-vulkan) 提供中文图形界面。支持文生视频、关键帧和多模态参考素材，可以在同一个窗口管理队列、预览成片和重新导出。

[创作与导出](docs/USAGE.md) · [构建与测试](docs/DEVELOPMENT.md) · [上游引擎](https://github.com/nihui/h3-ncnn-vulkan/releases)

![H3 Studio 创作界面，左侧是生成参数，右侧是预览区与任务队列](docs/images/home.png)

首次启动时主题跟随系统。点击右上角设置旁的太阳或月亮切换亮色与暗色，应用会记住选择。

<details>
<summary>查看暗色主题</summary>

![H3 Studio 暗色主题](docs/images/dark.png)

</details>

## 功能

- **创作**　指定首尾帧和中间帧，组合图片、参考视频、音频与 LoRA。支持从已有任务复用参数。
- **队列**　串行生成，支持暂停队列、取消任务、查看日志及恢复等待中的任务。引擎支持时可显示逐步预览。
- **硬件监控**　标题栏显示负载环和趋势线，点击查看显存、温度、功耗、频率、磁盘、网络与编解码数据。可选择显示项目或关闭采集，生成和导出时自动降低刷新频率。
- **导出**　支持 MP4、MOV、MKV、WebM、AVI、MPEG-TS，输出帧率可设为 1 至 120 FPS。可保留无损母片，方便多次导出。
- **硬件加速**　可独立选择 CPU 或 NVIDIA 光流插帧、CPU 或 NVENC 编码。支持部分成片的 NVDEC 解码、AMD AMF 双倍插帧和可关闭的 CPU 回退。可用功能取决于 FFmpeg 构建、驱动及显卡。

## 下载桌面应用

登录 GitHub，进入 [自动构建记录](https://github.com/FantasyGmm/H3Studio/actions?query=workflow%3A%22Desktop+packages%22)，打开一次成功的构建，从页面下方的 Artifacts 下载对应文件。构建包只包含桌面应用，需自备引擎、模型和 FFmpeg。

| 平台 | 使用方式 |
| --- | --- |
| Windows x64 | 推荐使用。解压到可写目录，按下方第 2 步准备运行文件 |
| Windows x86 | 提供 32 位 GUI。当前[上游 Windows 引擎](https://github.com/nihui/h3-ncnn-vulkan#download)为 64 位，仍需 64 位系统 |
| macOS arm64 | 打开 DMG，将应用拖入「应用程序」。仅做了本地签名，未经 Apple 公证。工作目录为 `~/Library/Application Support/H3 Studio/` |

## Windows 快速开始

本仓库提供 GUI 源码、构建脚本和测试。引擎、模型、FFmpeg 和编译工具需另行准备。已有模型可直接复用。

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
| H3 引擎 | `engine/h3-ncnn-vulkan.exe` | 下载 [上游发行包](https://github.com/nihui/h3-ncnn-vulkan/releases)，保留其运行依赖。也可在应用设置中选择已有引擎 |
| H3 模型 | `models/h3/` | 按 [上游模型清单](https://github.com/nihui/h3-ncnn-vulkan#prepare-model-files) 准备对应模式的文件。已有模型可选择包含 `text_encoder/` 的目录 |
| FFmpeg | `tools/media/ffmpeg.exe` | 默认 MP4 导出需要。可用 [Gyan FFmpeg 9.1 Full](https://github.com/GyanD/codexffmpeg/releases/tag/9.1)。原生 VP9 的 WebM 和 MKV 可直接由 H3 输出 |

### 3. 生成第一段视频

启动 `H3 Studio.exe`，在右上角设置中检查引擎、模型和输出目录。选择「文生视频」，输入提示词，设置分辨率和时长，按 **Ctrl + Enter** 加入队列。

「高级设置」和「导出设置」位于生成按钮上方。两个窗口都在点击「应用」后保存本次参数，取消、关闭或按 Esc 会放弃未应用的修改。想要插帧时，先把输出帧率调高到源片帧率以上。

## 运行范围

已在 Windows x64 验证队列、界面与 FFmpeg 导出。Windows x86 和 macOS arm64 通过了自动构建、后端测试和打包检查，尚未实测这两个版本的界面和模型推理。Linux 尚未验证。完整范围见 [开发文档](docs/DEVELOPMENT.md)。

模型文件很大，首次使用前请检查上游的内存与磁盘要求。应用将提示词、任务记录、素材路径和日志保存在本机 `data/`，分享项目或报告问题前请检查其中的个人信息。H3 可能在模型目录中生成采样缓存。

## 相关项目

H3 Studio 是独立的图形前端。推理由 [h3-ncnn-vulkan](https://github.com/nihui/h3-ncnn-vulkan) 完成，转码调用 [FFmpeg](https://ffmpeg.org/)。仓库中的 [embed-resource](studio/vendor/embed-resource/) 保留了[原 MIT 许可](studio/vendor/embed-resource/LICENSE)。引擎、模型和外部工具各自的许可见对应上游项目。
