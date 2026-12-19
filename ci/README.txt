H3 Studio
https://github.com/FantasyGmm/H3Studio

CI 安装包附带固定版本的 H3 引擎。请在右上角设置中选择已有 h3 模型目录。
如需使用其他版本，可选择外部引擎。不支持的选项会变灰。模型和 FFmpeg 需单独准备。
自行编译的纯界面版本可在设置里选择已有引擎。

单段最长 345 帧，原生帧率 24 FPS。导出设置只列出当前环境可用的视频放大方式。
如需本机 Agent 控制，可在设置中启用 MCP 并复制配置，保持界面运行。

Windows
将 ZIP 完整解压至可写目录，运行 H3 Studio.exe。需要 WebView2。
应用、推理引擎及视频处理程序均适用于 Windows x64。
默认 MP4 导出需在程序旁放置 tools/media/ffmpeg.exe。
视频增强支持可选的 NVIDIA VFX、AMD AMF 和 Intel VPL。附带开源 Intel VPL 调度库。驱动与 NVIDIA VFX 运行库需另行准备。
启动后，Studio 会在队列空闲时自动在后台检测导出硬件。打开导出设置可直接使用已检测的功能，也可选择纯 CPU。
更新驱动或视频组件后，可在导出设置中手动刷新。安装与使用说明见 docs/VIDEO.md。

macOS
适用于 macOS 13 或更高版本的 Apple Silicon。将 H3 Studio.app 拖到 Applications 后启动。
应用采用临时签名，未经 Apple 公证。
数据目录为 ~/Library/Application Support/H3 Studio/。
可在该目录的 tools/media/ffmpeg 放置可执行的 FFmpeg，也可使用 /opt/homebrew/bin/ffmpeg。

如只使用上游引擎，可选择原生 VP9 的 WebM 或 MKV 输出。
使用说明见 https://github.com/FantasyGmm/H3Studio/blob/main/docs/USAGE.md
