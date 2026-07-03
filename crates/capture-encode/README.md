# capture-encode

跨平台屏幕/窗口采集与 H.264 / AAC 编码库。

| 平台 | 采集 | 编码 |
|------|------|------|
| Windows | gfxcapture (WGC, d3d11) | AMF / NVENC / MF 零拷贝硬编 |
| Linux X11 | x11grab | VAAPI → libx264 |

## 公共 API

```rust
use capture_encode::api::*;

init()?;
let sources = list_all(&ListSourcesOptions::new())?;
let mut cap = Capturer::open(SourceRef::monitor(0), CaptureOptions::new())?;
let mut enc = H264Encoder::open(EncodeOptions::from_frame("out.h264", &frame, 30))?;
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
