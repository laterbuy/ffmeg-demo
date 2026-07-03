@echo off
setlocal
cd /d "%~dp0.."
cargo run -p ffmpeg-demo -- mediamtx start %*
exit /b %ERRORLEVEL%
