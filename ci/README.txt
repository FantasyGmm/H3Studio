H3 Studio
https://github.com/FantasyGmm/H3Studio

这些安装包只包含桌面界面和说明。引擎、模型和 FFmpeg 需单独准备。
从 https://github.com/nihui/h3-ncnn-vulkan/releases 取得相应平台的引擎。
在右上角设置中选择引擎和模型目录。已有模型可直接使用。

Windows
将 ZIP 完整解压至可写目录，运行 H3 Studio.exe。需要 WebView2。
x86 表示 32 位界面，x64 表示 64 位界面。官方 Windows 推理引擎需要 64 位系统。
默认 MP4 导出需在程序旁放置 tools/media/ffmpeg.exe。

macOS
将 H3 Studio.app 拖到 Applications 后启动。此测试构建采用临时签名，未经 Apple 公证。
数据目录为 ~/Library/Application Support/H3 Studio/。
可在该目录的 tools/media/ffmpeg 放置可执行的 FFmpeg，也可使用 /opt/homebrew/bin/ffmpeg。

如只使用上游引擎，可选择原生 VP9 的 WebM 或 MKV 输出。
使用说明见 https://github.com/FantasyGmm/H3Studio/blob/main/docs/USAGE.md
