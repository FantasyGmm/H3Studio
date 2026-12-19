# 让 Agent 操作 H3 Studio

启动 Studio，在「设置 → 引擎与路径」勾选「允许 MCP 控制」，点击「保存」。同一页的「复制配置」会生成使用当前程序绝对路径的 JSON。把配置加入受信任的本地 MCP 客户端，保持 Studio 窗口运行。

```json
{
  "mcpServers": {
    "h3-studio": {
      "command": "G:\\H3Studio\\H3 Studio.exe",
      "args": ["--mcp"]
    }
  }
}
```

使用 TOML 配置的客户端可以采用以下写法。

```toml
[mcp_servers.h3-studio]
command = 'G:\H3Studio\H3 Studio.exe'
args = ["--mcp"]
```

macOS 安装到「应用程序」后，命令为 `/Applications/H3 Studio.app/Contents/MacOS/h3-studio`。路径含空格时，仍将整个可执行文件路径放入一个字段。

## 操作范围

| 工具 | 用途 |
| --- | --- |
| `h3_status` | 查看引擎能力、队列、驱动与 FFmpeg 滤镜。滤镜存在时仍需设备支持 |
| `h3_jobs` | 按 `id` 查询单个任务，或以 `limit` 读取最近 1–50 条任务，默认 10 条。包含阶段、窗口、编码百分比、输出路径或错误 |
| `h3_generate` | 将文生视频、关键帧或参考素材任务加入当前队列，返回任务 ID |
| `h3_reexport` | 以 `id` 指定原任务，使用可用母片或成片创建新导出 |
| `h3_cancel` | 停止指定 `id` 的生成或取消等待 |
| `h3_retry` | 按原参数重新排队 |
| `h3_pause` / `h3_resume` | 暂停后续任务或继续调度，暂停时当前任务会继续执行 |

## 生成示例

先调用 `h3_status`，确认 `ready` 为真，并在 `ffmpeg_scalers` 中查看可用的放大方式。下面是 `h3_generate` 的一组测试参数，显存和内存预算以 MiB 计。低采样点主要用于功能验证。实际所需资源与模型、驱动及画布相关。

```json
{
  "prompt": "雪山上的滑雪运动员快速下坡，远景跟拍",
  "width": 384, "height": 224, "frames": 124,
  "steps": 8, "seed": 42, "ram": 32768, "vram": 13000,
  "encoder": "nvenc", "codec": "h264", "scaler": "cuda",
  "percent": 200, "fallback": true, "keep": true
}
```

`frames` 是 24 FPS 原始帧数，`fps` 是导出帧率。单段可用 22 至 345 帧，每档增加 17 帧。单张首帧使用 `mode=fl2va` 和一个 `kind=image` 的 `assets` 条目，素材路径需为本机绝对路径。工具的完整参数见 `tools/list`。生成与导出需要 FFmpeg。请求返回后，以 `h3_jobs` 查询 ID，避免重复提交。通信超时后也请先检查队列。

## 本地连接

客户端以 [MCP stdio](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports) 启动同一份程序。Windows 通过拒绝远程连接的命名管道与界面通信，macOS 和 Linux 使用权限为 0600 的 Unix 域套接字。Studio 不监听 TCP 端口。设置默认关闭。开启后，有权访问本机会话的程序可以提交任务、访问队列中的路径并取消任务，请仅向受信任的客户端开放，妥善保护数据目录。工具不提供执行任意命令、修改引擎路径或删除文件的接口。取消勾选并保存可停止接收新请求。

## 视频增强与硬件选择

先调用 `h3_status` 查看 `media.devices`。设备 ID、编解码列表、可用缩放和插帧方式、HDR、VQE 及短帧测试结果都在这里。硬件检测首次可能耗时较长。传 `device` 可指定设备，H3 推理用的 `gpu` 与它分开。

`h3_generate` 和 `h3_reexport` 共用以下选项。省略放大、插帧及 HDR 增强参数时默认关闭。

| 参数 | 取值 |
| --- | --- |
| `encoder` / `decoder` | `cpu`、`auto`、`amf`、`qsv`，NVIDIA 分别用 `nvenc` 和 `nvdec` |
| `motion` | `off`、`auto`、`cpu`、`nvidia`、`amd`、`qsv`、`vpl`、`vfx` |
| `fps_milli` | 覆盖 `fps`，如 59940 对应 60000/1001 |
| `scaler` | `auto`、`cpu`、`cuda`、`vulkan`、`amd`、`qsv`、`vpl`、`vfx`、`rtx`、`rtxdriver` |
| `percent` | 150、200、300、400 |
| `hdr` | `off` 保留源色彩，`sdr` 将 HDR 转成 SDR，`auto`、`vfx`、`vulkan`、`cpu` 将 SDR 扩展到 HDR |
| `strict_hdr` / `fallback` | 是否必须输出 HDR，是否允许硬件失败时回退 CPU |
| `vsr_quality` / `strength` | VSR 质量 16–19，强度 0–100 |
| `peak` / `vqe` | TrueHDR 峰值 400–2000 nit，AMF VQE 强度 2–40，省略 VQE 即关闭 |

在 `h3_reexport` 中使用现有任务 ID 替换示例 ID。HDR 增强需显式指定兼容的编码和 10 位深度。

```json
{
  "id": 123, "format": "mp4", "codec": "hevc", "depth": 10,
  "encoder": "auto", "fps": 60, "motion": "auto",
  "scaler": "auto", "percent": 200, "hdr": "auto",
  "strict_hdr": true, "fallback": true
}
```

用 `h3_jobs` 查询 `actual_export`、`fallback_reasons` 和输出路径。普通 QSV 帧率转换与 VPL AI 插帧使用不同的选项。更多限制见[视频增强](VIDEO.md)。
