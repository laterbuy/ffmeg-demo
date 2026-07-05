@echo off
setlocal EnableDelayedExpansion
cd /d "%~dp0.."

set "FFMPEG_BIN=local_deps\ffmpeg-n8.1.2-win64-gpl-shared-8.1\bin"
if exist "%FFMPEG_BIN%" set "PATH=%CD%\%FFMPEG_BIN%;%PATH%"

if not defined BIND set "BIND=0.0.0.0:9000"
if not defined STREAM_URL set "STREAM_URL=http://127.0.0.1:8889/desktop"
if not defined MONITOR set "MONITOR=0"
if not defined WITH_STREAM set "WITH_STREAM="

echo Stack: MediaMTX + remote control
if defined WITH_STREAM echo Also: FFmpeg desktop RTMP push
echo Control page: http://127.0.0.1:9000/
echo WebRTC:       http://127.0.0.1:8889/desktop
echo.

set "EXTRA="
if defined WITH_STREAM set "EXTRA=--with-stream"

cargo run -p ffmpeg-demo -- run --bind !BIND! --stream-url !STREAM_URL! --monitor !MONITOR! !EXTRA!
exit /b %ERRORLEVEL%
