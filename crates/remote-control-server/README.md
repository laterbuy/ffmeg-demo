# remote-control-server

WebSocket 鼠标/键盘远程反控，与采集/编码 **完全解耦**。

| 平台 | 注入 |
|------|------|
| Linux | X11 XTest |
| Windows | SendInput / SetCursorPos |

控制页静态文件：`static/remote_control/index.html`

## CLI

```bash
cargo run -p ffmpeg-demo -- remote-control
cargo run -p ffmpeg-demo -- remote-control --monitor 0
```

或独立 crate：

```bash
cargo run -p remote-control-server
```

## 文档

- [阶段 1 设计与协议](../../docs/remote-control/phase1.md)
