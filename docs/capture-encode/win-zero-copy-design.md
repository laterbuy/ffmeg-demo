# 桌面采集编码设计（Windows / Linux X11）

> **文档版本**：1.1  
> **项目**：ffmpeg-demo  
> **状态**：已实现  
> **平台**：Windows 10/11（WGC 零拷贝）、Linux X11（x11grab + 独立编码）

---

## 1. 设计目标

在 Windows 上实现 **屏幕/窗口采集 → H.264 编码** 的全 GPU 路径，满足：

| 目标 | 说明 |
|------|------|
| **零拷贝** | 采集、色彩转换、编码全程在 D3D11 纹理上，不经 CPU 内存 |
| **低延迟** | 硬编参数面向实时场景（AMF lowlatency、NVENC ll 等） |
| **多厂商 GPU** | AMD / NVIDIA / Intel 自动选择对应 d3d11 硬编 |
| **灵活采集** | 整屏（monitor）或指定窗口（HWND） |

**输出**：H.264 Annex-B 裸流（`.h264`），非 MP4 容器。

**端到端数据流**：

```
gfxcapture (WGC, d3d11 BGRA)
  → SharedBgraBridge
  → BGRA→NV12（VideoProcessor | GPU shader）
  → h264_amf / h264_nvenc / h264_mf
  → output.h264
```

---

## 2. 采集方案

### 2.1 Windows：gfxcapture（WGC）

FFmpeg 8.x **gfxcapture** 滤镜，底层为 **Windows Graphics.Capture (WGC)**：

| 项 | 说明 |
|----|------|
| API | `Windows.Graphics.Capture` |
| 输出 | `AV_PIX_FMT_D3D11`（BGRA，GPU 零拷贝） |
| 采集目标 | 显示器（`monitor_idx`）/ 窗口（`hwnd`） |

特性：

- 与 d3d11 硬编输入直接衔接，无需 `hwdownload`
- Win11 默认无黄色边框（未启用 `display_border`；系统可关闭截图边框）

等价 FFmpeg 命令：

```bash
-filter_complex "gfxcapture=monitor_idx=0:max_framerate=30"
```

### 2.2 采集配置

实现位于 `src/capture/windows.rs`：

| 目标 | CLI | gfxcapture 参数 |
|------|-----|-----------------|
| 显示器 | `--monitor N`（默认 0） | `monitor_idx=N` |
| 窗口 | `--hwnd 0x...` | `hwnd=...` |

窗口 ID 可通过 `--list-sources` 获取：

```powershell
cargo run -- --list-sources
cargo run -- --hwnd 0x860BF0
```

---

## 3. 总体架构

### 3.1 分层视图

```
┌─────────────────────────────────────────────────────────┐
│ 采集层    FFmpeg gfxcapture (WGC → d3d11 BGRA)          │
├─────────────────────────────────────────────────────────┤
│ 桥接层    SharedBgraBridge (capture device → VPP device)│
├─────────────────────────────────────────────────────────┤
│ 转换层    D3d11BgraToNv12 (VPP Blt | GPU shader)        │
├─────────────────────────────────────────────────────────┤
│ 编码层    HwVideoEncoder (AMF / NVENC / MF, d3d11/NV12) │
├─────────────────────────────────────────────────────────┤
│ 输出层    H.264 裸流 mux (format=h264)                  │
└─────────────────────────────────────────────────────────┘
         ▲                              │
         │         CapturePipeline       │
         └──────── Rust 主循环 ─────────┘
```

### 3.2 FFmpeg Filter Graph

Rust 仅构建 **gfxcapture → buffersink**，不含 `hwdownload`：

```
gfxcapture=max_framerate=30:monitor_idx=0 [gpu_out]
```

主循环通过 `buffersink` 拉取 d3d11 帧，后续转换与编码在 Rust + D3D11 模块完成。

### 3.3 双 D3D11 Device

gfxcapture 与 VideoProcessor **不在同一 D3D11 device**，必须桥接：

| Device | 来源 | 职责 |
|--------|------|------|
| **capture device** | gfxcapture 首帧 `hw_frames_ctx` | WGC 输出 BGRA |
| **VPP device** | 同 adapter 创建 `VIDEO_SUPPORT \| BGRA` | 色彩转换、NV12 池、硬编 |

桥接方式（`SharedBgraBridge`）：

1. capture device 创建 `D3D11_RESOURCE_MISC_SHARED` BGRA 纹理
2. VPP device 通过 `OpenSharedResource` 打开
3. 每帧 `CopySubresourceRegion` 从 gfxcapture 纹理拷贝到共享纹理

---

## 4. 色彩转换（BGRA → NV12）

### 4.1 为什么需要转换

gfxcapture 输出 **BGRA**，H.264 硬编（AMF/NVENC/MF）在 d3d11 路径下需要 **NV12**。转换必须在 GPU 完成以保持零拷贝。

### 4.2 双路径策略

| 路径 | 实现 | 优先级 | 触发条件 |
|------|------|--------|----------|
| VideoProcessor Blt | `d3d11/vpp.rs` | 高 | `probe_blt` 成功 |
| GPU shader 双 pass | `d3d11/shader_bgra_to_nv12.rs` | 低 | probe 失败或运行时 Blt 失败 |

VPP 路径使用 `ID3D11VideoProcessor::VideoProcessorBlt`，对齐 hwcodec 颜色空间设置。

Shader 路径用 `D3DCompile` 编译 VS + PS_Y + PS_UV，分别渲染 Y / UV 平面到 NV12 RTV。

### 4.3 NV12 偶数对齐

NV12 要求宽高为偶数。窗口采集常出现奇数尺寸（如 **2829×1882**），直接创建 NV12 纹理会 `E_INVALIDARG`，部分驱动甚至 ACCESS_VIOLATION。

```rust
// hw_frames.rs
pub fn align_nv12_size(w, h) -> (w & !1, h & !1)  // → 2828×1882
```

| 资源 | 尺寸 |
|------|------|
| BGRA 桥接纹理 | 原始采集尺寸 |
| NV12 池 / VPP / 编码器 | 对齐后偶数尺寸 |
| VPP 裁剪 | `SourceRect` 裁掉右侧/下侧 1px |

### 4.4 NV12 硬件帧池

`create_nv12_pool` 在 VPP device 上创建 FFmpeg `AVHWFramesContext`：

- 格式：`DXGI_FORMAT_NV12` → 回退 `420_OPAQUE`
- 池模式：**Dynamic**（`initial_pool_size=0`）优先；回退 ManualArray（`ArraySize=2`）
- 奇数尺寸 probe 直接跳过，避免驱动崩溃

---

## 5. 硬件编码

### 5.1 厂商自动选择

通过 DXGI `VendorId` 识别 **采集 GPU**（非系统默认 GPU），匹配 d3d11/NV12 硬编：

| 厂商 | VendorId | 编码器 | 关键参数 |
|------|----------|--------|----------|
| AMD | `0x1002` | `h264_amf` | `quality=balanced`, `usage=lowlatency` |
| NVIDIA | `0x10DE` | `h264_nvenc` | `preset=p4`, `tune=ll`, `delay=0` |
| Intel | `0x8086` | `h264_mf` | `hw_encoding=1`, `scenario=display_remoting` |

`HwVideoEncoder::open_auto` 按厂商优先，打开失败则 `amf → nvenc → mf` 依次回退。

CLI 强制指定：`--codec amf|nvenc|mf`

### 5.2 零拷贝编码绑定

```rust
encoder.set_format(Pixel::D3D11);
(*ctx).hw_frames_ctx = av_buffer_ref(nv12_pool);  // 共享 NV12 池
encoder.open_with(opts);
```

编码器直接 `send_frame` NV12 d3d11 帧，输出经 `format=h264` 写入裸流。

### 5.3 编码器 open 时序

AMF 等在 `open` 时会预占 NV12 pool surface，时序必须：

```
pull 首帧
  → converter.init()          // 创建 NV12 池
  → process_frame()           // 首帧 convert，占 1 surface
  → open_auto()               // 再 open 编码器
  → encode_frame()
  → av_frame_unref()          // 归还 surface
```

否则报错 `Static surface pool size exceeded`。

---

## 6. 主循环时序

`CapturePipeline::run`（`src/pipeline.rs`）：

```
┌──────────────────────────────────────────────────────────┐
│ while count < max_frames:                                │
│   ① pull_frame          ← buffersink (d3d11 BGRA)        │
│   ② [首帧] 提取 capture device + 打印 GPU 信息          │
│   ③ [首帧] converter.init(w, h)                          │
│   ④ process_frame       → NV12 d3d11                     │
│   ⑤ [首帧] open_auto    → 选编码器并 open                │
│   ⑥ encode_frame        → H.264 packet → 写文件           │
│   ⑦ count++                                              │
│ finish → flush + trailer                                   │
└──────────────────────────────────────────────────────────┘
```

**PTS 策略**：gfxcapture 无恒定帧率，编码使用 `pts = frame_index`，`time_base = {1, max_framerate}`。

---

## 7. 模块与源码结构

```
src/
├── main.rs                     # CLI
├── capture.rs                  # gfxcapture filter spec
├── pipeline.rs                 # FilterGraph + CapturePipeline
├── hw_encode.rs                # HwVideoEncoder + open_auto
├── gpu_convert/
│   └── d3d11_bgra_to_nv12.rs   # 转换调度（VPP / shader）
└── d3d11/
    ├── device.rs               # D3d11Device, adapter_info
    ├── vendor.rs               # GpuVendor, 编码器映射
    ├── frame.rs                # D3d11Frame
    ├── hw_frames.rs            # NV12 池, align_nv12_size
    ├── shared_bgra.rs          # 跨 device BGRA 桥
    ├── vpp.rs                  # VideoProcessor + probe_blt
    └── shader_bgra_to_nv12.rs  # shader 回退路径

sources/                        # list_sources() 枚举显示器与窗口
build.rs                        # 复制 FFmpeg DLL 到 target/
```

### 7.1 关键类型

| 类型 | 文件 | 职责 |
|------|------|------|
| `CaptureConfig` | capture.rs | 采集目标 + filter spec |
| `CapturePipeline` | pipeline.rs | 主循环编排 |
| `D3d11Device` | device.rs | capture / VPP 设备管理 |
| `SharedBgraBridge` | shared_bgra.rs | 跨 device BGRA 拷贝 |
| `D3d11BgraToNv12` | gpu_convert/ | BGRA→NV12 双路径 |
| `HwVideoEncoder` | hw_encode.rs | d3d11 硬编 + 裸流输出 |
| `GpuVendor` | vendor.rs | PCI VendorId → 编码器 |

---

## 8. CLI 与运行

```powershell
# 环境
$env:PKG_CONFIG_PATH="local_deps/ffmpeg-n8.1.2-win64-gpl-shared-8.1/lib/pkgconfig"
$env:PATH="local_deps/ffmpeg-n8.1.2-win64-gpl-shared-8.1/bin;$env:PATH"

cargo run                              # 显示器 0，60 帧
cargo run -- --monitor 1               # 显示器 1
cargo run -- --hwnd 0x860BF0           # 指定窗口
cargo run -- -f 60 -n 300 -o out.h264  # 帧率 / 帧数 / 输出
cargo run -- --codec nvenc             # 强制 NVENC
```

| 参数 | 说明 | 默认 |
|------|------|------|
| `--monitor` | 显示器索引 | 0 |
| `--hwnd` | 窗口 HWND | — |
| `--fps` | 最大采集帧率 | 30 |
| `--frames` | 编码帧数 | 60 |
| `--output` | 输出路径 | `output.h264` |
| `--codec` | 编码器 amf/nvenc/mf | 按 GPU 自动 |

播放：`ffplay -f h264 output.h264`

---

## 9. 关键技术问题与对策

| 问题 | 根因 | 对策 |
|------|------|------|
| Pool 耗尽 | AMF open 预占 + static pool | dynamic 池 + 延迟 open + encode 后 unref |
| NV12 array 崩溃 | 驱动对 ArraySize>2 有 bug | 优先 dynamic；manual 仅 ArraySize=2 |
| VPP probe 失败 | FFmpeg native struct ≠ windows-rs struct | `make_winrs_stream()` 正确构造 |
| 窗口采集崩溃 | 奇数尺寸建 NV12 纹理 | `align_nv12_size` + probe 跳过奇数 |
| 误选 AMF | 固定 AMF 优先列表 | DXGI VendorId 厂商匹配 |

---

## 10. 约束与限制

1. **仅 Windows**：依赖 WGC、D3D11、DXGI。
2. **FFmpeg 8.1+**：需编入 `gfxcapture` 及三家硬编。
3. **单 adapter 假设**：capture / VPP / 编码在同一 GPU；多 GPU 异构未专门处理。
4. **帧率非恒定**：WGC 帧率由合成器决定，编码 pts 为序号。
5. **无容器**：输出 H.264 裸流，无音频。
6. **窗口采集**：仅 `--hwnd`，不支持标题/类名匹配。

---

## 11. 典型日志

```
[capture] 窗口 hwnd=0x860bf0
[d3d11] capture GPU: AMD Radeon RX ... (AMD)
[convert] NV12 偶数对齐: 2829x1882 → 2828x1882（裁掉右侧/下侧奇数像素）
[d3d11] VIDEO_SUPPORT device created on capture adapter
[d3d11] shared BGRA bridge 2829x1882 (capture → VPP device)
[d3d11] NV12 hw pool ok (dynamic) bind_flags=0x28 2828x1882
[vpp] 同设备 probe Blt 2828x1882: 成功
[convert] VideoProcessor BGRA→NV12
使用编码器: h264_amf (d3d11/nv12 硬编 2828x1882)
已编码 60 帧到 output.h264
```

---

## 12. Linux X11 路径（采集 / 编码分离）

### 12.1 设计思路

Linux 下 X11 桌面协议通过 FFmpeg **`x11grab`** 输入设备采集，帧为 CPU 内存（常见 `bgr0`/`rgb0`）。与 Windows 相同，**采集与编码在代码上解耦**：

```
X11Capture (x11grab)          LinuxVideoEncoder
       │                              ▲
       │  BGRA/RGB                    │ YUV420P
       └────── swscale ───────────────┘
```

| 模块 | 文件 | 职责 |
|------|------|------|
| 采集 | `capture/linux.rs` → `X11Capture` | 打开 x11grab，解码输出帧 |
| 枚举 | `sources/` | `list_sources()` 列出显示器与窗口 |
| 转换 | `pipeline/linux.rs` | swscale → YUV420P |
| 编码 | `encode/linux.rs` → `LinuxVideoEncoder` | H.264 裸流 |

### 12.2 采集配置

| 目标 | CLI | x11grab 行为 |
|------|-----|--------------|
| 显示器 N | `--monitor N` | XRandR 取区域 → `grab_x/grab_y/video_size` |
| 窗口 | `--hwnd 0x...` | `window_id` |
| DISPLAY | `--display :0` | 输入 URL（默认 `$DISPLAY`） |

列举显示器与窗口：

```bash
cargo run -- --list-sources
cargo run -- --list-sources --display :1
```

### 12.3 编码器回退

`LinuxVideoEncoder::open_auto` 依次尝试：

1. `h264_vaapi`（Intel/AMD 核显/独显，需 FFmpeg 编入）
2. `h264_nvenc`（NVIDIA）
3. `libx264`（软件兜底）

CLI：`--codec vaapi|nvenc|x264`

### 12.4 主循环（Linux）

```
X11Capture::open
loop:
  read_frame (x11grab)
  swscale → YUV420P
  [首帧] LinuxVideoEncoder::open_auto
  encode_frame → .h264
```

### 12.5 运行示例

```bash
cargo run -- --display :0.0
cargo run -- --hwnd 0x3600008 -f 30 -n 120
cargo run -- --codec x264 -o screen.h264
```

### 12.6 与 Windows 差异

| 项目 | Windows | Linux X11 |
|------|---------|-----------|
| 采集 API | WGC / gfxcapture | x11grab |
| 像素路径 | GPU 纹理零拷贝 | CPU → swscale |
| 编码输入 | d3d11 / NV12 | YUV420P |
| 硬编 | AMF / NVENC / MF | VAAPI / NVENC / x264 |

---

## 13. 依赖

| 组件 | 版本 |
|------|------|
| Rust | edition 2024 |
| ffmpeg-next / ffmpeg-sys-next | 8.1.0 |
| windows crate | 0.58（仅 Windows） |
| FFmpeg | 8.1+，Linux 需 `--enable-libx264`、可选 vaapi/nvenc |

---

## 14. 参考

- [FFmpeg gfxcapture](https://ffmpeg.org/ffmpeg-filters.html#gfxcapture)（Windows）
- [FFmpeg x11grab](https://ffmpeg.org/ffmpeg-devices.html#x11grab)（Linux）
- Windows Graphics Capture API
- FFmpeg D3D11VA 硬件帧上下文
- 项目 README：[readme.md](../readme.md)
