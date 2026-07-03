# MediaMTX WebRTC 浏览器播放指南

本文档说明如何通过 **Web 端** 播放本仓库推送到 MediaMTX 的桌面流。网关 crate：[`mediamtx-service`](../../crates/mediamtx-service/)；二进制位于 [`local_deps/mediamtx-v1.19.2/`](../../local_deps/mediamtx-v1.19.2/)。

```bash
cargo run -p ffmpeg-demo -- mediamtx setup   # Windows 首次
cargo run -p ffmpeg-demo -- mediamtx start
```

或使用脚本：`scripts/start-mediamtx.sh` / `scripts/start-mediamtx.cmd`

---

## 1. 前置条件

### 1.1 启动 MediaMTX

```bash
# Linux
bash scripts/start-mediamtx.sh
```

```cmd
REM Windows（首次先 setup 下载 mediamtx.exe）
scripts\setup-mediamtx-windows.cmd
scripts\start-mediamtx.cmd
```

默认监听：

| 协议 | 地址 | 说明 |
|------|------|------|
| WebRTC / WHIP / WHEP | `http://<host>:8889` | 低延迟播放（本文重点） |
| RTMP 推流 | `rtmp://<host>:1935/<path>` | FFmpeg / OBS 推流入口 |
| HLS | `http://<host>:8888/<path>` | 延迟较高，兼容性好 |
| RTSP | `rtsp://<host>:8554/<path>` | 其他客户端 |

### 1.2 推流到 MediaMTX

示例：X11 桌面 → RTMP → path 名为 `desktop`：

```bash
DISPLAY=:0 ffmpeg \
  -f x11grab -draw_mouse 1 -framerate 30 -video_size 1366x768 -i :0.0 \
  -c:v libx264 -preset ultrafast -tune zerolatency -pix_fmt yuv420p -g 60 \
  -f flv rtmp://127.0.0.1:1935/desktop
```

path 名（上例为 `desktop`）必须与播放 URL 中的路径一致。

### 1.3 局域网访问

若浏览器在其他设备上访问（非本机 `127.0.0.1`），需在 [`local_deps/mediamtx-v1.19.2/mediamtx.yml`](../local_deps/mediamtx-v1.19.2/mediamtx.yml) 中声明服务器 IP，并重启 MediaMTX：

```yaml
webrtcAdditionalHosts: ['192.168.2.195']   # 改成你的机器 IP
```

---

## 2. URL 说明（易混淆）

以下假设 path 为 `desktop`，服务器 IP 为 `192.168.2.195`。

| URL | 协议 | 能否在地址栏直接打开 | 用途 |
|-----|------|---------------------|------|
| `http://192.168.2.195:8889/desktop` | **WebRTC** | ✅ 可以 | 浏览器内置 WebRTC 播放页 |
| `http://192.168.2.195:8889/desktop/whep` | **WHEP API** | ❌ 不可以 | JS / OBS / GStreamer 用 `POST` 拉流 |
| `http://192.168.2.195:8888/desktop` | **HLS** | ✅ 可以 | 延迟更高，兼容性更好 |

在地址栏打开 `/whep` 会返回：

```json
{"status":"error","error":"method not allowed"}
```

这是正常现象：WHEP 要求 **HTTP POST + SDP**，浏览器地址栏只会发 **GET**。

---

## 3. Web 端三种用法

### 3.1 方式一：直接打开（最简单，就是 WebRTC）

浏览器访问：

```text
http://192.168.2.195:8889/desktop
```

MediaMTX 自带 WebRTC 播放页，自动完成 WHEP 信令与 `<video>` 渲染，无需额外代码。

**适用**：本机或局域网快速验证、临时观看。

---

### 3.2 方式二：iframe 嵌入（嵌入现有网站）

在任意 HTML 页面中：

```html
<iframe
  src="http://192.168.2.195:8889/desktop?autoplay=true&muted=false"
  width="960"
  height="540"
  allow="autoplay; fullscreen"
  scrolling="no">
</iframe>
```

可选 query 参数（追加到 URL 后）：

| 参数 | 类型 | 默认 | 说明 |
|------|------|------|------|
| `controls` | boolean | `true` | 是否显示播放控件 |
| `muted` | boolean | `true` | 是否静音启动（浏览器 autoplay 策略通常要求静音） |
| `autoplay` | boolean | `true` | 是否自动播放 |
| `playsInline` | boolean | `true` | 移动端内联播放 |
| `disablepictureinpicture` | boolean | `false` | 是否禁用画中画 |

**局限**（官方说明）：

- 无法从父页面传入用户名 / 密码 / token（需用户在 iframe 内输入）
- 无法直接访问内部 `<video>` 元素做二次处理

**适用**：管理后台、监控大屏等「嵌一块直播画面」的场景。

---

### 3.3 方式三：JavaScript + WHEP（完全自控的 WebRTC）

在自定义页面中，通过 MediaMTX 提供的 `reader.js` 调用 WHEP API，将 WebRTC 轨道绑定到自己的 `<video>`。

#### 3.3.1 获取 reader.js

从 [MediaMTX 仓库](https://github.com/bluenviron/mediamtx) 获取 WebRTC reader 脚本（文件名一般为 `reader.js`），与你的 HTML 放在同一静态目录，或通过打包工具引入。

#### 3.3.2 最小 HTML 示例

保存为 `desktop-webrtc.html`，与 `reader.js` 同目录：

```html
<!DOCTYPE html>
<html lang="zh-CN">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>桌面 WebRTC 播放</title>
  <style>
    body { font-family: sans-serif; margin: 1rem; background: #111; color: #eee; }
    video { width: 100%; max-width: 960px; background: #000; }
    .err { color: #f66; }
  </style>
</head>
<body>
  <h1>桌面流（WebRTC / WHEP）</h1>
  <video id="video" controls autoplay muted playsinline></video>
  <p id="status">连接中…</p>

  <script src="./reader.js"></script>
  <script>
    const WHEP_URL = "http://192.168.2.195:8889/desktop/whep";
    let reader = null;

    window.addEventListener("load", () => {
      reader = new MediaMTXWebRTCReader({
        url: WHEP_URL,
        user: "",
        pass: "",
        token: "",
        onError: (err) => {
          document.getElementById("status").textContent = "错误: " + err;
          document.getElementById("status").className = "err";
        },
        onTrack: (evt) => {
          document.getElementById("video").srcObject = evt.streams[0];
          document.getElementById("status").textContent = "已连接";
        },
      });
    });

    window.addEventListener("beforeunload", () => reader?.close());
  </script>
</body>
</html>
```

将 `WHEP_URL` 中的 IP 与 path 改成你的环境。

#### 3.3.3 信令流程（理解用）

```text
浏览器 JS                    MediaMTX :8889              推流端
    |                              |                      |
    |  POST /desktop/whep (SDP)    |                      |
    |----------------------------->|                      |
    |  200 + SDP Answer            |  RTMP desktop        |
    |<-----------------------------|<---------------------|
    |  ICE / DTLS / SRTP (WebRTC)  |                      |
    |<=============================|                      |
    |  视频轨 → <video>            |                      |
```

**适用**：需要自定义 UI、叠加 OSD、多路切换、或与业务鉴权集成的场景。

官方文档：[Web browsers | MediaMTX](https://mediamtx.org/docs/read/web-browsers)

---

## 4. 三种方式对比

| | 方式一：直接打开 | 方式二：iframe | 方式三：JS + WHEP |
|--|------------------|----------------|-------------------|
| 实现成本 | 最低 | 低 | 中 |
| 是否 WebRTC | ✅ | ✅ | ✅ |
| 自定义 UI | ❌ | ❌ | ✅ |
| 嵌入外站 | 跳转 | ✅ | ✅ |
| 访问 video 元素 | ❌ | ❌ | ✅ |

---

## 5. 常见问题

### 5.1 打开 `/whep` 报 method not allowed

改用 `http://<host>:8889/desktop`，或在 JS 里对 `/whep` 发 POST（见方式三）。

### 5.2 本机能看，其他设备黑屏 / 连不上

1. 确认 `webrtcAdditionalHosts` 已配置本机局域网 IP  
2. 确认防火墙放行 **8889/TCP** 与 **8189/UDP**（ICE，见 `mediamtx.yml` 中 `webrtcLocalUDPAddress`）  
3. 跨网段或对称 NAT 可能需要部署 TURN

### 5.3 有画面但延迟高

- WebRTC（8889）通常低于 HLS（8888）  
- 推流端减小 GOP（如 `-g 30`）、使用 `ultrafast` / `zerolatency`

### 5.4 推流正常但播放页提示 no stream

1. 确认 FFmpeg 推流未退出  
2. 确认 path 一致：推 `rtmp://.../1935/desktop` → 播 `.../8889/desktop`  
3. 查看 MediaMTX 终端是否有 `[RTMP]` 连接日志

---

## 6. 一键验证清单

**Linux**

```bash
# 终端 1
bash scripts/start-mediamtx.sh

# 终端 2
DISPLAY=:0 ffmpeg -f x11grab -draw_mouse 1 -framerate 30 -video_size 1366x768 -i :0.0 \
  -c:v libx264 -preset ultrafast -tune zerolatency -pix_fmt yuv420p -g 60 \
  -f flv rtmp://127.0.0.1:1935/desktop

# 浏览器
# http://127.0.0.1:8889/desktop
# 或局域网：http://192.168.2.195:8889/desktop
```

**Windows**

```cmd
REM 终端 1（首次需 setup）
scripts\setup-mediamtx-windows.cmd
scripts\start-mediamtx.cmd
```

```powershell
# 终端 2
$env:PATH="local_deps\ffmpeg-n8.1.2-win64-gpl-shared-8.1\bin;$env:PATH"
ffmpeg -filter_complex "gfxcapture=monitor_idx=0:max_framerate=30,hwdownload,format=bgra" -c:v libx264 -preset ultrafast -tune zerolatency -pix_fmt yuv420p -g 60 -f flv rtmp://127.0.0.1:1935/desktop
```

浏览器：`http://127.0.0.1:8889/desktop`

---

## 7. 参考链接

- [MediaMTX — WebRTC clients](https://mediamtx.org/docs/read/webrtc)
- [MediaMTX — Web browsers](https://mediamtx.org/docs/read/web-browsers)
- [MediaMTX Releases](https://github.com/bluenviron/mediamtx/releases)
