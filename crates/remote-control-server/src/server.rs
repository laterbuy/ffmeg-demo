//! WebSocket 控制服务 + 静态控制页。

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::Router;
use futures_util::{SinkExt, StreamExt};
use axum::http::header::{CACHE_CONTROL, HeaderValue};
use tower_http::cors::CorsLayer;
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::services::ServeDir;

use crate::inject::PlatformInjector;
use crate::protocol::InputEvent;

#[derive(Clone)]
pub struct ServerConfig {
    /// Linux X11 DISPLAY；Windows 可忽略。
    pub display: String,
    /// Windows：与 gfxcapture `monitor_idx` 一致（默认 0）。
    #[cfg(windows)]
    pub monitor_index: u32,
    pub static_dir: PathBuf,
    pub mediamtx_stream_url: String,
}

pub struct ControlServer {
    config: ServerConfig,
}

impl ControlServer {
    pub fn new(config: ServerConfig) -> Self {
        Self { config }
    }

    pub async fn run(self, addr: SocketAddr) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let injector = {
            #[cfg(unix)]
            let inj = PlatformInjector::open(&self.config.display)?;
            #[cfg(windows)]
            let inj = PlatformInjector::open(self.config.monitor_index)?;
            Arc::new(Mutex::new(inj))
        };
        let (capture_width, capture_height) = {
            let inj = injector.lock().unwrap();
            inj.screen_size()
        };
        {
            let inj = injector.lock().unwrap();
            let (w, h) = inj.screen_size();
            #[cfg(unix)]
            eprintln!("[remote_control] DISPLAY={} 屏幕 {}x{}", self.config.display, w, h);
            #[cfg(windows)]
            eprintln!("[remote_control] 采集区域 {}x{}", w, h);
        }

        let app_state = AppState {
            injector,
            mediamtx_stream_url: self.config.mediamtx_stream_url.clone(),
            capture_width,
            capture_height,
        };

        let static_dir = self.config.static_dir.clone();
        let app = Router::new()
            .route("/ws", get(ws_handler))
            .route("/config.json", get(config_handler))
            .route("/stream-ready", get(stream_ready_handler))
            .route("/mediamtx-diag", get(mediamtx_diag_handler))
            .nest_service("/", ServeDir::new(static_dir))
            .layer(SetResponseHeaderLayer::overriding(
                CACHE_CONTROL,
                HeaderValue::from_static("no-cache, no-store, must-revalidate"),
            ))
            .layer(CorsLayer::permissive())
            .with_state(app_state);

        eprintln!("[remote_control] 控制页 http://{addr}/");
        eprintln!("[remote_control] WebSocket ws://{addr}/ws");

        let listener = tokio::net::TcpListener::bind(addr).await?;
        axum::serve(listener, app).await?;
        Ok(())
    }
}

#[derive(Clone)]
struct AppState {
    injector: Arc<Mutex<PlatformInjector>>,
    mediamtx_stream_url: String,
    capture_width: u32,
    capture_height: u32,
}

async fn config_handler(State(state): State<AppState>) -> impl IntoResponse {
    axum::Json(serde_json::json!({
        "streamUrl": state.mediamtx_stream_url,
        "captureWidth": state.capture_width,
        "captureHeight": state.capture_height,
    }))
}

async fn stream_ready_handler() -> impl IntoResponse {
    let ready = mediamtx_service::path_playable("desktop").unwrap_or(false);
    axum::Json(serde_json::json!({ "ready": ready }))
}

async fn mediamtx_diag_handler() -> impl IntoResponse {
    match mediamtx_service::stream_diag("desktop") {
        Ok(v) => axum::Json(v).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            axum::Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

async fn ws_handler(ws: WebSocketUpgrade, State(state): State<AppState>) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_socket(socket, state))
}

async fn handle_socket(socket: WebSocket, state: AppState) {
    let (mut sender, mut receiver) = socket.split();

    while let Some(msg) = receiver.next().await {
        let msg = match msg {
            Ok(m) => m,
            Err(e) => {
                eprintln!("[remote_control] ws recv error: {e}");
                break;
            }
        };

        let text = match msg {
            Message::Text(t) => t,
            Message::Close(_) => break,
            _ => continue,
        };

        let event = match InputEvent::parse_json(&text) {
            Ok(ev) => ev,
            Err(e) => {
                let _ = sender
                    .send(Message::Text(format!(r#"{{"ok":false,"error":"{e}"}}"#)))
                    .await;
                continue;
            }
        };

        let result = {
            let mut inj = match state.injector.lock() {
                Ok(g) => g,
                Err(_) => break,
            };
            dispatch_event(&mut inj, event)
        };

        if let Err(e) = result {
            eprintln!("[remote_control] inject error: {e}");
            let _ = sender
                .send(Message::Text(format!(r#"{{"ok":false,"error":"{e}"}}"#)))
                .await;
        }
    }
}

fn dispatch_event(
    inj: &mut PlatformInjector,
    event: InputEvent,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    match event {
        InputEvent::MouseMove { x, y } => inj.mouse_move_norm(x, y),
        InputEvent::MouseDown { x, y, button } => inj.mouse_down_norm(x, y, button),
        InputEvent::MouseUp { x, y, button } => inj.mouse_up_norm(x, y, button),
        InputEvent::Click { x, y, button } => inj.click_norm(x, y, button),
        InputEvent::KeyDown { code, key } => inj.key_down(&code, &key),
        InputEvent::KeyUp { code, key } => inj.key_up(&code, &key),
    }
}
