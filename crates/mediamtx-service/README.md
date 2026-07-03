# mediamtx-service

MediaMTX 流媒体网关的 Rust 封装：路径解析、Windows 安装与进程启动。

二进制位于 `local_deps/mediamtx-v1.19.2/`（不入库）。

## CLI

```bash
cargo run -p ffmpeg-demo -- mediamtx setup    # Windows 首次下载
cargo run -p ffmpeg-demo -- mediamtx start
```

或独立 crate：

```bash
cargo run -p mediamtx-service -- setup
cargo run -p mediamtx-service -- start
```

## 文档

- [WebRTC 浏览器播放指南](../../docs/mediamtx/webrtc-playback.md)

## 默认端口

| 协议 | 地址 |
|------|------|
| WebRTC | http://127.0.0.1:8889 |
| RTMP | rtmp://127.0.0.1:1935/\<path\> |
| HLS | http://127.0.0.1:8888/\<path\> |
