# Linux 最小化 FFmpeg 编译指南

本文档完整梳理 `ffmpeg-demo` 在 Linux 上的 **FFmpeg 8.1 最小化构建方案**，与脚本 [`scripts/build-ffmpeg-linux.sh`](../scripts/build-ffmpeg-linux.sh) 一一对应。

---

## 1. 目标与范围

### 1.1 要编进 FFmpeg 的能力

| 能力 | FFmpeg 组件 | 仓库用途 |
|------|-------------|----------|
| X11 屏幕/窗口采集 | `x11grab`（libavdevice + libxcb） | `src/capture/linux.rs` |
| 像素格式转换 | libswscale | `src/pipeline/linux.rs` BGRA → YUV420P |
| H.264 编码 | `libx264`、`h264_vaapi`、`h264_nvenc` | `src/encode/linux.rs` |
| H.265 编码 | `libx265`、`hevc_vaapi`、`hevc_nvenc` | 预留 HE VC 输出 |
| AAC 音频编码 | 内置 `aac` | 预留音频轨 |
| 裸流封装 | h264 / hevc / adts muxer | 输出 `.h264` / `.hevc` / `.aac` |

### 1.2 刻意不编入的内容

使用 `--disable-everything` 后白名单打开，**不包含** VP9、AV1、MP3、各类滤镜图、网络协议、其他 demuxer/muxer 等，以减小体积与依赖面。

### 1.3 版本对齐

| 组件 | 版本 |
|------|------|
| FFmpeg 源码 | **8.1.2**（`https://ffmpeg.org/releases/ffmpeg-8.1.2.tar.xz`） |
| ffmpeg-next / ffmpeg-sys-next | 8.1.0（`Cargo.toml`） |
| libavcodec SOVERSION | 62.x |
| Windows 预编译包 | `local_deps/ffmpeg-n8.1.2-win64-gpl-shared-8.1/` |

Linux 产物目录与 Windows 预编译包结构一致，便于跨平台链接：

```
local_deps/ffmpeg-n8.1.2-linux-gpl-shared/
├── bin/ffprobe          # 验证用（不编 ffmpeg 可执行文件本体）
├── include/             # 头文件
└── lib/                 # 共享库 + pkgconfig
    ├── libavcodec.so.62
    ├── libavformat.so.62
    ├── libavdevice.so.62
    ├── libswscale.so.9
    ├── libswresample.so.6
    ├── libavutil.so.60
    └── pkgconfig/
```

---

## 2. 构建方案总览

### 2.1 设计原则

1. **仓库内自包含**：依赖与中间产物放在 `build/ffmpeg-linux/`，最终库安装到 `local_deps/`，不污染系统 `/usr`。
2. **无需 sudo**：通过 `apt-get download` + `dpkg-deb -x` 解包 `.deb` 获取头文件与共享库，适合无 root 环境。
3. **FFmpeg 编共享库**：`--enable-shared --disable-static`，供 Rust `ffmpeg-sys-next` 动态链接。
4. **外部 codec 链共享库**：x264/x265/xcb 等使用 Ubuntu 官方 **`.so`**，避免 dev 包里的 **非 PIC 静态 `.a`** 链入 `.so` 时失败（见 §6）。
5. **AAC 用内置编码器**：不默认链 `libfdk-aac`（Ubuntu 静态库同样非 PIC，见 §6.3）。
6. **硬编按环境探测**：VAAPI / NVENC 仅在 pkg-config / 头文件可用时加入 configure。

### 2.2 目录布局

```
ffmpeg-demo-1/
├── scripts/build-ffmpeg-linux.sh    # 一键构建入口
├── build/ffmpeg-linux/              # 中间目录（可删）
│   ├── debs/                        # apt-get download 缓存的 .deb
│   ├── deps/                        # 解包后的依赖（头文件 + .so + .pc）
│   │   ├── usr/include/             # X11、libva、x264 等头文件
│   │   ├── usr/lib/x86_64-linux-gnu/ # 共享库 + pkgconfig
│   │   ├── share/pkgconfig/         # xproto 等 proto .pc
│   │   ├── include/ffnvcodec/       # nv-codec-headers
│   │   └── lib/pkgconfig/           # nv-codec、可选源码编译产物
│   └── src/                         # 源码树
│       ├── ffmpeg-8.1.2/
│       ├── nv-codec-headers-master/
│       └── nasm-2.16.03/            # 仅系统无 nasm 时
└── local_deps/ffmpeg-n8.1.2-linux-gpl-shared/  # 最终安装前缀
```

### 2.3 构建流水线

```mermaid
flowchart TD
    A[检查工具链 wget tar make gcc pkg-config apt-get dpkg-deb] --> B[build_nasm 可选]
    B --> C[build_deb_deps apt-get download + dpkg-deb -x]
    C --> D[fix_deb_pkgconfig 修正 prefix + 删除非 PIC .a]
    D --> E[build_x264 / build_x265 优先用 deb 共享库]
    E --> F[fetch_nv_codec_headers]
    F --> G[build_ffmpeg configure + make + install]
    G --> H[verify_build ffprobe 检查编码器]
    H --> I[local_deps/ffmpeg-n8.1.2-linux-gpl-shared]
```

脚本 `main()` 调用顺序：

```
build_nasm → build_deb_deps → build_x264 → build_x265 → fetch_nv_codec_headers → build_ffmpeg → verify_build
```

---

## 3. 依赖获取：apt-get download 方案

### 3.1 为何用 deb 解包而非 apt install

- 目标机器可能 **没有 sudo**；
- 需要把依赖固定在仓库内的 `build/ffmpeg-linux/deps/`，便于复现与清理；
- configure 阶段需要 **链接测试**（`-lxcb`、`-lva` 等），仅有头文件不够，必须同时有 **运行时 `.so`**。

### 3.2 下载的 deb 清单

脚本一次性 `apt-get download` 以下包（Ubuntu 22.04 / jammy）：

**X11 / xcb（x11grab）— dev + 运行时**

| 包名 | 作用 |
|------|------|
| `libx11-dev` | X11 头文件 |
| `libx11-xcb-dev` | X11-xcb 桥接 |
| `libxcb1-dev` | libxcb 头文件 |
| `libxcb-shm0-dev` | xcb-shm |
| `libxcb-xfixes0-dev` | xcb-xfixes |
| `libxcb-shape0-dev` | xcb-shape |
| `libxau-dev` / `libxdmcp-dev` | X 认证 |
| `libxfixes-dev` / `libxext-dev` / `libxshmfence-dev` | X 扩展 |
| `libpthread-stubs0-dev` / `xorg-sgml-doctools` / `xtrans-dev` | 构建辅助 |
| `libxcb1` / `libxau6` / `libxdmcp6` | **运行时 .so**（configure 链接测试必需） |

**VAAPI / DRM（硬编）— dev + 运行时**

| 包名 | 作用 |
|------|------|
| `libva-dev` | VA-API 头文件 + pkgconfig |
| `libdrm-dev` | DRM 头文件 |
| `libva2` / `libva-drm2` / `libdrm2` | **运行时 .so**（`-lva` 链接测试） |
| `libnuma-dev` / `libnuma1` | x265 共享库依赖 libnuma |

**x264 / x265 — dev + 运行时**

| 包名 | 作用 |
|------|------|
| `libx264-dev` / `libx264-163` | H.264 头文件 + **libx264.so** |
| `libx265-dev` / `libx265-199` | H.265 头文件 + **libx265.so** |

> **注意**：只解包 `libx264-dev` 而不解包 `libx264-163`，configure 能找到头文件但链接测试会 `cannot find -lx264`。

### 3.3 解包与 pkg-config 修正

```bash
cd build/ffmpeg-linux/debs
apt-get download <上述包列表>
for deb in *.deb; do dpkg-deb -x "$deb" ../deps; done
```

`fix_deb_pkgconfig()` 做两件事：

1. **重写 `.pc` 里的 prefix**  
   - `usr/lib/.../pkgconfig/*.pc`：`prefix=/usr` → `prefix=${DEPS_DIR}/usr`  
   - `share/pkgconfig/xproto.pc` 等：`prefix=/usr` → `prefix=${DEPS_DIR}`  

2. **删除 dev 包中的非 PIC 静态库**（否则 FFmpeg 共享库链接失败）：

```bash
rm -f deps/usr/lib/x86_64-linux-gnu/libx264.a
rm -f deps/usr/lib/x86_64-linux-gnu/libx265.a
rm -f deps/usr/lib/x86_64-linux-gnu/libxcb.a
rm -f deps/usr/lib/x86_64-linux-gnu/libXau.a
rm -f deps/usr/lib/x86_64-linux-gnu/libXdmcp.a
```

### 3.4 PKG_CONFIG_PATH 合成

脚本使用 `deps_pkgconfig_path()`，按优先级拼接：

```
${DEPS_DIR}/lib/pkgconfig
${DEPS_DIR}/share/pkgconfig          # xproto 等
${DEPS_DIR}/usr/lib/x86_64-linux-gnu/pkgconfig
${DEPS_DIR}/usr/lib/pkgconfig
```

`xcb.pc` 依赖 `xproto`（经 `xau` 传递），因此 **必须** 同时包含 `share/pkgconfig`，否则报 `Package 'xproto' not found`。

---

## 4. 源码编译回退（x264 / x265 / nasm）

deb 解包成功后，`build_x264()` / `build_x265()` 检测到 pkg-config 已有 `x264` / `x265` 即 **跳过源码编译**。

仅在 deb 不可用时回退（需额外工具）：

| 组件 | 源码 | 编译选项 | 备注 |
|------|------|----------|------|
| nasm | nasm.us 2.16.03 | 安装到 `${DEPS_DIR}/bin` | 系统无 nasm 时 |
| x264 | videolan stable 分支 | `--enable-static --enable-pic` | 静态 PIC，仅作回退 |
| x265 | bitbucket 3.5 | cmake `-DENABLE_PIC=ON` | 需 cmake；静态链入 .so 易出 undefined symbol，**不推荐** |
| fdk-aac | sourceforge 2.0.3 | `--with-pic` | 脚本保留函数但 **main 未调用** |

当前推荐路径：**始终用 deb 共享库**，不要混用 `deps/lib/` 下早期源码编译的静态 x264/x265（脚本会在 main 里 `rm -f deps/lib/pkgconfig/x264.pc x265.pc`）。

---

## 5. NVENC 与 VAAPI

### 5.1 nv-codec-headers

- 有 `git`：`git clone --depth 1 --branch sdk/13.0` FFmpeg 官方仓库  
- 无 `git`：下载 GitHub tarball 解压为 `nv-codec-headers-master`  
- `make install PREFIX=${DEPS_DIR}` → `${DEPS_DIR}/include/ffnvcodec/nvEncodeAPI.h`

检测到该头文件后 configure 追加：

```
--enable-nvenc
--enable-encoder=h264_nvenc
--enable-encoder=hevc_nvenc
```

运行时仍需 **NVIDIA 专有驱动**；无 GPU 时编码器虽编入，打开会失败，项目会自动回退 VAAPI / libx264。

### 5.2 VAAPI

`pkg-config --exists libva` 且 deb 中含 `libva2` 运行时库时追加：

```
--enable-vaapi --enable-libdrm
--enable-encoder=h264_vaapi
--enable-encoder=hevc_vaapi
```

需本机存在 `/dev/dri/renderD*`，可用 `vainfo` 验证。

---

## 6. 关键工程问题（为何这样设计）

### 6.1 静态 .a 链入共享库失败（非 PIC）

FFmpeg 使用 `--enable-shared` 时，若 pkg-config 指向 dev 包里的 `libx264.a` / `libx265.a` / `libfdk-aac.a`，链接报错：

```
relocation R_X86_64_PC32 against symbol `stderr' can not be used when making a shared object
recompile with -fPIC
```

**对策**：删除 `.a`，只保留 `.so`；configure 链接测试走动态库。

### 6.2 xcb 链接需要完整 X 栈 .so

仅有 `libxcb1-dev` 不够，链接测试还需 `libXau.so`、`libXdmcp.so`：

```
undefined reference to `XauGetBestAuthByAddr'
undefined reference to `XdmcpWrap'
```

**对策**：同时 download `libxcb1`、`libxau6`、`libxdmcp6` 并解包。

### 6.3 为何不默认启用 libfdk_aac

Ubuntu `libfdk-aac-dev` 仅提供 **非 PIC 静态库**，与 §6.1 相同问题。内置 FFmpeg **aac** 编码器已满足一般需求，license 也更简单。

若必须用 `libfdk_aac`：

1. 从源码编译 fdk-aac（`--enable-static --with-pic`）到 `deps/lib/`；
2. configure 增加 `--enable-libfdk-aac --enable-encoder=libfdk_aac`；
3. 确保不使用 deb 里的 `libfdk-aac.a`。

### 6.4 x265 静态库链入 .so 的 numa 符号

即使用 PIC 静态 x265，`libavcodec.so` 仍可能出现大量 `undefined reference to x265_*` / `numa_*`。  
**对策**：使用 deb 的 `libx265.so` + `libnuma1`，pkg-config 走共享库路径。

---

## 7. FFmpeg configure 完整白名单

脚本实际执行的 configure（硬编 flags 按探测追加）：

```bash
./configure \
  --prefix="${PREFIX}" \
  --enable-shared \
  --disable-static \
  --disable-debug \
  --disable-doc \
  --enable-gpl \
  --enable-version3 \
  --enable-nonfree \
  --disable-everything \
  \
  --enable-avcodec \
  --enable-avformat \
  --enable-avdevice \
  --enable-avutil \
  --enable-swscale \
  --enable-swresample \
  --enable-pic \
  \
  --enable-libx264 \
  --enable-libx265 \
  --enable-libxcb \
  --enable-indev=xcbgrab \
  --enable-protocol=file \
  \
  --enable-encoder=libx264 \
  --enable-encoder=libx265 \
  --enable-encoder=aac \
  \
  --enable-decoder=rawvideo \
  --enable-decoder=h264 \
  --enable-decoder=hevc \
  --enable-decoder=aac \
  \
  --enable-muxer=h264 \
  --enable-muxer=hevc \
  --enable-muxer=adts \
  --enable-muxer=mp4 \
  --enable-demuxer=rawvideo \
  \
  --enable-filter=scale \
  --enable-filter=format \
  \
  --extra-cflags="-I${DEPS_DIR}/include -I${DEPS_DIR}/usr/include" \
  --extra-ldflags="-L${DEPS_DIR}/lib -L${DEPS_DIR}/usr/lib/x86_64-linux-gnu -Wl,-rpath,${PREFIX}/lib" \
  \
  # 条件追加（探测成功时）:
  # --enable-vaapi --enable-libdrm
  # --enable-encoder=h264_vaapi --enable-encoder=hevc_vaapi
  # --enable-nvenc
  # --enable-encoder=h264_nvenc --enable-encoder=hevc_nvenc
```

编译安装：

```bash
make -j$(nproc)
make install
make ffprobe && install -m755 ffprobe ${PREFIX}/bin/
```

**许可证**：`libx264` / `libx265` 为 **GPL**；内置 `aac` 无额外限制；若启用 `libfdk_aac` 为 **non-free**。

---

## 8. 一键构建

### 8.1 命令

```bash
cd /path/to/ffmpeg-demo-1
chmod +x scripts/build-ffmpeg-linux.sh
./scripts/build-ffmpeg-linux.sh
```

### 8.2 环境变量

| 变量 | 默认 | 含义 |
|------|------|------|
| `JOBS` | `nproc` | 并行编译线程数 |

### 8.3 前置工具

| 工具 | 用途 |
|------|------|
| `wget` / `curl` | 下载 FFmpeg、nv-codec-headers |
| `tar` | 解包 |
| `make` / `gcc` | 编译 |
| `pkg-config` | 探测依赖 |
| `apt-get` / `dpkg-deb` | 下载并解包 deb（**必需**） |

系统已有 dev 包时可跳过 deb 下载，但脚本仍依赖 `apt-get download` 拉取到本地；若已 `sudo apt install` 全套 dev 包，可把 `PKG_CONFIG_PATH` 指向系统路径并手动 configure（见 §10 手动构建）。

预计耗时：首次约 **5–15 分钟**（主要耗时在 FFmpeg 编译与 deb 下载）。

---

## 9. 验证

```bash
PREFIX="$PWD/local_deps/ffmpeg-n8.1.2-linux-gpl-shared"
DEPS="$PWD/build/ffmpeg-linux/deps"
export LD_LIBRARY_PATH="${PREFIX}/lib:${DEPS}/usr/lib/x86_64-linux-gnu"

# pkg-config
export PKG_CONFIG_PATH="${PREFIX}/lib/pkgconfig"
pkg-config --modversion libavcodec   # 期望 62.x

# 编码器
${PREFIX}/bin/ffprobe -hide_banner -encoders 2>/dev/null | grep -E '264|265|aac'
```

期望输出（硬编因硬件而异）：

```
 V....D libx264              libx264 H.264 / AVC ...
 V....D h264_nvenc           NVIDIA NVENC H.264 encoder
 V....D h264_vaapi           H.264/AVC (VAAPI)
 V....D libx265              libx265 H.265 / HEVC ...
 V....D hevc_nvenc           NVIDIA NVENC hevc encoder
 V....D hevc_vaapi           H.265/HEVC (VAAPI)
 A....D aac                  AAC (Advanced Audio Coding)
```

采集设备：

```bash
${PREFIX}/bin/ffprobe -hide_banner -sources x11grab 2>&1 | head
```

---

## 10. 与 ffmpeg-demo 集成

### 10.1 数据流

```
x11grab (libavdevice)
    ↓ 解码 raw/BGRA
libswscale → YUV420P
    ↓
libx264 / h264_vaapi / h264_nvenc  →  .h264 裸流
libx265 / hevc_vaapi / hevc_nvenc  →  .hevc 裸流（预留）
aac                                 →  .aac / MP4 音轨（预留）
```

Linux H.264 编码器优先级（`src/encode/linux.rs`）：

1. `h264_vaapi`
2. `h264_nvenc`
3. `libx264`

### 10.2 Rust 链接配置

**编译 / 链接时**（`ffmpeg-sys-next` 通过 pkg-config 找 FFmpeg）：

```bash
export PKG_CONFIG_PATH="$PWD/local_deps/ffmpeg-n8.1.2-linux-gpl-shared/lib/pkgconfig"
```

`.cargo/config.toml` 已配置 Linux 目标：

```toml
[target.x86_64-unknown-linux-gnu.env]
PKG_CONFIG_PATH = "local_deps/ffmpeg-n8.1.2-linux-gpl-shared/lib/pkgconfig"
```

**运行时**（加载 `libavcodec.so` 及其依赖 `libx264.so` 等）：

```bash
export LD_LIBRARY_PATH="$PWD/local_deps/ffmpeg-n8.1.2-linux-gpl-shared/lib:$LD_LIBRARY_PATH"
# 若运行时尚未把 x264/x265 装到系统，可能还需 build 阶段 deps 里的 .so：
# export LD_LIBRARY_PATH="$LD_LIBRARY_PATH:$PWD/build/ffmpeg-linux/deps/usr/lib/x86_64-linux-gnu"
```

**bindgen 额外依赖**（`cargo build` 生成 `ffmpeg-sys-next` 绑定时）：

```bash
sudo apt-get install -y libclang-dev build-essential
# 或设置 LIBCLANG_PATH 指向 libclang.so 所在目录
```

```bash
cargo build
cargo run -- --list-sources
cargo run -- -m 0 -o output.h264
```

---

## 11. 常见问题

| 现象 | 原因 | 处理 |
|------|------|------|
| `Package 'xproto' not found` | `PKG_CONFIG_PATH` 缺 `share/pkgconfig` | 确认 `fix_deb_pkgconfig` 已执行；路径含 `${DEPS_DIR}/share/pkgconfig` |
| `cannot find -lxcb` / Xau 符号未定义 | 缺运行时 `.so` 或链了 `.a` | download `libxcb1` `libxau6` `libxdmcp6`；删除 `libxcb.a` |
| `cannot find -lva` | 缺 `libva2` 运行时包 | download `libva2` 并解包 |
| `x265 not found` / numa 符号 | 链了静态 x265 或缺 libnuma | 用 deb 的 `libx265-199` + `libnuma1`；删 `libx265.a` |
| `relocation ... recompile with -fPIC` | 静态非 PIC 库链入 .so | 删对应 `.a`，只保留 `.so` |
| `ERROR: vaapi requested but not found` | 无 libva 运行时 | 解包 `libva2` |
| `h264_vaapi` 打开失败 | 无 DRI 设备或驱动 | 检查 `/dev/dri/renderD*`、`vainfo` |
| `h264_nvenc` 不可用 | 无 NVIDIA 驱动 | 可忽略，回退 vaapi/x264 |
| Rust `cannot find -lavcodec` | `PKG_CONFIG_PATH` 指向 Windows 路径 | 使用 Linux 的 `local_deps/ffmpeg-n8.1.2-linux-gpl-shared` |
| `Unable to find libclang` | 缺 clang 开发包 | `apt install libclang-dev build-essential` |
| `ffmpeg-n8.1.2.tar.xz` 404 | 版本号带 `n` 前缀 | 正确 URL 为 `ffmpeg-8.1.2.tar.xz`（脚本已修正） |

---

## 12. 清理与重建

```bash
# 仅删中间产物（保留已安装的 local_deps）
rm -rf build/ffmpeg-linux

# 完全重装
rm -rf local_deps/ffmpeg-n8.1.2-linux-gpl-shared build/ffmpeg-linux
./scripts/build-ffmpeg-linux.sh
```

---

## 13. 手动构建（可选）

已 `sudo apt install` 全套 dev 包、且希望直接用系统路径时，可参考脚本 `build_ffmpeg()` 的 configure 参数，自行指定：

```bash
export PKG_CONFIG_PATH="/usr/lib/x86_64-linux-gnu/pkgconfig"
./configure ...  # 同 §7
make -j$(nproc) && make install
```

仍建议对 x264/x265 **使用共享库**（`-dev` 包 + 运行时包），不要 `-static` 链 codec 进 `libavcodec.so`。

---

## 14. 相关文件索引

| 文件 | 说明 |
|------|------|
| [`scripts/build-ffmpeg-linux.sh`](../scripts/build-ffmpeg-linux.sh) | 一键构建脚本（本文档的实现） |
| [`.cargo/config.toml`](../.cargo/config.toml) | Linux / Windows 分平台 `PKG_CONFIG_PATH` |
| [`readme.md`](../readme.md) | 项目总览与 Linux 快速上手 |
| [`src/encode/linux.rs`](../src/encode/linux.rs) | Linux 编码器选择与回退逻辑 |
| [`src/capture/linux.rs`](../src/capture/linux.rs) | x11grab 采集 |
| [`src/pipeline/linux.rs`](../src/pipeline/linux.rs) | 采集 + swscale + 编码流水线 |
