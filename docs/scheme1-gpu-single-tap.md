# 方案 1：单路 GPU Tap — 详细设计

> 文档版本：2.0  
> 项目：ffmpeg-demo  
> 状态：**Phase 2.1 已实现**（默认：d3d11 零拷贝 BGRA→NV12 + AMF/MF/NVENC 硬编；`--staging` 为 CPU 像素回退）  
> 关联方案：gfxcapture 单路 buffersink → D3D11 转换 → FFmpeg 硬编

---

## 1. 背景与目标

### 1.1 背景

CPU 路径（`cargo run -- --cpu`）等价于：

```bash
ffmpeg -filter_complex \
  "gfxcapture=monitor_idx=0:max_framerate=30,hwdownload,format=bgra,format=yuv420p" \
  -c:v rawvideo -pix_fmt yuv420p output.yuv
```

数据流：`WGC → D3D11 纹理 → hwdownload（GPU→CPU）→ yuv420p → rawvideo 落盘`。

该路径**无法**在 Rust 侧访问 WGC/D3D11 纹理，且编码走 CPU rawvideo，不适合 GPU 零拷贝场景。

### 1.2 目标

实现 **方案 1：单路 tap**，职责划分如下：

| 环节       | 负责方              | 说明                                      |
|------------|---------------------|-------------------------------------------|
| 屏幕采集   | FFmpeg `gfxcapture` | WGC → D3D11 硬件帧（capture device）      |
| 帧拉取     | Rust pipeline       | buffersink 取 `AV_PIX_FMT_D3D11`          |
| GPU 转换   | 自定义 D3D11 模块   | BGRA → NV12（VPP 优先，shader 回退）      |
| 视频编码   | FFmpeg 硬编         | `h264_amf` / `h264_mf` / `h264_nvenc`     |
| 封装       | FFmpeg mux          | mp4                                       |

### 1.3 非目标

- 不在主路径 filter 链中使用 `hwdownload`（`--staging` 调试路径除外）
- 不使用 `rawvideo` 作为主路径编码器
- 不实现 split 双路（方案 B）

### 1.4 概念等价命令

```bash
# 采集：仅 gfxcapture，输出 d3d11
-filter_complex "gfxcapture=monitor_idx=0:max_framerate=30"

# 编码：GPU 硬编（本机实测 h264_amf + d3d11/NV12）
-c:v h264_amf output.mp4
```

---

## 2. 总体架构

### 2.1 默认 GPU 路径（Phase 2.1，零拷贝）

```
┌──────────────────────────────────────────────────────────────────────────┐
│ FFmpeg Filter Graph                                                      │
│   gfxcapture ──[AV_PIX_FMT_D3D11 / capture device]──► buffersink (gpu_out)│
└───────────────────────────────┬──────────────────────────────────────────┘
                                │ av_buffersink_get_frame()
                                ▼
┌──────────────────────────────────────────────────────────────────────────┐
│ Rust 主循环 (GpuCapturePipeline)                                         │
│                                                                          │
│  capture device                         VPP device (VIDEO_SUPPORT)     │
│  ┌─────────────────┐   SharedBgraBridge   ┌─────────────────────────┐   │
│  │ gfxcapture BGRA │ ──CopySubresource──► │ 共享 BGRA 纹理 (MISC_SHARED)│   │
│  └─────────────────┘                     └───────────┬─────────────┘   │
│                                                      │                   │
│                              ┌───────────────────────┴──────────────┐   │
│                              │ D3d11BgraToNv12                      │   │
│                              │  ① VPP VideoProcessorBlt（优先）     │   │
│                              │  ② GPU shader 双 pass Y/UV（回退）   │   │
│                              └───────────────────────┬──────────────┘   │
│                                                      │ NV12 d3d11       │
│                              ┌───────────────────────▼──────────────┐   │
│                              │ HwVideoEncoder::open_d3d11 (AMF…)   │   │
│                              │ send_frame → receive_packet → mp4  │   │
│                              └────────────────────────────────────┘   │
└──────────────────────────────────────────────────────────────────────────┘
```

### 2.2 本机实测路径（2026-06）

| 环节 | 实际选用 | 说明 |
|------|----------|------|
| 采集 device | gfxcapture 自带 D3D11 | 从首帧 `hw_frames_ctx` 提取 |
| 转换 device | 同 adapter `VIDEO_SUPPORT` 设备 | `D3d11Device::create_video_on_adapter()` |
| 跨 device 桥接 | `SharedBgraBridge` | `MISC_SHARED` + `OpenSharedResource` |
| BGRA→NV12 | **VPP Blt 优先**；**GPU shader 保留作回退** | probe/运行时失败或 `--shader` 时走 shader |
| NV12 池 | **dynamic**（`initial_pool_size=0`） | 按帧分配独立纹理 |
| 编码器 | **h264_amf**（d3d11/NV12） | AMF → MF → NVENC 自动探测 |

**双路径策略（均保留，不互删）：**

| 路径 | 模块 | 触发条件 |
|------|------|----------|
| VPP Blt | `d3d11/vpp.rs` | 默认；`probe_blt` 成功 |
| GPU shader | `d3d11/shader_bgra_to_nv12.rs` | probe 失败 / 首帧 Blt 失败 / `--shader` |

### 2.3 Staging 回退路径（`--staging`）

```
gfxcapture d3d11 → hwdownload BGRA → swscale yuv420p → HwVideoEncoder::open_software
```

用于调试或 NV12 池/硬编 d3d11 输入不可用时。GPU 采集 + CPU 像素 + 硬件编码器。

### 2.4 与 CPU 路径对比

| 项目           | CPU 路径 (`--cpu`)              | GPU 路径（默认）                          |
|----------------|---------------------------------|-------------------------------------------|
| filter 链      | gfxcapture + hwdownload + format | **仅 gfxcapture**                         |
| buffersink 输出 | yuv420p (CPU)                  | **d3d11 (GPU)**                           |
| 转换           | FFmpeg `format` 滤镜           | **D3D11 VPP / shader**                    |
| 编码           | `RawVideoEncoder` → `.yuv`     | **`HwVideoEncoder` → `.mp4`**             |
| 零拷贝         | ❌                              | ✅（capture→NV12→AMF 全程 GPU 纹理）      |

---

## 3. 模块设计

### 3.1 目录结构（当前实现）

```
src/
├── main.rs                          # 入口：默认 GPU，--cpu / --staging
├── capture.rs                       # CaptureConfig（gfxcapture spec）
├── convert.rs                       # CPU filter spec（fallback）
├── encode.rs                        # RawVideoEncoder（CPU fallback）
├── pipeline.rs                      # re-export Cpu/Gpu pipeline
├── cpu_pipeline.rs                  # CPU 路径
├── gpu_pipeline.rs                  # GpuFilterGraph + GpuCapturePipeline
├── hw_encode.rs                     # HwVideoEncoder（d3d11 / software 硬编）
│
├── d3d11/
│   ├── mod.rs
│   ├── device.rs                    # from_hw_frames_ctx + create_video_on_adapter
│   ├── frame.rs                     # D3d11Frame、AVBufferRefGuard
│   ├── error.rs
│   ├── hw_frames.rs                 # create_nv12_pool（dynamic / manual-array）
│   ├── shared_bgra.rs               # capture↔VPP 共享 BGRA 桥
│   ├── vpp.rs                       # D3d11VideoProcessor + probe_blt
│   └── shader_bgra_to_nv12.rs       # D3DCompile 双 pass BGRA→NV12
│
└── gpu_convert/
    ├── mod.rs                       # GpuConverter trait
    ├── d3d11_bgra_to_nv12.rs        # 默认零拷贝转换（VPP→shader 回退）
    └── staging.rs                   # FfmpegStagingConverter（--staging）
```

### 3.2 模块依赖

```
main
 └── GpuCapturePipeline (gpu_pipeline.rs)
      ├── CaptureConfig              (capture.rs)
      ├── GpuFilterGraph             (gpu_pipeline.rs)
      ├── d3d11::D3d11Device         (d3d11/device.rs)
      ├── d3d11::D3d11Frame          (d3d11/frame.rs)
      ├── GpuConverter               (gpu_convert/mod.rs)
      │    ├── D3d11BgraToNv12       → vpp / shader / shared_bgra / hw_frames
      │    └── FfmpegStagingConverter
      └── HwVideoEncoder             (hw_encode.rs)
```

---

## 4. Filter Graph 设计

### 4.1 滤镜描述

```
gfxcapture=monitor_idx={monitor_idx}:max_framerate={max_framerate}
```

| 参数            | 说明                         | 默认值   |
|-----------------|------------------------------|----------|
| `monitor_idx`   | 显示器索引                   | 0        |
| `max_framerate` | 最大采集帧率                 | 30       |

### 4.2 Graph 构建

```rust
// gpu_pipeline.rs — GpuFilterGraph::new
let spec = format!("{}[gpu_out]", capture.filter_spec());
graph.input("gpu_out", 0)?.parse(&spec)?;
```

### 4.3 预期 Graph Dump

```
+---------------------+
| Parsed_gfxcapture_0 | default ── [3200x2000 1:1 d3d11] ──► gpu_out (buffersink)
|    (gfxcapture)     |
+---------------------+
```

### 4.4 帧率与 PTS

`gfxcapture` **不保证恒定帧率**，仅受 `max_framerate` 上限约束。编码侧使用单调递增帧序号：`pts = frame_index`，`time_base = {1, framerate}`。

---

## 5. D3D11 层 (`d3d11/`)

### 5.1 双 Device 架构

gfxcapture 与 VideoProcessor 不在同一 D3D11 device 上，因此采用 **双 device + 共享纹理桥接**：

| Device | 来源 | 用途 |
|--------|------|------|
| **capture device** | 首帧 `AVFrame.hw_frames_ctx` | gfxcapture 输出 BGRA |
| **VPP device** | `D3D11CreateDevice(VIDEO_SUPPORT \| BGRA)` 同 adapter | VPP / shader 转换、NV12 池、AMF 硬编 |

`SharedBgraBridge`：在 capture device 创建 `MISC_SHARED` BGRA 纹理，VPP device 通过 `OpenSharedResource` 打开；每帧 `CopySubresourceRegion` 从 capture 帧复制到桥接纹理。

### 5.2 AVFrame 布局（D3D11）

```c
// AV_PIX_FMT_D3D11
data[0] → ID3D11Texture2D*   // 直接存储纹理指针（非二级指针）
data[1] → array slice index（intptr_t）
hw_frames_ctx → AVHWFramesContext
```

### 5.3 D3d11Frame

```rust
pub struct D3d11Frame<'a> {
    pub texture: NonNull<c_void>,  // ID3D11Texture2D*
    pub index: usize,
    pub width: u32,
    pub height: u32,
    pub pts: Option<i64>,
    _hw_frames_ref: AVBufferRefGuard,
}
```

从 `ffmpeg::frame::Video` 经 `D3d11Frame::try_from_video()` 解析；`hw_frames_ctx` ref++ 防止 pool 提前回收。

### 5.4 D3d11Device

- **`from_hw_frames_ctx`**：从 gfxcapture 首帧提取 capture device（lazy init）。
- **`create_video_on_adapter`**：在同 adapter 创建 `VIDEO_SUPPORT` 设备并注册 FFmpeg `AV_HWDEVICE_TYPE_D3D11VA`。

### 5.5 NV12 硬件帧池 (`hw_frames.rs`)

创建策略（按优先级）：

| 模式 | `initial_pool_size` | 说明 |
|------|---------------------|------|
| **dynamic**（默认成功） | 0 | FFmpeg 按帧分配独立 NV12 纹理，无 static pool 上限 |
| manual-array（回退） | 2 | 手动 `ArraySize=2` array 纹理；本机 `ArraySize>2` 会 ACCESS_VIOLATION |

`bind_flags` 优先 `SRV | RENDER_TARGET`（0x28），供 shader RTV 输出与 AMF 输入。

> **重要**：`h264_amf` 在 `open` 时会从 `hw_frames_ctx` 预占 surface。若使用 fixed-size static pool（如 array×2），必须在 **首帧 convert 完成后再 open 编码器**，否则 converter 首帧 `av_hwframe_get_buffer` 报 `Static surface pool size exceeded`。

### 5.6 VideoProcessor (`vpp.rs`)

- 初始化：`ID3D11VideoProcessorEnumerator` + `ID3D11VideoProcessor`
- 格式探测：`CheckVideoProcessorFormatConversion(BGRA→NV12)`
- 运行时 probe：`VideoProcessorBlt` 同设备试转换（3200×2000 / 640×480）
- `blt_available=false` 时自动切换 shader（shader 模块不删除）
- `VideoProcessorBlt` 须用 windows-rs 的 `D3D11_VIDEO_PROCESSOR_STREAM`（`make_winrs_stream`），勿 cast 88B native struct
- 使用 FFmpeg device lock/unlock 回调保护 video context

### 5.7 GPU Shader 回退 (`shader_bgra_to_nv12.rs`)

**与 VPP 并列保留**；VPP 不可用或 `--shader` 时使用（无 CPU swscale）：

- `D3DCompile` 编译 VS + 双 PS（Y pass / UV pass）
- BT.709 full range 色彩矩阵
- 输入：`SharedBgraBridge` 上的 BGRA SRV
- 输出：NV12 池帧的 Y / UV 平面 RTV（`R8_UNORM` / `R8G8_UNORM`）

---

## 6. GPU 转换层 (`gpu_convert/`)

### 6.1 GpuConverter Trait

```rust
pub trait GpuConverter {
    fn init(&mut self, device: &D3d11Device, width, height, src_sw_format) -> Result<...>;
    fn output_sw_format(&self) -> Pixel;
    fn process_frame(&mut self, src: &frame::Video) -> Result<&mut frame::Video, ...>;
    fn hw_frames_ref(&self) -> Option<*mut AVBufferRef>;  // d3d11 路径供 encoder 复用
}
```

### 6.2 D3d11BgraToNv12（默认，`D3d11BgraToNv12::new(framerate)`）

初始化顺序：

1. `create_video_on_adapter(capture_device)` → VPP device
2. `SharedBgraBridge::new(capture, vpp, w, h)`
3. `create_nv12_pool(vpp_device, w, h)` → dynamic NV12 池
4. `D3d11VideoProcessor::new` + `probe_blt`
   - 成功 → `ConvertMode::Vpp`
   - 失败 → `ConvertMode::Shader`（`D3d11ShaderBgraToNv12`）

每帧 `process_frame`：

1. `bridge.copy_from_capture(src_d3d11)`
2. `av_hwframe_get_buffer(dst_frames_ref, dst_frame)`
3. VPP `convert_textures` 或 shader `convert`
4. 返回 `dst_frame`（`AV_PIX_FMT_D3D11`，sw_format=NV12）

运行时 VPP 失败会降级到 shader（首帧后 `vpp_active=false`）。

### 6.3 FfmpegStagingConverter（`--staging`）

`av_hwframe_transfer_data`（d3d11→BGRA CPU）+ `swscale`（BGRA→yuv420p）。  
编码走 `HwVideoEncoder::open_software`，无 d3d11 输入。

---

## 7. 编码层 (`hw_encode.rs`)

### 7.1 编码器自动选型

```rust
const CANDIDATES: &[&str] = &["h264_amf", "h264_mf", "h264_nvenc"];
```

### 7.2 两种打开方式

| 方法 | 输入格式 | 用途 |
|------|----------|------|
| `open_d3d11` | `AV_PIX_FMT_D3D11` + 共享 `hw_frames_ctx` | 默认零拷贝路径 |
| `open_software` | yuv420p 系统内存 | `--staging` 路径 |

`open_d3d11` 将 converter 的 NV12 池 ref 到 `AVCodecContext.hw_frames_ctx`，AMF 通过 D3D11 接收纹理。

### 7.3 编码单帧与 surface 归还

```rust
pub fn encode_frame(&mut self, frame: &mut frame::Video) -> Result<()> {
    frame.set_pts(Some(self.frame_index));
    self.encoder.send_frame(frame)?;
    // receive_packet + write_interleaved ...
    if frame.format() == Pixel::D3D11 {
        av_frame_unref(frame);  // 立即归还 surface 给池
    }
}
```

`send_frame` 会 ref 硬件帧；若不 unref，与 AMF 内部持有叠加会导致 pool 耗尽。

### 7.4 AMF 选项

```rust
opts.set("quality", "balanced");
opts.set("usage", "lowlatency");
```

---

## 8. 主流水线 (`GpuCapturePipeline`)

### 8.1 配置

```rust
pub struct GpuPipelineConfig {
    pub capture: CaptureConfig,
    pub output: PathBuf,           // 默认 output.mp4
    pub max_frames: Option<u64>,   // 默认 60
    pub codec_name: Option<String>,
    pub use_staging: bool,         // false = 零拷贝（默认）
}
```

### 8.2 主循环（关键时序）

```
pull_frame
  → lazy init capture device（首帧 hw_frames_ctx）
  → converter.init（VPP device + bridge + NV12 pool + VPP/shader）
  → [staging] open_software 编码器
  → D3d11Frame tap + log
  → converter.process_frame（BGRA→NV12）
  → [d3d11] open_d3d11 编码器（**延后到首帧 convert 之后**）
  → encode_frame + unref
```

d3d11 路径** deliberately 延迟** `open_d3d11` 到首帧 convert 之后，避免 AMF open 预占 static pool。

### 8.3 入口 CLI

```
cargo run --bin ffmpeg-demo              # 默认：VPP 优先，shader 回退
cargo run --bin ffmpeg-demo -- --shader  # 强制 GPU shader（跳过 VPP）
cargo run --bin ffmpeg-demo -- --staging # staging + yuv420p 硬编
cargo run --bin ffmpeg-demo -- --cpu     # CPU 路径 → output.yuv

cargo run --bin vpp_blt_demo             # VPP Blt 独立诊断
```

---

## 9. 依赖

### 9.1 Cargo.toml

```toml
ffmpeg-next = "8.1.0"
ffmpeg-sys-next = "8.1.0"

[target.'cfg(windows)'.dependencies.windows]
features = [
    "Win32_Foundation",
    "Win32_Graphics_Direct3D",
    "Win32_Graphics_Direct3D_Fxc",   # D3DCompile（shader 回退）
    "Win32_Graphics_Direct3D11",
    "Win32_Graphics_Dxgi",
    "Win32_Graphics_Dxgi_Common",
    "Win32_Security",
]
```

### 9.2 构建与运行

```powershell
$env:PKG_CONFIG_PATH="local_deps/ffmpeg-n8.1.2-win64-gpl-shared-8.1/lib/pkgconfig"
$env:PATH="local_deps/ffmpeg-n8.1.2-win64-gpl-shared-8.1/bin;$env:PATH"
cargo run
```

`build.rs` 将 FFmpeg DLL 复制到 `target/{profile}/`。

---

## 10. 错误处理

| 场景 | 检测点 | 行为 |
|------|--------|------|
| gfxcapture 不可用 | `capture.validate()` | 启动即报错 |
| 非 D3D11 帧 | `D3d11Frame::try_from_video` | `NotHardwareFrame` |
| VPP Blt 不可用 | `probe_blt` | 自动回退 GPU shader |
| Static pool 耗尽 | `av_hwframe_get_buffer` | dynamic 池 + 延迟 open + encode 后 unref |
| NV12 array>2 崩溃 | `CreateTexture2D` | 使用 dynamic 池，manual-array 限 2 |
| 编码器 open 失败 | `find_hw_encoder_name` / `open_*` | 按 AMF→MF→NVENC 探测 |

---

## 11. 序列图（默认路径单帧）

```
WGC Compositor
    │ D3D11 texture（capture device）
    ▼
gfxcapture → buffersink
    │ AVFrame { D3D11, BGRA }
    ▼
SharedBgraBridge.copy_from_capture
    │ BGRA on VPP device
    ▼
D3d11ShaderBgraToNv12（或 VPP Blt）
    │ NV12 d3d11 frame（dynamic pool）
    ▼
HwVideoEncoder::open_d3d11（首帧 convert 后）
    │ h264_amf send_frame
    ▼
av_frame_unref → mp4 write_interleaved
```

---

## 12. 实施状态

### Phase 1 — 骨架连通 ✅

- [x] `GpuFilterGraph`：gfxcapture → buffersink
- [x] `d3d11/frame.rs` + `d3d11/device.rs`
- [x] `hw_encode.rs`：硬编输出 mp4
- [x] `GpuCapturePipeline` 主循环
- [x] `main.rs` GPU / CPU 双路径

### Phase 2 — Staging 路径 ✅

- [x] `FfmpegStagingConverter`（`--staging`）
- [x] `HwVideoEncoder::open_software`
- [x] 编码器 auto-detect（AMF → MF → NVENC）

### Phase 2.1 — D3D11 零拷贝 ✅

- [x] 双 device + `SharedBgraBridge`
- [x] `create_nv12_pool`（dynamic + manual-array 回退）
- [x] `D3d11VideoProcessor` + `probe_blt`
- [x] `D3d11ShaderBgraToNv12` GPU 回退（无 CPU swscale）
- [x] `HwVideoEncoder::open_d3d11` + encode 后 unref
- [x] 延迟 open 编码器（d3d11 路径）
- [x] 本机验证：3200×2000，60 帧 → `output.mp4`

### Phase 3 — 待优化

- [x] VPP Blt 诊断 demo（`vpp_blt_demo`）；VPP + shader 双路径保留
- [ ] GPU Fence 替代 Flush
- [ ] 可选 `fps` 滤镜稳定输出帧率
- [ ] 10bit / HDR 采集格式支持

---

## 13. 风险与对策（实测更新）

| 风险 | 影响 | 对策（已实现） |
|------|------|----------------|
| capture / VPP 不同 device | 无法直接 CopySubresource | `SharedBgraBridge`（MISC_SHARED） |
| VPP Blt stream 布局错误 | probe 误报失败 | `make_winrs_stream`（windows-rs 72B struct） |
| VPP 运行时失败 | 单帧中断 | 自动降级 shader，模块保留 |
| NV12 array ArraySize>2 | CreateTexture2D ACCESS_VIOLATION | dynamic 池（`initial_pool_size=0`） |
| AMF open 预占 static pool | 首帧 convert 失败 | 延迟 `open_d3d11` 到首帧 convert 后 |
| send_frame 不 unref | pool 耗尽 | `encode_frame` 后立即 `av_frame_unref` |
| ffmpeg-next 不暴露 hw API | 无法高层配置 | 局部 `ffmpeg-sys-next` unsafe 封装 |

---

## 14. 测试验证

```powershell
cargo run
# 期望 stderr：
#   [d3d11] NV12 hw pool ok (dynamic) ...
#   [convert] GPU shader BGRA→NV12 就绪 ...
#   使用编码器: h264_amf (d3d11/nv12 硬编，编码在 GPU)
#   已编码 60 帧到 output.mp4

ffprobe -show_streams output.mp4
ffplay output.mp4
```

| 测试项 | 期望 |
|--------|------|
| filter graph | dump 含 `d3d11` |
| 首帧格式 | `AV_PIX_FMT_D3D11` |
| 零拷贝路径 | 无 hwdownload（非 `--staging`） |
| 输出 | `output.mp4` 可播放 |

---

## 15. 参考资料

- 源码：`src/gpu_pipeline.rs`、`src/gpu_convert/d3d11_bgra_to_nv12.rs`、`src/d3d11/`
- FFmpeg gfxcapture：`local_deps/.../doc/ffmpeg-filters.html#gfxcapture`
- D3D11VA hwcontext：`local_deps/.../include/libavutil/hwcontext_d3d11va.h`
- hwcodec 参考：VPP 初始化与 `D3D11_VIDEO_PROCESSOR_STREAM` 布局

---

## 附录 A：CPU 路径保留

```rust
// main.rs
if use_cpu { run_cpu() } else { run_gpu() }
```

CPU 路径（`cpu_pipeline.rs`）继续服务 `output.yuv` 调试场景，与方案 1 互不冲突。
