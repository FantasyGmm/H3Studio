# 视频增强与硬件配置

「导出设置」把「编码与封装」和「视频增强」并排显示。左侧选择编码器、文件格式和位深。源片支持硬解时会显示解码器。右侧设置目标帧率、放大、画质及色彩处理。目标帧率高于原片时可以选择插帧方式。默认关闭所有新增增强效果，默认开启硬件失败时回退 CPU。作品库中可以对已有成片或 H3 无损母片重新导出。

![视频增强设置](images/enhancement.png)

## 快速试用

1. 从短片开始。若要反复比较增强方法，先勾选「保留 H3 无损母片」。原生 VP9 直出会跳过导出处理。
2. RTX 设备可试 MP4、NVENC、H.265 或 AV1，输出设为 60 FPS，选择 RTX VFG 插帧、RTX VSR 2×。832 × 480 的母片得到 1664 × 960 的成片。仅在需要 HDR 时打开 RTX TrueHDR，确认输出为 10 位。HDR 成片需用支持 HDR 的播放器和显示器观看。
3. 启动后，Studio 会在生成队列空闲时自动在后台检测硬件。已有有效缓存时可直接使用。首次检测会先开放通过短帧测试的编解码器，再逐项检测滤镜和 AI 增强。反复打开导出设置不会重复启动检测。编解码测试完成后，即使退出程序，下次启动也会沿用这部分结果。多设备环境可选显卡。更新驱动、FFmpeg 或运行库后，可以用导出窗口右上角的刷新按钮重测。选项随设备、源片、目标帧率、位深和封装变化。
4. 选择「纯 CPU」可统一切换软件解码、运动补偿、Lanczos、CPU 色彩转换和软件编码。已关闭的效果保持关闭。这个按钮只影响导出，H3 模型推理仍由原引擎负责。

## 可用路径

| 环节 | NVIDIA | AMD | Intel | 通用方案 |
| --- | --- | --- | --- | --- |
| 编解码 | NVDEC / NVENC | AMF | Quick Sync / QSV | FFmpeg 软件编解码 |
| 视频放大 | RTX VSR、CUDA Lanczos、旧版 FFmpeg RTX 滤镜 | AMF SR | VPL AI 超分、QSV 缩放 | Vulkan EWA Lanczos、CPU Lanczos |
| 插帧 | RTX VFG、NVIDIA 光流 | AMF FRC 仅两倍 | VPL AI 插帧，QSV 另列常规帧率转换 | CPU 运动补偿 |
| 其他增强 | RTX TrueHDR | AMF VQE | 按平台能力 | Vulkan 逆色调映射、CPU BT.2446 A |

自动模式优先在同一设备上完成选中的环节。硬件编码按设备试验 H.264、H.265、AV1。压缩成片还可按源格式选择硬件解码。H3 的 RGB 无损母片使用软件解码，可继续使用硬件增强、硬件编码。设备探测采用小帧试验，真实任务受分辨率、显存、驱动和具体参数影响。多卡机器上 FFmpeg 的 AMF 路径仅开放首张 AMD 设备，通用 Vulkan 由运行时选择设备。

- [RTX VSR](https://docs.nvidia.com/maxine/vfx/latest/Filters/VideoSuperResolution.html) 的 AI 质量由快速到超高质量分四档。导出放大可叠加在 H3 潜空间超分之后。倍率按实际母片尺寸计算。
- [RTX VFG](https://docs.nvidia.com/maxine/vfx/latest/Filters/VideoFrameGeneration.html) 按目标时间戳插入中间帧，支持 24 → 48、24 → 60 和 59.94 FPS。切镜时保留相邻镜头的原帧。两个原帧之间的遮挡和快速运动可能造成伪影。
- [AMF](https://github.com/GPUOpen-LibrariesAndSDKs/AMF/wiki/FFmpeg-and-AMF-HW-Acceleration) FRC 可用于 24 → 48、30 → 60，24 → 60 时隐藏。VQE 可独立启用，强度 2% 至 40%。[Intel VPL](https://intel.github.io/libvpl/latest/API_ref/VPL_structs_vpp.html) 需匹配 D3D11 硬件实现，通过驱动查询、初始化和实际处理后才开放 AI 路径。QSV 常规帧率转换可能复制帧。

## 色彩与失败处理

已有 PQ 或 HLG 的源片可保留 HDR，或显式选择「HDR → SDR」。保留时请使用兼容的 10 位编码。SDR 扩展到 HDR 需要 HEVC 或 AV1 10 位，结果采用 BT.2020、PQ、非恒定亮度矩阵和视频范围。仅选 10 位不会开启 HDR。

[RTX TrueHDR](https://docs.nvidia.com/maxine/vfx/latest/Filters/TrueHDR.html) 可设峰值 400 至 2000 nit。[Vulkan 逆色调映射](https://ffmpeg.org/ffmpeg-filters.html#libplacebo) 和 [CPU BT.2446 A](https://www.itu.int/dms_pub/itu-r/opb/rep/R-REP-BT.2446-1-2021-PDF-E.pdf) 是非 AI 路径，目标峰值为 1000 nit。输出不添加推测的母版显示器数据。

硬件失败时先替换出错的环节，从同一份源视频重试。放大改用 CPU Lanczos，插帧改用运动补偿，VQE 失败会跳过并记录，硬件编码转为兼容的软件编码。HDR 增强失败会尝试 CPU，若 CPU 色彩滤镜不可用，允许回退时会明确标记改为 SDR。勾选「必须输出 HDR」可阻止降为 SDR。关掉硬件回退可严格使用所选路径。用户取消、磁盘空间不足和损坏的输入不会触发硬件重试。任务详情显示实际配置和回退原因。

## Windows 安装

- 在应用目录下放置 `tools/media/ffmpeg.exe`，推荐包含软件编码器、minterpolate、zscale、lut3d 和 tonemap 的完整构建。CPU 路径不需要 NVIDIA、AMD、Intel 运行库。可选组件缺失时仍可打开程序。
- Windows 引擎包中的 `tools/media/h3-vfx.exe` 与 `h3-vpl.exe` 是 64 位辅助程序。AMF、QSV 和 NVENC 需要对应的显卡驱动和 FFmpeg 支持。Windows 包同时提供从 [Intel libvpl 2.17.0 源码](https://github.com/intel/libvpl/tree/v2.17.0) 构建的开源调度库 `tools/media/libvpl.dll` 和 [MIT 许可](https://github.com/intel/libvpl/blob/v2.17.0/LICENSE)。VPL AI 还需支持相关扩展的 Intel 驱动。
- NVIDIA VFX 运行库单独准备。请先查阅 [NVIDIA 发布页](https://pypi.org/project/nvidia-vfx/) 和[许可条款](https://www.nvidia.com/en-us/agreements/enterprise-software/nvidia-software-license-agreement/)。在应用根目录运行以下命令，脚本会下载固定版本的 Windows x64 包，校验 SHA-256，只提取本地运行库、元数据及许可到 `tools/vfx`，遇到已有目录会停止。程序运行时无需 Python、PyTorch 或 ComfyUI。

```powershell
python ci/setup_vfx.py --download
```

离线安装时，可先从 [NVIDIA 官网下载指定版本的 Windows x64 包](https://pypi.nvidia.com/nvidia-vfx/nvidia_vfx-0.2.1.0-cp312-abi3-win_amd64.whl)，把文件放在应用目录，执行下列命令。也可传入文件的绝对路径。

```powershell
python ci/setup_vfx.py --archive "nvidia_vfx-0.2.1.0-cp312-abi3-win_amd64.whl"
```

安装脚本仅在显式传入 `--download` 时联网。下载包的 SHA-256 为 `2170cb0ae71e6bfe8524b7945dd21c6a81dbb3cb9292daa803cda2cb38b2f69d`。没有 Python 时可用 PowerShell 的 `Get-FileHash` 核对文件，再把 .whl 作为 ZIP 解压，保留 `nvvfx/libs` 与 `nvidia_vfx-0.2.1.0.dist-info` 及其中的许可，复制到应用的 `tools/vfx/` 下，确认存在 `tools/vfx/nvvfx/libs/NVVideoEffects.dll`。随后在导出设置中重新检测。

非 Windows 平台按本机 FFmpeg 和驱动提供可用功能。当前原生 VFX 和 VPL 辅助程序仅面向 Windows x64。
