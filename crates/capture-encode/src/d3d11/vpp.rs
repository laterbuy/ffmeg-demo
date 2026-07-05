use std::mem::ManuallyDrop;
use std::ptr::NonNull;

use windows::core::Interface;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, ID3D11VideoContext,
    ID3D11VideoContext1,
    ID3D11VideoDevice, ID3D11VideoProcessor, ID3D11VideoProcessorEnumerator,
    ID3D11VideoProcessorEnumerator1, ID3D11VideoProcessorInputView,
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE,
    D3D11_TEX2D_VPIV, D3D11_TEX2D_VPOV,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
    D3D11_VIDEO_PROCESSOR_CONTENT_DESC, D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC,
    D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0, D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC,
    D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0, D3D11_VIDEO_PROCESSOR_STREAM,
    D3D11_VIDEO_USAGE_PLAYBACK_NORMAL, D3D11_VPIV_DIMENSION_TEXTURE2D,
    D3D11_VPOV_DIMENSION_TEXTURE2D, D3D11_VPOV_DIMENSION_TEXTURE2DARRAY, D3D11_TEX2D_ARRAY_VPOV,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709, DXGI_COLOR_SPACE_TYPE,
    DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P709, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_NV12,
    DXGI_SAMPLE_DESC,
};

use super::device::D3d11Device;
use super::error::D3d11Error;

#[repr(C)]
struct AVD3D11VADeviceContext {
    device: *mut std::ffi::c_void,
    device_context: *mut std::ffi::c_void,
    video_device: *mut std::ffi::c_void,
    video_context: *mut std::ffi::c_void,
    lock: Option<unsafe extern "C" fn(*mut std::ffi::c_void)>,
    unlock: Option<unsafe extern "C" fn(*mut std::ffi::c_void)>,
    lock_ctx: *mut std::ffi::c_void,
}

struct DeviceLock {
    device_ref: *mut ffmpeg_sys_next::AVBufferRef,
}

impl DeviceLock {
    fn new(device_ref: *mut ffmpeg_sys_next::AVBufferRef) -> Self {
        unsafe {
            let dev_ctx = (*device_ref).data as *mut ffmpeg_sys_next::AVHWDeviceContext;
            let hw = (*dev_ctx).hwctx as *mut AVD3D11VADeviceContext;
            if let Some(lock) = (*hw).lock {
                lock((*hw).lock_ctx);
            }
        }
        Self { device_ref }
    }
}

impl Drop for DeviceLock {
    fn drop(&mut self) {
        unsafe {
            let dev_ctx = (*self.device_ref).data as *mut ffmpeg_sys_next::AVHWDeviceContext;
            let hw = (*dev_ctx).hwctx as *mut AVD3D11VADeviceContext;
            if let Some(unlock) = (*hw).unlock {
                unlock((*hw).lock_ctx);
            }
        }
    }
}

/// D3D11 VideoProcessor（对齐 hwcodec NativeDevice::Process / BgraToNv12）。
pub struct D3d11VideoProcessor {
    d3d_context: ManuallyDrop<ID3D11DeviceContext>,
    video_device: ManuallyDrop<ID3D11VideoDevice>,
    video_context: ManuallyDrop<ID3D11VideoContext>,
    video_context1: ManuallyDrop<ID3D11VideoContext1>,
    processor: ID3D11VideoProcessor,
    enumerator: ID3D11VideoProcessorEnumerator,
    width: u32,
    height: u32,
    src_width: u32,
    src_height: u32,
    dst_width: u32,
    dst_height: u32,
    color_space_in: DXGI_COLOR_SPACE_TYPE,
    color_space_out: DXGI_COLOR_SPACE_TYPE,
    pub blt_available: bool,
}

impl D3d11VideoProcessor {
    pub fn new(
        device: &D3d11Device,
        src_width: u32,
        src_height: u32,
        dst_width: u32,
        dst_height: u32,
        framerate: u32,
    ) -> Result<Self, D3d11Error> {
        unsafe {
            let d3d_device = ID3D11Device::from_raw(device.device.as_ptr() as *mut _);
            let d3d_context = ID3D11DeviceContext::from_raw(device.context.as_ptr() as *mut _);

            let video_device: ID3D11VideoDevice = d3d_device
                .cast()
                .map_err(|e| D3d11Error::Hresult(format!("QueryInterface ID3D11VideoDevice: {e}")))?;
            let video_context: ID3D11VideoContext = d3d_context
                .cast()
                .map_err(|e| D3d11Error::Hresult(format!("QueryInterface ID3D11VideoContext: {e}")))?;
            let video_context1: ID3D11VideoContext1 = video_context
                .cast()
                .map_err(|e| D3d11Error::Hresult(format!("QueryInterface ID3D11VideoContext1: {e}")))?;

            let content_desc = make_content_desc(src_width, src_height, dst_width, dst_height, framerate);
            let (enumerator, processor) = create_processor(&video_device, &content_desc)?;

            if src_width != dst_width || src_height != dst_height {
                eprintln!(
                    "[vpp] 缩放 BGRA {src_width}x{src_height} → NV12 {dst_width}x{dst_height}"
                );
            }

            if let Ok(enumerator1) = enumerator.cast::<ID3D11VideoProcessorEnumerator1>() {
                if let Ok(supported) = enumerator1.CheckVideoProcessorFormatConversion(
                    DXGI_FORMAT_B8G8R8A8_UNORM,
                    DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
                    DXGI_FORMAT_NV12,
                    DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P709,
                ) {
                    eprintln!(
                        "[vpp] CheckVideoProcessorFormatConversion BGRA→NV12: {}",
                        if supported.as_bool() { "支持" } else { "不支持" }
                    );
                }
            }

            init_processor_once(&video_context, &processor);

            let blt_available = probe_blt(
                &video_device,
                &video_context,
                &video_context1,
                &d3d_device,
                &content_desc,
                src_width,
                src_height,
                dst_width,
                dst_height,
            );
            if !blt_available {
                eprintln!("[vpp] 同设备 probe Blt 失败，VideoProcessor 可能不可用");
                let small = make_content_desc(640, 480, 640, 480, framerate);
                if probe_blt(
                    &video_device,
                    &video_context,
                    &video_context1,
                    &d3d_device,
                    &small,
                    640,
                    480,
                    640,
                    480,
                ) {
                    eprintln!(
                        "[vpp] 640x480 probe 成功 — 当前 {src_width}x{src_height}→{dst_width}x{dst_height} 可能超出 VPP 限制"
                    );
                }
            }

            std::mem::forget(d3d_device);

            Ok(Self {
                d3d_context: ManuallyDrop::new(d3d_context),
                video_device: ManuallyDrop::new(video_device),
                video_context: ManuallyDrop::new(video_context),
                video_context1: ManuallyDrop::new(video_context1),
                processor,
                enumerator,
                width: dst_width,
                height: dst_height,
                src_width,
                src_height,
                dst_width,
                dst_height,
                color_space_in: DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
                color_space_out: DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P709,
                blt_available,
            })
        }
    }

    /// 对齐 hwcodec `Process`：BGRA → NV12 VideoProcessorBlt。
    pub fn convert_textures(
        &mut self,
        device_ref: *mut ffmpeg_sys_next::AVBufferRef,
        src_texture: NonNull<std::ffi::c_void>,
        src_index: u32,
        dst_texture: NonNull<std::ffi::c_void>,
        dst_index: u32,
    ) -> Result<(), D3d11Error> {
        let _lock = DeviceLock::new(device_ref);
        unsafe {
            let src_ptr = src_texture.as_ptr();
            let dst_ptr = dst_texture.as_ptr();
            let src_tex = ID3D11Texture2D::from_raw_borrowed(&src_ptr)
                .ok_or(D3d11Error::NullTexture)?;
            let dst_tex = ID3D11Texture2D::from_raw_borrowed(&dst_ptr)
                .ok_or(D3d11Error::NullTexture)?;

            validate_texture_size(src_tex, self.src_width, self.src_height, "bgra")?;
            validate_texture_size(dst_tex, self.dst_width, self.dst_height, "nv12")?;

            let mut src_desc = D3D11_TEXTURE2D_DESC::default();
            src_tex.GetDesc(&mut src_desc);

            let src_rect = RECT {
                left: 0,
                top: 0,
                right: self.src_width as i32,
                bottom: self.src_height as i32,
            };
            let dst_rect = RECT {
                left: 0,
                top: 0,
                right: self.dst_width as i32,
                bottom: self.dst_height as i32,
            };

            // 每帧设置颜色空间（hwcodec Process 401-451）
            self.video_context1.VideoProcessorSetStreamColorSpace1(
                &self.processor,
                0,
                self.color_space_in,
            );
            self.video_context1
                .VideoProcessorSetOutputColorSpace1(&self.processor, self.color_space_out);

            self.video_context
                .VideoProcessorSetStreamSourceRect(&self.processor, 0, true, Some(&src_rect));
            self.video_context1
                .VideoProcessorSetStreamDestRect(&self.processor, 0, true, Some(&dst_rect));

            let input_desc = if src_desc.ArraySize > 1 {
                D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                    FourCC: 0,
                    ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                    Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                        Texture2D: D3D11_TEX2D_VPIV {
                            MipSlice: 0,
                            ArraySlice: src_index,
                        },
                    },
                }
            } else {
                let _ = src_index;
                D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                    FourCC: 0,
                    ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                    Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                        Texture2D: D3D11_TEX2D_VPIV {
                            MipSlice: 0,
                            ArraySlice: 0,
                        },
                    },
                }
            };

            let mut input_view = None;
            self.video_device
                .CreateVideoProcessorInputView(
                    src_tex,
                    &self.enumerator,
                    &input_desc,
                    Some(&mut input_view),
                )
                .map_err(|e| D3d11Error::Hresult(format!("CreateVideoProcessorInputView: {e}")))?;
            let input_view = input_view.ok_or(D3d11Error::NullVideoProcessor)?;

            // hwcodec 输出固定 TEXTURE2D；FFmpeg array 池用 ArraySlice 作为输入 index
            let mut dst_desc = D3D11_TEXTURE2D_DESC::default();
            dst_tex.GetDesc(&mut dst_desc);
            let output_desc = if dst_desc.ArraySize > 1 {
                D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                    ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2DARRAY,
                    Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                        Texture2DArray: D3D11_TEX2D_ARRAY_VPOV {
                            MipSlice: 0,
                            FirstArraySlice: dst_index,
                            ArraySize: 1,
                        },
                    },
                }
            } else {
                let _ = dst_index;
                D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                    ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                    Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                        Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 },
                    },
                }
            };

            let mut output_view = None;
            self.video_device
                .CreateVideoProcessorOutputView(
                    dst_tex,
                    &self.enumerator,
                    &output_desc,
                    Some(&mut output_view),
                )
                .map_err(|e| D3d11Error::Hresult(format!("CreateVideoProcessorOutputView: {e}")))?;
            let output_view = output_view.ok_or(D3d11Error::NullVideoProcessor)?;

            let stream = make_winrs_stream(&input_view);

            self.video_context
                .VideoProcessorBlt(
                    &self.processor,
                    &output_view,
                    0,
                    std::slice::from_ref(&stream),
                )
                .map_err(|e| D3d11Error::Hresult(format!("VideoProcessorBlt: {e}")))?;

            self.d3d_context.Flush();

            std::mem::forget(input_view);
            std::mem::forget(output_view);
            Ok(())
        }
    }
}

fn make_content_desc(
    input_width: u32,
    input_height: u32,
    output_width: u32,
    output_height: u32,
    framerate: u32,
) -> D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
    D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
        InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
        InputFrameRate: windows::Win32::Graphics::Dxgi::Common::DXGI_RATIONAL {
            Numerator: framerate,
            Denominator: 1,
        },
        InputWidth: input_width,
        InputHeight: input_height,
        OutputWidth: output_width,
        OutputHeight: output_height,
        OutputFrameRate: windows::Win32::Graphics::Dxgi::Common::DXGI_RATIONAL {
            Numerator: framerate,
            Denominator: 1,
        },
        Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
    }
}

unsafe fn create_processor(
    video_device: &ID3D11VideoDevice,
    content_desc: &D3D11_VIDEO_PROCESSOR_CONTENT_DESC,
) -> Result<(ID3D11VideoProcessorEnumerator, ID3D11VideoProcessor), D3d11Error> {
    unsafe {
        let enumerator = video_device
            .CreateVideoProcessorEnumerator(content_desc)
            .map_err(|e| D3d11Error::Hresult(format!("CreateVideoProcessorEnumerator: {e}")))?;
        let processor = video_device
            .CreateVideoProcessor(&enumerator, 0)
            .map_err(|e| D3d11Error::Hresult(format!("CreateVideoProcessor: {e}")))?;
        Ok((enumerator, processor))
    }
}

unsafe fn init_processor_once(video_context: &ID3D11VideoContext, processor: &ID3D11VideoProcessor) {
    unsafe {
        let _ = video_context.VideoProcessorSetStreamAutoProcessingMode(processor, 0, false);
        let _ = video_context.VideoProcessorSetStreamFrameFormat(
            processor,
            0,
            D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
        );
    }
}

unsafe fn validate_texture_size(
    tex: &ID3D11Texture2D,
    width: u32,
    height: u32,
    name: &str,
) -> Result<(), D3d11Error> {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    unsafe {
        tex.GetDesc(&mut desc);
    }
    if desc.Width < width || desc.Height < height {
        return Err(D3d11Error::Hresult(format!(
            "{name} texture {w}x{h} smaller than {width}x{height}",
            w = desc.Width,
            h = desc.Height
        )));
    }
    Ok(())
}

fn make_winrs_stream(
    input_view: &ID3D11VideoProcessorInputView,
) -> D3D11_VIDEO_PROCESSOR_STREAM {
    D3D11_VIDEO_PROCESSOR_STREAM {
        Enable: true.into(),
        pInputSurface: ManuallyDrop::new(Some(input_view.clone())),
        ..Default::default()
    }
}

fn probe_blt(
    video_device: &ID3D11VideoDevice,
    video_context: &ID3D11VideoContext,
    video_context1: &ID3D11VideoContext1,
    d3d_device: &ID3D11Device,
    content_desc: &D3D11_VIDEO_PROCESSOR_CONTENT_DESC,
    src_width: u32,
    src_height: u32,
    dst_width: u32,
    dst_height: u32,
) -> bool {
    unsafe {
        let Ok((enumerator, processor)) = create_processor(video_device, content_desc) else {
            return false;
        };
        init_processor_once(video_context, &processor);

        let Ok(bgra) = create_probe_bgra(d3d_device, src_width, src_height) else {
            return false;
        };
        let Ok(nv12) = create_probe_nv12(d3d_device, dst_width, dst_height) else {
            return false;
        };

        let src_rect = RECT {
            left: 0,
            top: 0,
            right: src_width as i32,
            bottom: src_height as i32,
        };
        let dst_rect = RECT {
            left: 0,
            top: 0,
            right: dst_width as i32,
            bottom: dst_height as i32,
        };
        video_context1.VideoProcessorSetStreamColorSpace1(
            &processor,
            0,
            DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
        );
        video_context1.VideoProcessorSetOutputColorSpace1(
            &processor,
            DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P709,
        );
        video_context.VideoProcessorSetStreamSourceRect(&processor, 0, true, Some(&src_rect));
        video_context1.VideoProcessorSetStreamDestRect(&processor, 0, true, Some(&dst_rect));

        let input_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
            FourCC: 0,
            ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_VPIV {
                    MipSlice: 0,
                    ArraySlice: 0,
                },
            },
        };
        let mut input_view = None;
        if video_device
            .CreateVideoProcessorInputView(&bgra, &enumerator, &input_desc, Some(&mut input_view))
            .is_err()
        {
            return false;
        }
        let input_view = match input_view {
            Some(v) => v,
            None => return false,
        };

        let output_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
            ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 },
            },
        };
        let mut output_view = None;
        if video_device
            .CreateVideoProcessorOutputView(&nv12, &enumerator, &output_desc, Some(&mut output_view))
            .is_err()
        {
            return false;
        }
        let output_view = match output_view {
            Some(v) => v,
            None => return false,
        };

        let stream = make_winrs_stream(&input_view);

        let ok = video_context
            .VideoProcessorBlt(&processor, &output_view, 0, std::slice::from_ref(&stream))
            .is_ok();
        eprintln!(
            "[vpp] 同设备 probe Blt {src_width}x{src_height}→{dst_width}x{dst_height}: {}",
            if ok { "成功" } else { "失败" }
        );
        ok
    }
}

fn create_probe_bgra(device: &ID3D11Device, width: u32, height: u32) -> Result<ID3D11Texture2D, D3d11Error> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_RENDER_TARGET).0 as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let mut texture = None;
    unsafe {
        device
            .CreateTexture2D(&desc, None, Some(&mut texture))
            .map_err(|e| D3d11Error::Hresult(format!("probe BGRA: {e}")))?;
    }
    texture.ok_or(D3d11Error::NullTexture)
}

fn create_probe_nv12(device: &ID3D11Device, width: u32, height: u32) -> Result<ID3D11Texture2D, D3d11Error> {
    if width % 2 != 0 || height % 2 != 0 {
        return Err(D3d11Error::Hresult(format!("probe NV12 需偶数尺寸: {width}x{height}")));
    }
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_NV12,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_RENDER_TARGET).0 as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let mut texture = None;
    unsafe {
        device
            .CreateTexture2D(&desc, None, Some(&mut texture))
            .map_err(|e| D3d11Error::Hresult(format!("probe NV12: {e}")))?;
    }
    texture.ok_or(D3d11Error::NullTexture)
}
