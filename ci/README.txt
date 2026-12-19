H3 Studio
https://github.com/FantasyGmm/H3Studio

CI 安装包附带固定版本的 H3 引擎。请在右上角设置中选择已有 h3 模型目录。
如需使用其他版本，可选择外部引擎。不支持的选项会变灰。模型和 FFmpeg 需单独准备。
自行编译的纯界面版本可在设置里选择已有引擎。

Windows
将 ZIP 完整解压至可写目录，运行 H3 Studio.exe。需要 WebView2。
x86 表示 32 位界面，x64 表示 64 位界面。两个包中的 runtime/h3 引擎均需 64 位 Windows。
默认 MP4 导出需在程序旁放置 tools/media/ffmpeg.exe。

macOS
适用于 macOS 13 或更高版本的 Apple Silicon。将 H3 Studio.app 拖到 Applications 后启动。
此测试构建采用临时签名，未经 Apple 公证。
数据目录为 ~/Library/Application Support/H3 Studio/。
可在该目录的 tools/media/ffmpeg 放置可执行的 FFmpeg，也可使用 /opt/homebrew/bin/ffmpeg。

如只使用上游引擎，可选择原生 VP9 的 WebM 或 MKV 输出。
使用说明见 https://github.com/FantasyGmm/H3Studio/blob/main/docs/USAGE.md
