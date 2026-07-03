# 文档索引

本仓库由三个独立 crate 组成，各模块文档如下。

| 模块 | Crate | 文档 |
|------|-------|------|
| 采集 / 编码 | [`capture-encode`](../crates/capture-encode/) | [capture-encode/](capture-encode/) |
| 流媒体网关 | [`mediamtx-service`](../crates/mediamtx-service/) | [mediamtx/](mediamtx/) |
| 远程反控 | [`remote-control-server`](../crates/remote-control-server/) | [remote-control/](remote-control/) |

统一入口：根目录 `ffmpeg-demo` 二进制（`crates/app`）。

```bash
cargo run -p ffmpeg-demo -- --help
```

架构图：[ffmpeg-demo-architecture.drawio](ffmpeg-demo-architecture.drawio)
