@echo off
setlocal
cd /d "%~dp0.."
cargo run -p ffmpeg-demo -- mediamtx setup %*
exit /b %ERRORLEVEL%
