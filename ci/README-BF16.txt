H3 Studio · Windows x64 · BF16

请将完整 ZIP 解压至新的可写目录并启动 H3 Studio.exe。更新已有工作区时，只需替换 H3 Studio.exe，保留原来的 engine、data 和 tools 目录。

本包附带 Windows x64 优化引擎，保留 BF16 权重加载、中文路径、采样增强和常驻协议。右上角设置中选择已有 h3 模型目录。默认 MP4 导出还需要 tools/media/ffmpeg.exe。也可以在导出设置选择原生 WebM 或 MKV。

选择「高级设置」查看支持的功能。连续任务可启用常驻引擎，结束后自动释放。严格显存会拒绝需要分页的任务。3D 潜空间超分需要另行准备 upscaler_in 和 upscaler_out 模型。

引擎的补丁、构建说明、校验值与许可证在 engine 目录中。模型、FFmpeg、超分权重和个人设置均未打包。
