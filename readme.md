# ffmpeg-demo

跨平台屏幕/窗口采集 → H.264 裸流（`.h264`）。

| 平台 | 采集 | 编码 |
|------|------|------|
| **Windows** | gfxcapture (WGC, d3d11) | d3d11/NV12 零拷贝硬编 (AMF/NVENC/MF) |
| **Linux X11** | x11grab | 独立编码 (VAAPI/NVENC/libx264, YUV420P) |

## Windows

```powershell
$env:PKG_CONFIG_PATH="local_deps/ffmpeg-n8.1.2-win64-gpl-shared-8.1/lib/pkgconfig"
$env:PATH="local_deps/ffmpeg-n8.1.2-win64-gpl-shared-8.1/bin;$env:PATH"

cargo run                              # 显示器 0
cargo run -- --hwnd 0x123456           # 指定窗口
cargo run --example list_windows       # 列出 HWND
```

## Linux (X11)

```bash
export PKG_CONFIG_PATH=/path/to/ffmpeg/lib/pkgconfig
export LD_LIBRARY_PATH=/path/to/ffmpeg/lib

cargo run --example list_windows       # 列出显示器 + 窗口 ID
cargo run -- -m 0                      # 第一块屏（XRandR）
cargo run -- -m 1                      # 第二块屏
cargo run -- --hwnd 0x3600008          # 指定窗口
cargo run -- --codec x264              # 强制 libx264
```

播放：`ffplay -f h264 output.h264`

## 数据流

**Windows（零拷贝）**

```
gfxcapture → SharedBgraBridge → BGRA→NV12 (VPP|shader) → h264_amf/nvenc/mf → .h264
```

**Linux（采集/编码分离）**

```
x11grab → swscale (YUV420P) → h264_vaapi / h264_nvenc / libx264 → .h264
```

设计文档：[docs/win系统零拷贝采集编码设计.md](docs/win系统零拷贝采集编码设计.md)
