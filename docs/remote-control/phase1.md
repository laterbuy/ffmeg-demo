# 远程反控 · 阶段 1

WebSocket 鼠标/键盘反控，与采集/编码 **完全解耦**，代码位于 crate [`remote-control-server`](../../crates/remote-control-server/)。

| 平台 | 注入方式 |
|------|----------|
| Linux | X11 XTest |
| Windows | SendInput / SetCursorPos（虚拟屏坐标） |

---

## 1. 架构

```text
浏览器 http://host:9000/
  ├─ iframe → MediaMTX WebRTC 视频（8889/desktop）
  └─ WebSocket ws://host:9000/ws → 平台输入注入
```

| 组件 | 目录 / 命令 | 职责 |
|------|-------------|------|
| 视频 | MediaMTX + FFmpeg RTMP | 单向下行，见 [mediamtx WebRTC 播放](../mediamtx/webrtc-playback.md) |
| 反控 | `crates/remote-control-server/` | WebSocket 收 JSON → 鼠标/键盘 |
| 控制页 | `static/remote_control/index.html` | 归一化坐标 + WS 发送 |

---

## 2. 启动步骤（Linux）

```bash
# 终端 1：MediaMTX
bash scripts/start-mediamtx.sh

# 终端 2：桌面推流
DISPLAY=:0 ffmpeg -f x11grab -draw_mouse 1 -framerate 30 -video_size 1366x768 -i :0.0 \
  -c:v libx264 -preset ultrafast -tune zerolatency -pix_fmt yuv420p -g 60 \
  -f flv rtmp://127.0.0.1:1935/desktop

# 终端 3：反控服务（无需 PKG_CONFIG_PATH / FFmpeg）
bash scripts/start-remote-control.sh
```

## 2b. 启动步骤（Windows）

Windows 使用 **`scripts\*.cmd`**（CMD / PowerShell 均可直接运行）。

```cmd
REM 终端 1：MediaMTX（首次需 setup 下载二进制）
scripts\setup-mediamtx-windows.cmd
scripts\start-mediamtx.cmd
```

```powershell
# 终端 2：桌面推流（gfxcapture 输出 d3d11，需 hwdownload 再喂 libx264）
$env:PATH="local_deps\ffmpeg-n8.1.2-win64-gpl-shared-8.1\bin;$env:PATH"
ffmpeg -filter_complex "gfxcapture=monitor_idx=0:max_framerate=30,hwdownload,format=bgra" -c:v libx264 -preset ultrafast -tune zerolatency -pix_fmt yuv420p -g 60 -f flv rtmp://127.0.0.1:1935/desktop
```

若上述硬解路径有问题，可用 CPU 采集（更简单，延迟略高）：

```powershell
ffmpeg -f gdigrab -framerate 30 -draw_mouse 1 -i desktop -c:v libx264 -preset ultrafast -tune zerolatency -pix_fmt yuv420p -g 60 -f flv rtmp://127.0.0.1:1935/desktop
```

```cmd
REM 终端 3：反控服务
scripts\start-remote-control.cmd

REM 浏览器 http://127.0.0.1:9000/
```

局域网访问时可将脚本默认即为 `0.0.0.0:9000`；MediaMTX 需配置 `webrtcAdditionalHosts: ['192.168.x.x']`，并放行防火墙 **9000/TCP**（及 WebRTC **8889/TCP、8189/UDP**）。

---

## 3. WebSocket 协议

坐标均为控制区域 **0.0 ~ 1.0**（相对 `#surface` 元素宽高）。

| type | 字段 | 说明 |
|------|------|------|
| `mousemove` | `x`, `y` | 鼠标移动 |
| `mousedown` | `x`, `y`, `button?` | 按下（button 默认 1=左键） |
| `mouseup` | `x`, `y`, `button?` | 释放 |
| `click` | `x`, `y`, `button?` | 移动 + 按下 + 释放 |
| `keydown` | `code`, `key` | 键盘按下（浏览器 `KeyboardEvent` 字段） |
| `keyup` | `code`, `key` | 键盘释放 |

示例：

```json
{"type":"mousemove","x":0.5,"y":0.5}
{"type":"click","x":0.25,"y":0.8,"button":1}
{"type":"keydown","code":"KeyA","key":"a"}
{"type":"keyup","code":"KeyA","key":"a"}
```

服务端按 X11 根窗口分辨率映射为像素坐标（XTest）。

---

## 4. 命令行参数

```bash
cargo run -p ffmpeg-demo -- remote-control --help
cargo run -p remote-control-server -- --help
```

| 参数 | 默认 | 说明 |
|------|------|------|
| `-b, --bind` | `0.0.0.0:9000` | HTTP + WebSocket 监听（局域网访问用 `http://<本机IP>:9000/`） |
| `-d, --display` | `$DISPLAY` 或 `:0` | X11 注入目标 |
| `-s, --stream-url` | `http://127.0.0.1:8889/desktop` | 控制页 iframe 中的 MediaMTX 地址 |

环境变量（脚本）：`BIND`、`DISPLAY`、`STREAM_URL`。

---

## 5. 编译

```bash
cargo build -p remote-control-server
cargo test -p remote-control-server
```

不链接 `ffmpeg-demo` 主库，无需 FFmpeg 开发包。

---

## 6. 限制（阶段 1）

- 鼠标 + 键盘（移动 / 点击 / 按键）；控制页需**点击画面**获得焦点后键盘才生效
- 无鉴权（仅适合本机或可信内网）
- 坐标映射假设控制区域与桌面同宽高比；多显示器以 X11 根窗口尺寸为准
- 需要 X11 + XTest（非 Wayland 原生）

后续阶段见 [远程反控方案讨论]（键盘、鉴权、DataChannel 等）。

---

## 7. 目录结构

```text
crates/remote-control-server/
├── Cargo.toml
└── src/
    ├── main.rs       # 独立二进制入口
    ├── lib.rs
    ├── run.rs        # 库启动入口
    ├── protocol.rs   # JSON 事件
    ├── inject/       # Linux XTest / Windows SendInput
    └── server.rs     # axum + WebSocket + 静态文件

static/remote_control/
└── index.html        # 控制页
```
