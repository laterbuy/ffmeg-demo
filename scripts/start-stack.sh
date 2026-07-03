#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

BIND="${BIND:-0.0.0.0:9000}"
STREAM_URL="${STREAM_URL:-http://127.0.0.1:8889/desktop}"
DISPLAY="${DISPLAY:-:0}"
WITH_STREAM="${WITH_STREAM:-}"

echo "Stack: MediaMTX + remote control"
[[ -n "$WITH_STREAM" ]] && echo "Also: FFmpeg desktop RTMP push"
echo "Control page: http://127.0.0.1:9000/"
echo "WebRTC:       http://127.0.0.1:8889/desktop"
echo

EXTRA=()
[[ -n "$WITH_STREAM" ]] && EXTRA+=(--with-stream)

exec cargo run -p ffmpeg-demo -- run \
  --bind "$BIND" \
  --stream-url "$STREAM_URL" \
  --display "$DISPLAY" \
  "${EXTRA[@]}"
