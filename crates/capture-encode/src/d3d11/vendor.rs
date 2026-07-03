/// PCI 厂商 ID（DXGI_ADAPTER_DESC.VendorId）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuVendor {
    Amd,
    Nvidia,
    Intel,
    Unknown(u32),
}

impl GpuVendor {
    pub fn from_vendor_id(vendor_id: u32) -> Self {
        match vendor_id {
            0x1002 => Self::Amd,
            0x10DE => Self::Nvidia,
            0x8086 => Self::Intel,
            id => Self::Unknown(id),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Amd => "AMD",
            Self::Nvidia => "NVIDIA",
            Self::Intel => "Intel",
            Self::Unknown(_) => "Unknown",
        }
    }

    /// 与 d3d11/NV12 零拷贝兼容的 H.264 硬编，按优先级排列。
    pub fn h264_encoder_candidates(self) -> &'static [&'static str] {
        match self {
            Self::Amd => &["h264_amf"],
            Self::Nvidia => &["h264_nvenc"],
            Self::Intel => &["h264_mf"],
            Self::Unknown(_) => &[],
        }
    }
}

/// 全部 d3d11 硬编候选（兜底顺序）。
pub const ALL_H264_ENCODERS: &[&str] = &["h264_amf", "h264_nvenc", "h264_mf"];
