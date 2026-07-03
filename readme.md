# ffmpeg-demo

跨平台桌面采集、流媒体网关与远程反控 — **Cargo Workspace**，三个独立 crate + 统一入口。

| Crate | 职责 | 文档 |
|-------|------|------|
| [`capture-encode`](crates/capture-encode/) | 屏幕/窗口采集、H.264/AAC 编码 | [docs/capture-encode/](docs/capture-encode/) |
| [`mediamtx-service`](crates/mediamtx-service/) | MediaMTX 流媒体网关管理 | [docs/mediamtx/](docs/mediamtx/) |
| [`remote-control-server`](crates/remote-control-server/) | WebSocket 鼠标/键盘反控 | [docs/remote-control/](docs/remote-control/) |

统一入口：`crates/app` → 二进制 **`ffmpeg-demo`**

```bash
cargo run -p ffmpeg-demo -- --help
```

## 子命令

```bash
# 联调（推荐）：MediaMTX + 远程反控，无参数时默认
cargo run -p ffmpeg-demo
cargo run -p ffmpeg-demo -- --with-stream           # 含推流（cargo 参数后须加 --）
cargo run -p ffmpeg-demo -- run --with-stream       # 同上

# 采集 / 编码（可省略 capture）
cargo run -p ffmpeg-demo -- --list-sources
cargo run -p ffmpeg-demo -- capture -m 0 -o out.h264

# 单独启动
cargo run -p ffmpeg-demo -- mediamtx setup    # Windows 首次
cargo run -p ffmpeg-demo -- mediamtx start
cargo run -p ffmpeg-demo -- remote-control
```

脚本：`scripts/start-stack.*`（一键联调）、`scripts/start-mediamtx.*`、`scripts/start-remote-control.*`

## 环境变量（Windows）

```powershell
$env:PKG_CONFIG_PATH="local_deps/ffmpeg-n8.1.2-win64-gpl-shared-8.1/lib/pkgconfig"
$env:PATH="local_deps/ffmpeg-n8.1.2-win64-gpl-shared-8.1/bin;$env:PATH"
```

## Examples（capture-encode crate）

```bash
cargo run -p capture-encode --example 01_list_sources
cargo run -p capture-encode --example 03_encode -- -n 60 -o demo.h264
```

## 公共 API

```rust
use capture_encode::api::*;

init()?;
let sources = list_all(&ListSourcesOptions::new())?;
let mut cap = Capturer::open(SourceRef::monitor(0), CaptureOptions::new())?;
let mut enc = H264Encoder::open(EncodeOptions::from_frame("out.h264", &frame, 30))?;
```

## 联调

```cmd
REM 一键（MediaMTX + 反控）
scripts\start-stack.cmd

REM 含桌面推流
set WITH_STREAM=1
scripts\start-stack.cmd
```

也可分终端单独启动 `scripts\start-mediamtx.cmd` 与 `scripts\start-remote-control.cmd`。推流与浏览器访问见 [docs/remote-control/phase1.md](docs/remote-control/phase1.md)。

完整文档索引：[docs/README.md](docs/README.md)
