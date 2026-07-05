# capture-encode

跨平台屏幕/窗口采集与 H.264 / AAC 编码库。

| 平台 | 采集 | 编码 |
|------|------|------|
| Windows | gfxcapture (WGC, d3d11) | AMF / NVENC / MF 零拷贝硬编 → 文件或 RTMP |
| Linux X11 | x11grab | VAAPI → libx264 |

## 公共 API

```rust
use capture_encode::api::*;

init()?;
let sources = list_all(&ListSourcesOptions::new())?;
let mut cap = Capturer::open(SourceRef::monitor(0), CaptureOptions::new())?;
let mut enc = H264Encoder::open(EncodeOptions::from_frame("out.h264", &frame, 30))?;
```

### RTMP 低延迟推流（库 API，替代 ffmpeg CLI）

```rust
use capture_encode::api::{init, RtmpPublisher, RtmpStreamOptions};
use capture_encode::capture::{CaptureConfig, CaptureTarget};

init()?;
let mut pub_ = RtmpPublisher::open(RtmpStreamOptions::new(
    "rtmp://127.0.0.1:1935/desktop",
    CaptureConfig { target: CaptureTarget::Monitor(0), max_framerate: 30 },
))?;
// 阻塞推流；联调栈用 RtmpPublisher::spawn_thread + stop_publisher
```

## Examples

```bash
cargo run -p capture-encode --example 01_list_sources
cargo run -p capture-encode --example 03_encode -- -n 60 -o demo.h264
```

## CLI（经统一入口）

```bash
cargo run -p ffmpeg-demo -- --list-sources
cargo run -p ffmpeg-demo -- capture -m 0 -o out.h264
```

## 文档

- [Linux 最小 FFmpeg 构建](../../docs/capture-encode/linux-minimal-ffmpeg-build.md)
- [Windows 最小 FFmpeg 构建](../../docs/capture-encode/windows-minimal-ffmpeg-build.md)
- [Windows 零拷贝采集编码设计](../../docs/capture-encode/win-zero-copy-design.md)
