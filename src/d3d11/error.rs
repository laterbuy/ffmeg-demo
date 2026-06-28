use std::fmt;

#[derive(Debug)]
pub enum D3d11Error {
    NotHardwareFrame,
    NullTexture,
    NullHwFramesCtx,
    NullDevice,
    NullVideoProcessor,
    Hresult(String),
}

impl fmt::Display for D3d11Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotHardwareFrame => write!(f, "AVFrame 不是 D3D11 硬件帧"),
            Self::NullTexture => write!(f, "D3D11 纹理指针为空"),
            Self::NullHwFramesCtx => write!(f, "hw_frames_ctx 为空"),
            Self::NullDevice => write!(f, "无法从 hw_frames_ctx 获取 D3D11 device"),
            Self::NullVideoProcessor => write!(f, "D3D11 VideoProcessor 创建失败"),
            Self::Hresult(msg) => write!(f, "D3D11 HRESULT: {msg}"),
        }
    }
}

impl std::error::Error for D3d11Error {}
