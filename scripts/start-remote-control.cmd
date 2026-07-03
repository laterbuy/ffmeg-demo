@echo off
setlocal EnableDelayedExpansion
cd /d "%~dp0.."

if not defined BIND set "BIND=0.0.0.0:9000"
if not defined STREAM_URL set "STREAM_URL=http://127.0.0.1:8889/desktop"
if not defined MONITOR set "MONITOR=0"

echo Remote control bind: !BIND!
echo Control page: http://127.0.0.1:9000/
echo MediaMTX iframe URL: !STREAM_URL!
echo Monitor index: !MONITOR!
echo.

cargo run -p ffmpeg-demo -- remote-control --bind !BIND! --stream-url !STREAM_URL! --monitor !MONITOR!
exit /b %ERRORLEVEL%
