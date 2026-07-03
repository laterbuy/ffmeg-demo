@echo off
setlocal
cd /d "%~dp0.."

if not exist "local_deps\mediamtx-v1.19.2\mediamtx.exe" (
    echo MediaMTX not found. Run scripts\setup-mediamtx-windows.cmd first.
    exit /b 1
)

echo Config: local_deps\mediamtx-v1.19.2\mediamtx.yml
echo WebRTC/WHIP/WHEP: http://127.0.0.1:8889
echo RTMP ingest:      rtmp://127.0.0.1:1935/desktop
echo HLS playback:     http://127.0.0.1:8888/desktop
echo.

cd local_deps\mediamtx-v1.19.2
mediamtx.exe mediamtx.yml
