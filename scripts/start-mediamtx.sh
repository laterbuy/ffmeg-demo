#!/usr/bin/env bash
# 启动本仓库自带的 MediaMTX（WHIP/WHEP/RTMP/WebRTC 网关）
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
MTX_DIR="${ROOT}/local_deps/mediamtx-v1.19.2"
CFG="${MTX_DIR}/mediamtx.yml"
BIN="${MTX_DIR}/mediamtx"

[[ -x "$BIN" ]] || {
    echo "未找到 MediaMTX，请先下载到 ${MTX_DIR}" >&2
    echo "  Linux:   https://github.com/bluenviron/mediamtx/releases/download/v1.19.2/mediamtx_v1.19.2_linux_amd64.tar.gz" >&2
    echo "  Windows: scripts\setup-mediamtx-windows.cmd" >&2
    exit 1
}

echo "MediaMTX 配置: ${CFG}"
echo "WebRTC/WHIP/WHEP: http://127.0.0.1:8889"
echo "RTMP 推流:        rtmp://127.0.0.1:1935/<path>"
echo "HLS 播放:         http://127.0.0.1:8888/<path>"
echo ""
exec "$BIN" "$CFG"
