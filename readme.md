# ffmpeg-demo

跨平台屏幕/窗口采集 → H.264 裸流（`.h264`）。

| 平台 | 采集 | 编码 |
|------|------|------|
| **Windows** | gfxcapture (WGC, d3d11) | d3d11/NV12 零拷贝硬编 (AMF/NVENC/MF) |
| **Linux X11** | x11grab | 独立编码 (VAAPI/NVENC/libx264, YUV420P) |

## 公共 API（`ffmpeg_demo::api`）

三类接口解耦，可单独或组合使用：

| 接口 | 模块 | 主要类型 / 函数 |
|------|------|-----------------|
| **1. 枚举源** | `api::sources` | `list_all()`, `CaptureSource.native_size`, `SourceKind` |
| **2. 采集** | `api::capture` | `Capturer::open()`, `read_frame()`（原生分辨率） |
| **3. 编码** | `api::encode` | `H264Encoder::open()`, `EncodeOptions::from_frame()`, `finish()` |

### Example 演示

```powershell
# 1. 枚举显示器 / 窗口
cargo run --example 01_list_sources

# 2. 仅采集 N 帧（不编码）
cargo run --example 02_capture -- --monitor 0 --frames 10

# 3. 采集 + H.264 编码
cargo run --example 03_encode -- -n 60 -o demo.h264
```

```rust
use ffmpeg_demo::api::*;

init()?;

// 1. 枚举
let sources = list_all(&ListSourcesOptions::new())?;
println!("{}", format_classified(&sources));

// 2. 采集（原生分辨率）
let mut cap = Capturer::open(SourceRef::monitor(0), CaptureOptions::new())?;
let mut frame = ffmpeg_next::frame::Video::empty();
cap.read_frame(&mut frame)?;

// 3. 编码（尺寸来自采集帧）
let mut enc = H264Encoder::open(EncodeOptions::from_frame("out.h264", &frame, 30))?;
enc.encode_frame(&mut frame)?;
enc.finish()?;
```

库接口（底层，仍可用）：`sources` / `capture` / `encode` / `pipeline`

## 列举可采集源（CLI）

```powershell
cargo run -- --list-sources
```

```bash
cargo run -- --list-sources
cargo run -- --list-sources --display :0
```

库接口（`src/sources/`）：

```rust
use ffmpeg_demo::sources::{list_sources, list_monitors, list_windows, ListSourcesOptions};

let sources = list_sources(&ListSourcesOptions::new())?;
```

## Windows

```powershell
$env:PKG_CONFIG_PATH="local_deps/ffmpeg-n8.1.2-win64-gpl-shared-8.1/lib/pkgconfig"
$env:PATH="local_deps/ffmpeg-n8.1.2-win64-gpl-shared-8.1/bin;$env:PATH"

cargo run                              # 显示器 0
cargo run -- --hwnd 0x123456           # 指定窗口
```

## Linux (X11)

Linux 需本地编译最小 FFmpeg。完整构建方案（deb 解包、共享库策略、configure 白名单、Rust 集成与排错）见 [docs/linux-minimal-ffmpeg-build.md](docs/linux-minimal-ffmpeg-build.md)。

```bash
./scripts/build-ffmpeg-linux.sh

export PKG_CONFIG_PATH="$PWD/local_deps/ffmpeg-n8.1.2-linux-gpl-shared/lib/pkgconfig"
export LD_LIBRARY_PATH="$PWD/local_deps/ffmpeg-n8.1.2-linux-gpl-shared/lib"

cargo run -- --list-sources            # 列出显示器 + 窗口 ID
cargo run -- -m 0                      # 第一块屏（原生分辨率）
cargo run -- -m 1                      # 第二块屏
cargo run -- --hwnd 0x3600008          # 指定窗口
```

播放：`ffplay -f h264 output.h264`

编码器自动选择：`h264_vaapi` → `libx264`

## 数据流

**Windows（零拷贝）**

```
gfxcapture → SharedBgraBridge → BGRA→NV12 (VPP|shader) → h264_amf/nvenc/mf → .h264
```

**Linux（采集/编码分离）**

```
x11grab → swscale (NV12/YUV420P) → h264_vaapi / libx264 → .h264
```

设计文档：[docs/win系统零拷贝采集编码设计.md](docs/win系统零拷贝采集编码设计.md)
