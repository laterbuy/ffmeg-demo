@echo off
setlocal
cd /d "%~dp0.."
powershell -NoProfile -ExecutionPolicy Bypass -Command ^
  "$ErrorActionPreference='Stop';" ^
  "$Root=(Get-Location).Path;" ^
  "$Version='v1.19.2';" ^
  "$DestDir=Join-Path $Root 'local_deps\mediamtx-v1.19.2';" ^
  "$ZipUrl='https://github.com/bluenviron/mediamtx/releases/download/' + $Version + '/mediamtx_' + $Version + '_windows_amd64.zip';" ^
  "$ZipPath=Join-Path $env:TEMP ('mediamtx_' + $Version + '_windows_amd64.zip');" ^
  "New-Item -ItemType Directory -Force -Path $DestDir | Out-Null;" ^
  "Write-Host ('Downloading MediaMTX ' + $Version + ' ...');" ^
  "Invoke-WebRequest -Uri $ZipUrl -OutFile $ZipPath -UseBasicParsing;" ^
  "Write-Host ('Extracting to ' + $DestDir + ' ...');" ^
  "Expand-Archive -Path $ZipPath -DestinationPath $DestDir -Force;" ^
  "$Exe=Join-Path $DestDir 'mediamtx.exe';" ^
  "if (-not (Test-Path $Exe)) { Write-Error 'mediamtx.exe not found in archive' };" ^
  "Write-Host ('Done: ' + $Exe);" ^
  "Write-Host 'Next: scripts\start-mediamtx.cmd'"
exit /b %ERRORLEVEL%
