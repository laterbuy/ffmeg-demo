#!/usr/bin/env bash
# 在本仓库内编译最小化 FFmpeg 8.1（Linux）
# 用途：x11grab 采集 + H.264/H.265 + AAC 编码，供 ffmpeg-demo 链接
set -euo pipefail
set -o pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BUILD_DIR="${ROOT}/build/ffmpeg-linux"
DEPS_DIR="${BUILD_DIR}/deps"
SRC_DIR="${BUILD_DIR}/src"
PREFIX="${ROOT}/local_deps/ffmpeg-n8.1.2-linux-gpl-shared"
JOBS="${JOBS:-$(nproc 2>/dev/null || echo 4)}"

FFMPEG_VERSION="8.1.2"
X264_BRANCH="stable"
X265_TAG="3.5"
FDK_AAC_VERSION="2.0.3"
NASM_VERSION="2.16.03"
NV_CODEC_HEADERS_REV="sdk/13.0"

log() { printf '\033[1;34m[build]\033[0m %s\n' "$*"; }
die() { printf '\033[1;31m[error]\033[0m %s\n' "$*" >&2; exit 1; }

need_cmd() {
    command -v "$1" >/dev/null 2>&1 || die "缺少命令: $1"
}

download() {
    local url="$1" dest="$2"
    if [[ -f "$dest" && -s "$dest" ]]; then
        log "已存在，跳过下载: $(basename "$dest")"
        return 0
    fi
    log "下载 $(basename "$dest") ..."
    rm -f "$dest"
    if ! wget -q --show-progress -O "$dest" "$url"; then
        rm -f "$dest"
        curl -fsSL -L -o "$dest" "$url" || die "下载失败: $url"
    fi
    [[ -s "$dest" ]] || die "下载为空: $url"
}

extract_if_needed() {
    local archive="$1" dir="$2"
    if [[ -d "$dir" ]]; then
        return 0
    fi
    log "解压 $(basename "$archive") ..."
    mkdir -p "$SRC_DIR"
    tar -xf "$archive" -C "$SRC_DIR"
}

pkg_ready() {
    pkg-config --exists "$1" 2>/dev/null
}

deps_pkgconfig_path() {
    echo "${DEPS_DIR}/lib/pkgconfig:${DEPS_DIR}/share/pkgconfig:${DEPS_DIR}/usr/lib/x86_64-linux-gnu/pkgconfig:${DEPS_DIR}/usr/lib/pkgconfig"
}

ensure_x265_pc() {
    if pkg_ready "x265"; then
        return 0
    fi
    if [[ ! -f "${DEPS_DIR}/lib/libx265.a" ]]; then
        return 0
    fi
    log "生成 x265.pc ..."
    cat >"${DEPS_DIR}/lib/pkgconfig/x265.pc" <<EOF
prefix=${DEPS_DIR}
exec_prefix=\${prefix}
libdir=\${prefix}/lib
includedir=\${prefix}/include

Name: x265
Description: H.265/HEVC video encoder
Version: ${X265_TAG}
Libs: -L\${libdir} -lx265
Libs.private: -lstdc++ -lm -lrt -lpthread -ldl
Cflags: -I\${includedir}
EOF
}

build_nasm() {
    if command -v nasm >/dev/null 2>&1; then
        log "使用系统 nasm: $(nasm -v | head -1)"
        return 0
    fi
    local ver="$NASM_VERSION"
    local tgz="${BUILD_DIR}/nasm-${ver}.tar.xz"
    download "https://www.nasm.us/pub/nasm/releasebuilds/${ver}/nasm-${ver}.tar.xz" "$tgz"
    extract_if_needed "$tgz" "${SRC_DIR}/nasm-${ver}"
    log "编译 nasm ..."
    (
        cd "${SRC_DIR}/nasm-${ver}"
        ./configure --prefix="${DEPS_DIR}" >/dev/null
        make -j"$JOBS" >/dev/null
        make install >/dev/null
    )
    export PATH="${DEPS_DIR}/bin:${PATH}"
}

build_x264() {
    export PKG_CONFIG_PATH="$(deps_pkgconfig_path):${PKG_CONFIG_PATH:-}"
    if pkg_ready "x264"; then
        log "使用 libx264 ($(pkg-config --modversion x264))"
        return 0
    fi
    local tgz="${BUILD_DIR}/x264-${X264_BRANCH}.tar.bz2"
    download "https://code.videolan.org/videolan/x264/-/archive/${X264_BRANCH}/x264-${X264_BRANCH}.tar.bz2" "$tgz"
    extract_if_needed "$tgz" "${SRC_DIR}/x264-${X264_BRANCH}"
    log "编译 x264 (静态) ..."
    (
        cd "${SRC_DIR}/x264-${X264_BRANCH}"
        ./configure \
            --prefix="${DEPS_DIR}" \
            --enable-static \
            --disable-shared \
            --disable-cli \
            --enable-pic
        make -j"$JOBS"
        make install
    )
}

build_cmake() {
    if command -v cmake >/dev/null 2>&1; then
        log "使用系统 cmake: $(cmake --version | head -1)"
        return 0
    fi
    local ver="3.28.3"
    local tgz="${BUILD_DIR}/cmake-${ver}-linux-x86_64.tar.gz"
    download "https://github.com/Kitware/CMake/releases/download/v${ver}/cmake-${ver}-linux-x86_64.tar.gz" "$tgz"
    log "解压 cmake ..."
    mkdir -p "${DEPS_DIR}/cmake"
    tar -xf "$tgz" -C "${DEPS_DIR}/cmake" --strip-components=1
    export PATH="${DEPS_DIR}/cmake/bin:${PATH}"
}

build_x265() {
    export PKG_CONFIG_PATH="$(deps_pkgconfig_path):${PKG_CONFIG_PATH:-}"
    if pkg_ready "x265"; then
        log "使用 libx265 ($(pkg-config --modversion x265))"
        return 0
    fi
    build_cmake
    local tgz="${BUILD_DIR}/x265_${X265_TAG}.tar.gz"
    download "https://bitbucket.org/multicoreware/x265_git/downloads/x265_${X265_TAG}.tar.gz" "$tgz"
    extract_if_needed "$tgz" "${SRC_DIR}/x265_${X265_TAG}"
    log "编译 x265 (静态) ..."
    (
        cd "${SRC_DIR}/x265_${X265_TAG}/source"
        cmake -S . -B build \
            -DCMAKE_INSTALL_PREFIX="${DEPS_DIR}" \
            -DCMAKE_BUILD_TYPE=Release \
            -DENABLE_SHARED=OFF \
            -DENABLE_CLI=OFF \
            -DENABLE_PIC=ON
        cmake --build build -j"$JOBS"
        cmake --install build
    )
    ensure_x265_pc
}

build_fdk_aac() {
    export PKG_CONFIG_PATH="$(deps_pkgconfig_path):${PKG_CONFIG_PATH:-}"
    if pkg_ready "fdk-aac"; then
        log "使用 fdk-aac ($(pkg-config --modversion fdk-aac))"
        return 0
    fi
    local tgz="${BUILD_DIR}/fdk-aac-${FDK_AAC_VERSION}.tar.gz"
    download "https://sourceforge.net/projects/opencore-amr/files/fdk-aac/fdk-aac-${FDK_AAC_VERSION}.tar.gz/download" "$tgz"
    extract_if_needed "$tgz" "${SRC_DIR}/fdk-aac-${FDK_AAC_VERSION}"
    log "编译 fdk-aac (静态) ..."
    (
        cd "${SRC_DIR}/fdk-aac-${FDK_AAC_VERSION}"
        ./configure \
            --prefix="${DEPS_DIR}" \
            --enable-static \
            --disable-shared \
            --with-pic
        make -j"$JOBS"
        make install
    )
}

fix_deb_pkgconfig() {
    find "${DEPS_DIR}/usr/lib/x86_64-linux-gnu/pkgconfig" -name '*.pc' 2>/dev/null | while read -r pc; do
        sed -i "s|^prefix=/usr|prefix=${DEPS_DIR}/usr|" "$pc"
    done
    find "${DEPS_DIR}/share/pkgconfig" -name '*.pc' 2>/dev/null | while read -r pc; do
        sed -i "s|^prefix=/usr|prefix=${DEPS_DIR}|" "$pc"
        sed -i "s|^prefix=.*xorgproto.*|prefix=${DEPS_DIR}|" "$pc"
    done
    # 共享库构建：移除 dev 包里的非 PIC 静态库，避免链入 .so
    rm -f "${DEPS_DIR}/usr/lib/x86_64-linux-gnu/libx264.a"
    rm -f "${DEPS_DIR}/usr/lib/x86_64-linux-gnu/libx265.a"
    rm -f "${DEPS_DIR}/usr/lib/x86_64-linux-gnu/libxcb.a"
    rm -f "${DEPS_DIR}/usr/lib/x86_64-linux-gnu/libXau.a"
    rm -f "${DEPS_DIR}/usr/lib/x86_64-linux-gnu/libXdmcp.a"
    rm -f "${DEPS_DIR}/usr/lib/x86_64-linux-gnu/libfdk-aac.a" 2>/dev/null || true
    rm -f "${DEPS_DIR}/usr/lib/x86_64-linux-gnu/pkgconfig/fdk-aac.pc" 2>/dev/null || true
}

build_deb_deps() {
    local deb_dir="${BUILD_DIR}/debs"
    mkdir -p "$deb_dir"
    log "下载 Ubuntu 开发包 (.deb) 到 ${deb_dir} ..."
    (
        cd "$deb_dir"
        apt-get download \
            libx11-dev libxcb1-dev libxcb-shm0-dev libxcb-xfixes0-dev libxcb-shape0-dev \
            libxau-dev libxdmcp-dev libxfixes-dev libxext-dev libxshmfence-dev \
            libpthread-stubs0-dev xorg-sgml-doctools xtrans-dev libx11-xcb-dev \
            libva-dev libdrm-dev libnuma-dev \
            libva2 libva-drm2 libdrm2 libnuma1 \
            libx264-163 libx265-199 \
            libx264-dev libx265-dev \
            libxcb1 libxau6 libxdmcp6 \
            libasound2-dev libasound2 \
            libpulse-dev libpulse0 \
            2>/dev/null \
            || die "apt-get download 失败，请检查网络或 apt 源"
        for deb in *.deb; do
            log "解包 ${deb} ..."
            dpkg-deb -x "$deb" "${DEPS_DIR}"
        done
    )
    fix_deb_pkgconfig
    export PKG_CONFIG_PATH="$(deps_pkgconfig_path):${PKG_CONFIG_PATH:-}"
    log "deb 开发包已解包到 ${DEPS_DIR}"
}

build_xorg_minimal() {
    if pkg_ready "xcb" && pkg_ready "x11"; then
        log "使用系统 X11/xcb"
        return 0
    fi
    if command -v apt-get >/dev/null 2>&1 && command -v dpkg-deb >/dev/null 2>&1; then
        build_deb_deps
        return 0
    fi
    die "未找到 X11 开发包，且 apt-get/dpkg-deb 不可用。请安装 libx11-dev libxcb1-dev 等开发包。"
}

fetch_nv_codec_headers() {
    local dir="${SRC_DIR}/nv-codec-headers"
    if [[ -d "$dir" ]]; then
        return 0
    fi
    log "下载 nv-codec-headers ..."
    mkdir -p "$SRC_DIR"
    if command -v git >/dev/null 2>&1; then
        git clone --depth 1 --branch "$NV_CODEC_HEADERS_REV" \
            https://github.com/FFmpeg/nv-codec-headers.git "$dir"
    else
        local tgz="${BUILD_DIR}/nv-codec-headers.tar.gz"
        download "https://github.com/FFmpeg/nv-codec-headers/archive/refs/heads/master.tar.gz" "$tgz"
        tar -xf "$tgz" -C "$SRC_DIR"
        dir="${SRC_DIR}/nv-codec-headers-master"
    fi
    make -C "$dir" install PREFIX="${DEPS_DIR}"
}

build_ffmpeg() {
    local tgz="${BUILD_DIR}/ffmpeg-${FFMPEG_VERSION}.tar.xz"
    download "https://ffmpeg.org/releases/ffmpeg-${FFMPEG_VERSION}.tar.xz" "$tgz"
    extract_if_needed "$tgz" "${SRC_DIR}/ffmpeg-${FFMPEG_VERSION}"

    export PKG_CONFIG_PATH="$(deps_pkgconfig_path):${PKG_CONFIG_PATH:-}"
    export CFLAGS="-I${DEPS_DIR}/usr/include ${CFLAGS:-}"
    export CXXFLAGS="-I${DEPS_DIR}/usr/include ${CXXFLAGS:-}"
    export LDFLAGS="-L${DEPS_DIR}/usr/lib/x86_64-linux-gnu -L${DEPS_DIR}/lib ${LDFLAGS:-}"
    export LD_LIBRARY_PATH="${DEPS_DIR}/usr/lib/x86_64-linux-gnu:${DEPS_DIR}/lib:${LD_LIBRARY_PATH:-}"
    export PATH="${DEPS_DIR}/bin:${DEPS_DIR}/cmake/bin:${PATH}"

    local vaapi_flags=()
    local nvenc_flags=()
    local extra_encoders=()
    local audio_indev_flags=(--enable-indev=xcbgrab)
    local pulse_flags=()
    if pkg_ready "libpulse"; then
        pulse_flags+=(--enable-libpulse)
        audio_indev_flags+=(--enable-indev=pulse)
        log "启用 PulseAudio 音频采集"
    else
        log "未找到 libpulse，跳过 pulse indev"
    fi
    if pkg_ready "alsa"; then
        audio_indev_flags+=(--enable-indev=alsa)
        log "启用 ALSA 音频采集"
    else
        log "未找到 alsa，跳过 alsa indev"
    fi
    if pkg_ready "libva"; then
        vaapi_flags+=(--enable-vaapi --enable-libdrm)
        extra_encoders+=(--enable-encoder=h264_vaapi --enable-encoder=hevc_vaapi)
        log "启用 VAAPI"
    else
        log "未找到 libva，跳过 VAAPI（可 apt install libva-dev libdrm-dev）"
    fi

    if [[ -f "${DEPS_DIR}/include/ffnvcodec/nvEncodeAPI.h" ]]; then
        nvenc_flags+=(--enable-nvenc)
        extra_encoders+=(--enable-encoder=h264_nvenc --enable-encoder=hevc_nvenc)
        log "启用 NVENC"
    else
        log "未找到 nv-codec-headers，跳过 NVENC"
    fi

    log "配置 FFmpeg ..."
    (
        cd "${SRC_DIR}/ffmpeg-${FFMPEG_VERSION}"
        make distclean >/dev/null 2>&1 || true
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
            --enable-avcodec \
            --enable-avformat \
            --enable-avdevice \
            --enable-avutil \
            --enable-swscale \
            --enable-swresample \
            --enable-pic \
            --enable-libx264 \
            --enable-libx265 \
            --enable-libxcb \
            "${audio_indev_flags[@]}" \
            --enable-protocol=file \
            --enable-encoder=libx264 \
            --enable-encoder=libx265 \
            --enable-encoder=aac \
            --enable-decoder=rawvideo \
            --enable-decoder=h264 \
            --enable-decoder=hevc \
            --enable-decoder=aac \
            --enable-decoder=pcm_s16le \
            --enable-decoder=pcm_f32le \
            --enable-muxer=h264 \
            --enable-muxer=hevc \
            --enable-muxer=adts \
            --enable-muxer=mp4 \
            --enable-demuxer=rawvideo \
            --enable-filter=scale \
            --enable-filter=format \
            --extra-cflags="-I${DEPS_DIR}/include -I${DEPS_DIR}/usr/include" \
            --extra-ldflags="-L${DEPS_DIR}/lib -L${DEPS_DIR}/usr/lib/x86_64-linux-gnu -Wl,-rpath,${PREFIX}/lib" \
            "${vaapi_flags[@]}" \
            "${nvenc_flags[@]}" \
            "${pulse_flags[@]}" \
            "${extra_encoders[@]}" \
            || die "FFmpeg configure 失败"
    )

    log "编译 FFmpeg (-j${JOBS}) ..."
    make -C "${SRC_DIR}/ffmpeg-${FFMPEG_VERSION}" -j"$JOBS"
    make -C "${SRC_DIR}/ffmpeg-${FFMPEG_VERSION}" install

    # 保留 ffprobe 便于验证
    make -C "${SRC_DIR}/ffmpeg-${FFMPEG_VERSION}" ffprobe
    install -m755 "${SRC_DIR}/ffmpeg-${FFMPEG_VERSION}/ffprobe" "${PREFIX}/bin/"
}

verify_build() {
    export PKG_CONFIG_PATH="${PREFIX}/lib/pkgconfig"
    export LD_LIBRARY_PATH="${PREFIX}/lib:${LD_LIBRARY_PATH:-}"

    log "验证 pkg-config ..."
    for pc in libavcodec libavformat libavdevice libswscale libswresample libavutil; do
        pkg-config --modversion "$pc" || die "缺少 $pc"
    done

    log "验证编码器 ..."
    "${PREFIX}/bin/ffprobe" -hide_banner -encoders 2>/dev/null | grep -E 'libx264|libx265|aac|h264_vaapi|hevc_vaapi|h264_nvenc|hevc_nvenc' || true

    log "验证采集设备 ..."
    "${PREFIX}/bin/ffprobe" -hide_banner -sources x11grab 2>&1 | head -5 || true
    "${PREFIX}/bin/ffprobe" -hide_banner -sources pulse 2>&1 | head -5 || true
    "${PREFIX}/bin/ffprobe" -hide_banner -sources alsa 2>&1 | head -5 || true

    log "安装路径: ${PREFIX}"
    log "使用前请设置:"
    echo "  export PKG_CONFIG_PATH=${PREFIX}/lib/pkgconfig"
    echo "  export LD_LIBRARY_PATH=${PREFIX}/lib:\$LD_LIBRARY_PATH"
}

main() {
    need_cmd wget
    need_cmd tar
    need_cmd make
    need_cmd gcc
    need_cmd pkg-config
    need_cmd apt-get
    need_cmd dpkg-deb

    mkdir -p "$BUILD_DIR" "$DEPS_DIR" "$SRC_DIR" "$PREFIX/bin"

    log "构建目录: ${BUILD_DIR}"
    log "安装前缀: ${PREFIX}"

    build_nasm
    build_deb_deps
    rm -f "${DEPS_DIR}/lib/pkgconfig/x264.pc" "${DEPS_DIR}/lib/pkgconfig/x265.pc"
    build_x264
    build_x265
    fetch_nv_codec_headers
    build_ffmpeg
    verify_build

    log "完成。"
}

main "$@"
