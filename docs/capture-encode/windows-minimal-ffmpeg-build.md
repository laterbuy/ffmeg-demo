# Windows 最小化 FFmpeg 编译指南

本文档说明在 Windows 上为 `capture-encode` crate 构建 **FFmpeg 8.1 白名单（`--disable-everything`）** 时需要启用的组件。

与 Linux 文档 [`linux-minimal-ffmpeg-build.md`](linux-minimal-ffmpeg-build.md) 对应；当前仓库 Windows 开发默认使用预编译包 `local_deps/ffmpeg-n8.1.2-win64-gpl-shared-8.1/`，本文供**自行精简编译**时参考。

---

## 1. 目标与范围

### 1.1 要编进 FFmpeg 的能力

| 能力 | FFmpeg 组件 | 仓库用途 |
|------|-------------|----------|
| WGC 屏幕/窗口采集 | `gfxcapture` + `buffersink` + `d3d11va` | `crates/capture-encode` Windows 零拷贝 pipeline |
| CPU 桌面采集（备选） | `gdigrab` | 文档 RTMP 推流备选 |
| 音频采集 | `dshow`（libavdevice） | `src/capture/audio_windows.rs` |
| 像素 / 采样转换 | libswscale、libswresample | 软编路径、AAC 重采样 |
| H.264 硬编 | `h264_amf` / `h264_nvenc` / **`h264_mf`** | `src/encode/windows.rs` |
| H.264/H.265 软编 | `libx264` / `libx265` | CLI 推 RTMP、回退 |
| QSV / CUVID / AMF 扩展 | `h264_qsv`、`h264_cuvid` 等 | 可选保留，非主路径必需 |
| AAC 音频编码 | 内置 `aac` | `src/encode/audio_aac.rs` |
| 裸流封装 | `h264` / `adts` muxer | 输出 `.h264` / `.aac` |
| RTMP 推流 | `rtmp` + `flv` | → MediaMTX → 浏览器 WebRTC |
| RTSP 推拉 | `rtsp` / `rtp` muxer+demuxer | ↔ MediaMTX `:8554` |
| WHIP 直推（可选） | `whip` muxer + OpenSSL | FFmpeg → MediaMTX WebRTC 入口 |

### 1.2 与 MediaMTX / WebRTC 的分工

本仓库 WebRTC **浏览器播放**由 **MediaMTX** 提供（WHEP），FFmpeg 通常不需要编 WHEP demuxer。

```
方式 A（推荐，当前文档默认）
  FFmpeg --RTMP/flv--> MediaMTX:1935 --WebRTC/WHEP--> 浏览器 :8889

方式 B（可选，低延迟直推）
  FFmpeg --WHIP--> MediaMTX:8889/desktop/whip --WebRTC--> 浏览器

RTSP
  FFmpeg --rtsp--> MediaMTX:8554/desktop
  ffmpeg -i rtsp://127.0.0.1:8554/desktop ...   # 拉流
```

### 1.3 版本对齐

| 组件 | 版本 |
|------|------|
| FFmpeg 源码 | **8.1.2**（需含 `gfxcapture`、`whip`） |
| ffmpeg-next / ffmpeg-sys-next | 8.1.0（workspace `capture-encode`） |
| 预编译参考包 | `local_deps/ffmpeg-n8.1.2-win64-gpl-shared-8.1/` |

Windows 产物建议与预编译包目录结构一致：

```
local_deps/ffmpeg-n8.1.2-win64-gpl-shared-8.1/
├── bin/ffmpeg.exe / ffprobe.exe
├── include/
└── lib/
    ├── avcodec-62.dll
    ├── avformat-62.dll
    ├── avdevice-62.dll
    ├── avfilter-11.dll
    ├── swscale-9.dll
    ├── swresample-6.dll
    ├── avutil-60.dll
    └── pkgconfig/
```

---

## 2. configure 策略

### 2.1 设计原则

1. **`--disable-everything` + 白名单**：只打开需要的库、编解码器、协议、滤镜。
2. **保留已有硬编/软编选项**：libx265、QSV、CUVID 等即使本项目主路径不用，也可保留在 configure 中（不删）。
3. **必须补全采集链路**：`avfilter`/`gfxcapture`、`avdevice`/`dshow`、`d3d11va`、`h264_mf` 等是 Windows 主路径缺口。
4. **流媒体**：RTMP（WebRTC 联调）、RTSP 推拉、可选 WHIP 直推。

### 2.2 基础 configure（保留你已有的项）

以下为**已有/建议保留**的硬编与软编选项（勿删）：

```bash
./configure --prefix=/ffbuild/prefix --pkg-config-flags="--static" \
    $FFBUILD_TARGET_FLAGS \
    --enable-gpl \
    --enable-version3 \
    --disable-everything \
    --enable-shared \
    --disable-static \
    --enable-avcodec \
    --enable-avformat \
    --enable-avutil \
    --enable-swscale \
    --enable-libx264 \
    --enable-libx265 \
    --enable-encoder=libx264 \
    --enable-encoder=libx265 \
    --enable-decoder=h264 \
    --enable-decoder=hevc \
    --enable-libvpl \
    --enable-encoder=hevc_qsv \
    --enable-encoder=h264_qsv \
    --enable-decoder=h264_qsv \
    --enable-decoder=hevc_qsv \
    --enable-nvenc \
    --enable-encoder=hevc_nvenc \
    --enable-encoder=h264_nvenc \
    --enable-decoder=h264_cuvid \
    --enable-decoder=hevc_cuvid \
    --enable-amf \
    --enable-encoder=hevc_amf \
    --enable-encoder=h264_amf \
    --enable-decoder=h264_amf \
    --enable-decoder=hevc_amf \
    --enable-encoder=aac \
    --enable-decoder=aac \
    --extra-cflags="$FF_CFLAGS" --extra-cxxflags="$FF_CXXFLAGS" --extra-libs="$FF_LIBS" \
    --extra-ldflags="$FF_LDFLAGS" --extra-ldexeflags="$FF_LDEXEFLAGS" \
    --cc="$CC" --cxx="$CXX" --ar="$AR" --ranlib="$RANLIB" --nm="$NM" \
    --extra-version="$(date +%Y%m%d)"
```

### 2.3 必须追加（采集 / 编码 / 流媒体）

在 **§2.2 基础上追加**（不要删除 §2.2 已有项）：

```bash
    # ── 库 ──
    --enable-avdevice \
    --enable-avfilter \
    --enable-swresample \
    --enable-d3d11va \
    \
    # ── 采集 indev ──
    --enable-indev=dshow \
    --enable-indev=gdigrab \
    \
    # ── 视频滤镜（gfxcapture pipeline + RTMP CLI）──
    --enable-filter=gfxcapture \
    --enable-filter=buffersink \
    --enable-filter=hwdownload \
    --enable-filter=format \
    --enable-filter=scale \
    \
    # ── 硬编补充（Intel 回退）──
    --enable-encoder=h264_mf \
    \
    # ── 音频 PCM 解码（dshow 常见输出）──
    --enable-decoder=pcm_s16le \
    --enable-decoder=pcm_f32le \
    --enable-decoder=pcm_s24le \
    --enable-decoder=pcm_s32le \
    \
    # ── 封装 ──
    --enable-muxer=h264 \
    --enable-muxer=adts \
    --enable-muxer=flv \
    --enable-muxer=rtsp \
    --enable-muxer=rtp \
    --enable-demuxer=rtsp \
    --enable-demuxer=rtp \
    --enable-demuxer=live_flv \
    \
    # ── 流解析（RTSP 常用）──
    --enable-parser=h264 \
    --enable-parser=hevc \
    --enable-parser=aac \
    \
    # ── 协议 ──
    --enable-protocol=file \
    --enable-protocol=rtmp \
    --enable-protocol=tcp \
    --enable-protocol=udp \
    \
    # ── WHIP 直推 WebRTC（可选；需 OpenSSL）──
    --enable-muxer=whip \
    --enable-openssl \
    --enable-protocol=http \
    --enable-protocol=https \
```

### 2.4 追加项与缺口对照

| 追加项 | 缺了会怎样 |
|--------|-----------|
| `avfilter` + `gfxcapture` + `buffersink` | `cargo run -p ffmpeg-demo -- capture` 无法 WGC 采集 |
| `d3d11va` | d3d11 零拷贝硬编失败 |
| `avdevice` + `dshow` | Windows 音频 example / API 不可用 |
| `h264_mf` | Intel 等平台无 AMF/NVENC 时硬编链断裂 |
| `swresample` | dshow → AAC 格式转换失败 |
| `hwdownload` + `format` | CLI：`gfxcapture` → `libx264` → RTMP 失败 |
| `flv` + `rtmp` | 无法推流到 MediaMTX（WebRTC 联调主路径） |
| `rtsp`/`rtp` muxer+demuxer | 无法 RTSP 推拉 MediaMTX `:8554` |
| `whip` + `openssl` + `http(s)` | 无法用 FFmpeg 直推 WHIP（方式 B） |

---

## 3. 编译后验证

PowerShell（替换为实际 `bin` 路径）：

```powershell
$ff = "local_deps\ffmpeg-n8.1.2-win64-gpl-shared-8.1\bin\ffmpeg.exe"

# 采集 / 编码
& $ff -hide_banner -encoders 2>&1 | Select-String "h264_amf|h264_nvenc|h264_mf|aac"
& $ff -hide_banner -filters  2>&1 | Select-String "gfxcapture|hwdownload"
& $ff -hide_banner -sources  2>&1 | Select-String "dshow|gdigrab"

# 封装 / 流媒体
& $ff -hide_banner -muxers   2>&1 | Select-String "flv|rtsp|rtp|whip|adts|h264"
& $ff -hide_banner -demuxers 2>&1 | Select-String "rtsp|rtp|live_flv"
& $ff -hide_banner -protocols 2>&1 | Select-String "rtmp|tcp|udp|http"

# 列出 dshow 音频设备
& $ff -list_devices true -f dshow -i dummy
```

Rust 集成环境变量（与 readme 一致）：

```powershell
$env:PKG_CONFIG_PATH="local_deps/ffmpeg-n8.1.2-win64-gpl-shared-8.1/lib/pkgconfig"
$env:PATH="local_deps/ffmpeg-n8.1.2-win64-gpl-shared-8.1/bin;$env:PATH"

cargo run -p ffmpeg-demo -- --list-sources
cargo run -p capture-encode --example 04_audio_capture -- --device "麦克风名称"
```

---

## 4. 推流示例

### 4.1 RTMP → MediaMTX → WebRTC 播放

```powershell
# 终端 1
cargo run -p ffmpeg-demo -- mediamtx start

# 终端 2（gfxcapture + libx264；需 hwdownload）
$env:PATH="local_deps\ffmpeg-n8.1.2-win64-gpl-shared-8.1\bin;$env:PATH"
ffmpeg -filter_complex "gfxcapture=monitor_idx=0:max_framerate=30,hwdownload,format=bgra" `
  -c:v libx264 -preset ultrafast -tune zerolatency -pix_fmt yuv420p -g 60 `
  -f flv rtmp://127.0.0.1:1935/desktop

# 浏览器 WebRTC：http://127.0.0.1:8889/desktop
# 反控：http://127.0.0.1:9000/
```

### 4.2 RTSP 推 / 拉（MediaMTX :8554）

```powershell
# 推 RTSP
ffmpeg -re -f h264 -i output.h264 -c copy -f rtsp rtsp://127.0.0.1:8554/desktop

# 拉 RTSP
ffmpeg -i rtsp://127.0.0.1:8554/desktop -c copy -f mp4 recorded.mp4
```

### 4.3 WHIP 直推（可选，需 §2.3 whip/openssl）

```powershell
ffmpeg -filter_complex "gfxcapture=monitor_idx=0:max_framerate=30,hwdownload,format=bgra" `
  -c:v libx264 -preset ultrafast -pix_fmt yuv420p `
  -f whip http://127.0.0.1:8889/desktop/whip
```

---

## 5. 常见问题

### 5.1 `gfxcapture` 找不到

- FFmpeg 版本须 **≥ 8.x** 且 configure 含 `--enable-filter=gfxcapture`。
- 运行环境：Windows 10/11，支持 WGC。

### 5.2 `libx264` + `gfxcapture` 报 d3d11 无法转换

gfxcapture 输出 **d3d11 硬件帧**，不能直接接 `-pix_fmt yuv420p`。需加滤镜：

```text
gfxcapture=...,hwdownload,format=bgra
```

硬编零拷贝路径见 [`win-zero-copy-design.md`](win-zero-copy-design.md)（Rust pipeline，不经 libx264）。

### 5.3 dshow 音频 `--device default` 无效

Windows dshow 不支持 `default`，须指定设备名：

```powershell
ffmpeg -list_devices true -f dshow -i dummy
cargo run -p capture-encode --example 04_audio_capture -- --device "麦克风名称"
```

### 5.4 WHIP configure 失败

- WHIP 依赖 **OpenSSL** 与 DTLS/SRTP；Windows 上需安装 OpenSSL 开发包并在 configure 中 `--enable-openssl`。
- 若仅使用 RTMP → MediaMTX → WebRTC，**可不编 WHIP**，§2.3 中 whip/openssl 相关行可省略。

---

## 6. 相关文档

- [Windows 零拷贝采集编码设计](win-zero-copy-design.md)
- [Linux 最小 FFmpeg 构建](linux-minimal-ffmpeg-build.md)
- [MediaMTX WebRTC 播放](../mediamtx/webrtc-playback.md)
- [远程反控联调](../remote-control/phase1.md)
