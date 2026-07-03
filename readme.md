# ffmpeg-demo

零拷贝屏幕/窗口采集 → H.264 硬编 → **H.264 裸流**（`.h264`）。

## 运行

```powershell
$env:PKG_CONFIG_PATH="local_deps/ffmpeg-n8.1.2-win64-gpl-shared-8.1/lib/pkgconfig"
$env:PATH="local_deps/ffmpeg-n8.1.2-win64-gpl-shared-8.1/bin;$env:PATH"

# 默认：显示器 0
cargo run --bin ffmpeg-demo

# 指定窗口 HWND
cargo run --bin ffmpeg-demo -- --hwnd 0x123456
```

```powershell
cargo run --bin ffmpeg-demo -- --help
```

播放裸流：

```powershell
ffplay -f h264 output.h264
```

## 数据流

```
gfxcapture（显示器 / HWND 窗口）→ d3d11 BGRA
  → SharedBgraBridge → BGRA→NV12（VideoProcessor | GPU shader）
  → h264_amf / h264_nvenc / h264_mf（按采集 GPU 自动选择）
  → output.h264
```

设计文档：[docs/scheme1-gpu-single-tap.md](docs/scheme1-gpu-single-tap.md)
