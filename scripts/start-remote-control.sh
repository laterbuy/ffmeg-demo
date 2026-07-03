#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

BIND="${BIND:-0.0.0.0:9000}"
DISPLAY="${DISPLAY:-:0}"
STREAM_URL="${STREAM_URL:-http://127.0.0.1:8889/desktop}"

echo "反控服务监听: ${BIND}"
echo "控制页: http://127.0.0.1:9000/"
echo "MediaMTX 播放页（iframe）: ${STREAM_URL}"

exec cargo run -p ffmpeg-demo -- remote-control \
  --bind "$BIND" \
  --display "$DISPLAY" \
  --stream-url "$STREAM_URL"
