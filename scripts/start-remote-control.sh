#!/usr/bin/env bash
# 启动远程反控 WebSocket 服务（独立 crate，不依赖 FFmpeg）
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

BIND="${BIND:-0.0.0.0:9000}"
DISPLAY="${DISPLAY:-:0}"
STREAM_URL="${STREAM_URL:-http://127.0.0.1:8889/desktop}"

echo "反控服务监听: ${BIND}"
echo "控制页: http://<本机IP>:9000/  （本机 IP 示例: $(hostname -I 2>/dev/null | awk '{print $1}')）"
echo "MediaMTX 播放页（iframe）: ${STREAM_URL}"

exec cargo run --manifest-path remote-control-server/Cargo.toml -- \
  --bind "$BIND" \
  --display "$DISPLAY" \
  --stream-url "$STREAM_URL"
