use std::ffi::CString;
use std::mem::ManuallyDrop;
use std::ptr::NonNull;

use windows::core::{Interface, PCSTR};
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::{
    D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST, D3D11_SRV_DIMENSION_TEXTURE2D,
};
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Buffer, ID3D11Device, ID3D11DeviceContext, ID3D11InputLayout,
    ID3D11PixelShader, ID3D11RenderTargetView, ID3D11SamplerState,
    ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
    D3D11_BIND_VERTEX_BUFFER, D3D11_BUFFER_DESC, D3D11_INPUT_ELEMENT_DESC,
    D3D11_INPUT_PER_VERTEX_DATA, D3D11_RENDER_TARGET_VIEW_DESC,
    D3D11_RTV_DIMENSION_TEXTURE2D, D3D11_RTV_DIMENSION_TEXTURE2DARRAY,
    D3D11_SAMPLER_DESC, D3D11_SUBRESOURCE_DATA, D3D11_TEX2D_ARRAY_RTV,
    D3D11_TEX2D_RTV, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    D3D11_VIEWPORT,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R32G32_FLOAT,
    DXGI_FORMAT_R32G32B32_FLOAT, DXGI_FORMAT_R8G8_UNORM, DXGI_FORMAT_R8_UNORM,
};

use super::device::D3d11Device;
use super::error::D3d11Error;
use super::shared_bgra::SharedBgraBridge;

const NUM_VERTICES: u32 = 6;

#[repr(C)]
#[derive(Clone, Copy)]
struct Vertex {
    pos: [f32; 3],
    tex: [f32; 2],
}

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

const VS_SRC: &str = r#"
struct VSIn { float3 pos : POSITION; float2 tex : TEXCOORD0; };
struct VSOut { float4 pos : SV_POSITION; float2 tex : TEXCOORD0; };
VSOut main(VSIn i) {
    VSOut o;
    o.pos = float4(i.pos, 1.0);
    o.tex = i.tex;
    return o;
}
"#;

/// BT.709 full range，桌面采集 Y 平面。
const PS_Y_SRC: &str = r#"
Texture2D tex0 : register(t0);
SamplerState samp0 : register(s0);
float4 main(float4 pos : SV_POSITION, float2 uv : TEXCOORD0) : SV_Target {
    float4 c = tex0.Sample(samp0, uv);
    float y = 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
    return float4(y, 0, 0, 1);
}
"#;

/// BT.709 full range，2x2 均值下采样 UV。
const PS_UV_SRC: &str = r#"
Texture2D tex0 : register(t0);
float4 main(float4 pos : SV_POSITION, float2 uv : TEXCOORD0) : SV_Target {
    uint2 p = uint2(pos.xy) * 2;
    float4 c00 = tex0.Load(int3(p.x, p.y, 0));
    float4 c10 = tex0.Load(int3(p.x + 1, p.y, 0));
    float4 c01 = tex0.Load(int3(p.x, p.y + 1, 0));
    float4 c11 = tex0.Load(int3(p.x + 1, p.y + 1, 0));
    float r = (c00.r + c10.r + c01.r + c11.r) * 0.25;
    float g = (c00.g + c10.g + c01.g + c11.g) * 0.25;
    float b = (c00.b + c10.b + c01.b + c11.b) * 0.25;
    float u = -0.1146 * r - 0.3854 * g + 0.5 * b + 0.5;
    float v =  0.5 * r - 0.4542 * g - 0.0458 * b + 0.5;
    return float4(u, v, 0, 1);
}
"#;

/// 全屏三角形列表 BGRA→NV12（双 pass：Y + UV RTV）。
pub struct D3d11ShaderBgraToNv12 {
    device_ptr: NonNull<std::ffi::c_void>,
    context: ManuallyDrop<ID3D11DeviceContext>,
    vs: ID3D11VertexShader,
    ps_y: ID3D11PixelShader,
    ps_uv: ID3D11PixelShader,
    input_layout: ID3D11InputLayout,
    vertex_buffer: ID3D11Buffer,
    sampler: ID3D11SamplerState,
    bgra_srv: ID3D11ShaderResourceView,
    width: u32,
    height: u32,
}

impl D3d11ShaderBgraToNv12 {
    pub fn new(
        device: &D3d11Device,
        bridge: &SharedBgraBridge,
        width: u32,
        height: u32,
    ) -> Result<Self, D3d11Error> {
        unsafe {
            let d3d_device = ID3D11Device::from_raw(device.device.as_ptr() as *mut _);
            let d3d_context = ID3D11DeviceContext::from_raw(device.context.as_ptr() as *mut _);

            let vs_blob = compile_shader(VS_SRC, "main", "vs_5_0")?;
            let ps_y_blob = compile_shader(PS_Y_SRC, "main", "ps_5_0")?;
            let ps_uv_blob = compile_shader(PS_UV_SRC, "main", "ps_5_0")?;

            let mut vs = None;
            d3d_device
                .CreateVertexShader(vs_blob.as_slice(), None, Some(&mut vs))
                .map_err(|e| D3d11Error::Hresult(format!("CreateVertexShader: {e}")))?;
            let vs = vs.ok_or(D3d11Error::NullDevice)?;

            let mut ps_y = None;
            d3d_device
                .CreatePixelShader(ps_y_blob.as_slice(), None, Some(&mut ps_y))
                .map_err(|e| D3d11Error::Hresult(format!("CreatePixelShader Y: {e}")))?;
            let ps_y = ps_y.ok_or(D3d11Error::NullDevice)?;

            let mut ps_uv = None;
            d3d_device
                .CreatePixelShader(ps_uv_blob.as_slice(), None, Some(&mut ps_uv))
                .map_err(|e| D3d11Error::Hresult(format!("CreatePixelShader UV: {e}")))?;
            let ps_uv = ps_uv.ok_or(D3d11Error::NullDevice)?;

            let layout = [
                D3D11_INPUT_ELEMENT_DESC {
                    SemanticName: windows::core::PCSTR(b"POSITION\0".as_ptr()),
                    SemanticIndex: 0,
                    Format: DXGI_FORMAT_R32G32B32_FLOAT,
                    InputSlot: 0,
                    AlignedByteOffset: 0,
                    InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                    InstanceDataStepRate: 0,
                },
                D3D11_INPUT_ELEMENT_DESC {
                    SemanticName: windows::core::PCSTR(b"TEXCOORD\0".as_ptr()),
                    SemanticIndex: 0,
                    Format: DXGI_FORMAT_R32G32_FLOAT,
                    InputSlot: 0,
                    AlignedByteOffset: 12,
                    InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                    InstanceDataStepRate: 0,
                },
            ];

            let mut input_layout = None;
            d3d_device
                .CreateInputLayout(&layout, vs_blob.as_slice(), Some(&mut input_layout))
                .map_err(|e| D3d11Error::Hresult(format!("CreateInputLayout: {e}")))?;
            let input_layout = input_layout.ok_or(D3d11Error::NullDevice)?;

            let vertex_buffer = create_vertex_buffer(&d3d_device)?;
            let sampler = create_sampler(&d3d_device)?;

            let bgra_ptr = bridge.vpp_input().as_ptr();
            let bgra_tex = ID3D11Texture2D::from_raw_borrowed(&bgra_ptr)
                .ok_or(D3d11Error::NullTexture)?;
            let bgra_srv = create_bgra_srv(&d3d_device, bgra_tex)?;

            std::mem::forget(d3d_device);

            eprintln!("[convert] GPU shader BGRA→NV12 就绪 ({width}x{height})");

            Ok(Self {
                device_ptr: device.device,
                context: ManuallyDrop::new(d3d_context),
                vs,
                ps_y,
                ps_uv,
                input_layout,
                vertex_buffer,
                sampler,
                bgra_srv,
                width,
                height,
            })
        }
    }

    pub fn convert(
        &self,
        device_ref: *mut ffmpeg_sys_next::AVBufferRef,
        dst_texture: NonNull<std::ffi::c_void>,
        dst_index: u32,
    ) -> Result<(), D3d11Error> {
        let _lock = DeviceLock::new(device_ref);
        unsafe {
            let d3d_device =
                ID3D11Device::from_raw(self.device_ptr.as_ptr() as *mut _);

            let dst_ptr = dst_texture.as_ptr();
            let dst_tex = ID3D11Texture2D::from_raw_borrowed(&dst_ptr)
                .ok_or(D3d11Error::NullTexture)?;

            let mut desc = D3D11_TEXTURE2D_DESC::default();
            dst_tex.GetDesc(&mut desc);

            let y_rtv = create_nv12_rtv(&d3d_device, dst_tex, dst_index, &desc, DXGI_FORMAT_R8_UNORM)?;
            let uv_rtv =
                create_nv12_rtv(&d3d_device, dst_tex, dst_index, &desc, DXGI_FORMAT_R8G8_UNORM)?;
            std::mem::forget(d3d_device);

            let srv = &self.bgra_srv;
            self.context.IASetInputLayout(&self.input_layout);
            self.context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            let stride = std::mem::size_of::<Vertex>() as u32;
            let offset = 0u32;
            let vb = Some(self.vertex_buffer.clone());
            let vbs = [vb];
            self.context
                .IASetVertexBuffers(0, 1, Some(vbs.as_ptr()), Some(&stride), Some(&offset));
            self.context.VSSetShader(&self.vs, None);
            self.context.PSSetShaderResources(0, Some(&[Some(srv.clone())]));
            self.context.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));

            let full_vp = D3D11_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: self.width as f32,
                Height: self.height as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            };
            self.context.RSSetViewports(Some(&[full_vp]));
            self.context.OMSetRenderTargets(Some(&[Some(y_rtv.clone())]), None);
            self.context.PSSetShader(&self.ps_y, None);
            self.context.Draw(NUM_VERTICES, 0);

            let half_w = (self.width + 1) / 2;
            let half_h = (self.height + 1) / 2;
            let uv_vp = D3D11_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: half_w as f32,
                Height: half_h as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            };
            self.context.RSSetViewports(Some(&[uv_vp]));
            self.context.OMSetRenderTargets(Some(&[Some(uv_rtv.clone())]), None);
            self.context.PSSetShader(&self.ps_uv, None);
            self.context.Draw(NUM_VERTICES, 0);

            self.context.Flush();
            std::mem::forget(y_rtv);
            std::mem::forget(uv_rtv);
            Ok(())
        }
    }
}

struct ShaderBlob(Vec<u8>);

impl ShaderBlob {
    fn as_slice(&self) -> &[u8] {
        &self.0
    }
}

fn compile_shader(source: &str, entry: &str, target: &str) -> Result<ShaderBlob, D3d11Error> {
    let entry = CString::new(entry).map_err(|_| D3d11Error::Hresult("bad entry".into()))?;
    let target = CString::new(target).map_err(|_| D3d11Error::Hresult("bad target".into()))?;
    let mut code = None;
    let mut errors = None;
    unsafe {
        D3DCompile(
            source.as_ptr() as *const _,
            source.len(),
            PCSTR::null(),
            None,
            None::<&windows::Win32::Graphics::Direct3D::ID3DInclude>,
            PCSTR(entry.as_ptr() as *const u8),
            PCSTR(target.as_ptr() as *const u8),
            0,
            0,
            &mut code,
            Some(&mut errors),
        )
        .map_err(|e| {
            if let Some(err_blob) = &errors {
                let msg = format_shader_errors(err_blob);
                D3d11Error::Hresult(format!("D3DCompile: {e} {msg}"))
            } else {
                D3d11Error::Hresult(format!("D3DCompile: {e}"))
            }
        })?;
        let code = code.ok_or(D3d11Error::NullDevice)?;
        let ptr = code.GetBufferPointer() as *const u8;
        let len = code.GetBufferSize();
        Ok(ShaderBlob(std::slice::from_raw_parts(ptr, len).to_vec()))
    }
}

fn format_shader_errors(blob: &windows::Win32::Graphics::Direct3D::ID3DBlob) -> String {
    unsafe {
        let ptr = blob.GetBufferPointer() as *const u8;
        let len = blob.GetBufferSize();
        let bytes = std::slice::from_raw_parts(ptr, len);
        String::from_utf8_lossy(bytes).into_owned()
    }
}

fn create_vertex_buffer(device: &ID3D11Device) -> Result<ID3D11Buffer, D3d11Error> {
    let vertices = [
        Vertex {
            pos: [-1.0, -1.0, 0.0],
            tex: [0.0, 1.0],
        },
        Vertex {
            pos: [-1.0, 1.0, 0.0],
            tex: [0.0, 0.0],
        },
        Vertex {
            pos: [1.0, -1.0, 0.0],
            tex: [1.0, 1.0],
        },
        Vertex {
            pos: [1.0, -1.0, 0.0],
            tex: [1.0, 1.0],
        },
        Vertex {
            pos: [-1.0, 1.0, 0.0],
            tex: [0.0, 0.0],
        },
        Vertex {
            pos: [1.0, 1.0, 0.0],
            tex: [1.0, 0.0],
        },
    ];

    let desc = D3D11_BUFFER_DESC {
        ByteWidth: (std::mem::size_of::<Vertex>() * vertices.len()) as u32,
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_VERTEX_BUFFER.0 as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
        StructureByteStride: 0,
    };
    let init = D3D11_SUBRESOURCE_DATA {
        pSysMem: vertices.as_ptr() as *const _,
        SysMemPitch: 0,
        SysMemSlicePitch: 0,
    };
    let mut buffer = None;
    unsafe {
        device
            .CreateBuffer(&desc, Some(&init), Some(&mut buffer))
            .map_err(|e| D3d11Error::Hresult(format!("CreateBuffer: {e}")))?;
    }
    buffer.ok_or(D3d11Error::NullDevice)
}

fn create_sampler(device: &ID3D11Device) -> Result<ID3D11SamplerState, D3d11Error> {
    let desc = D3D11_SAMPLER_DESC {
        Filter: windows::Win32::Graphics::Direct3D11::D3D11_FILTER_MIN_MAG_MIP_LINEAR,
        AddressU: windows::Win32::Graphics::Direct3D11::D3D11_TEXTURE_ADDRESS_CLAMP,
        AddressV: windows::Win32::Graphics::Direct3D11::D3D11_TEXTURE_ADDRESS_CLAMP,
        AddressW: windows::Win32::Graphics::Direct3D11::D3D11_TEXTURE_ADDRESS_CLAMP,
        MipLODBias: 0.0,
        MaxAnisotropy: 1,
        ComparisonFunc: windows::Win32::Graphics::Direct3D11::D3D11_COMPARISON_NEVER,
        BorderColor: [0.0; 4],
        MinLOD: 0.0,
        MaxLOD: f32::MAX,
    };
    let mut sampler = None;
    unsafe {
        device
            .CreateSamplerState(&desc, Some(&mut sampler))
            .map_err(|e| D3d11Error::Hresult(format!("CreateSamplerState: {e}")))?;
    }
    sampler.ok_or(D3d11Error::NullDevice)
}

fn create_bgra_srv(
    device: &ID3D11Device,
    texture: &ID3D11Texture2D,
) -> Result<ID3D11ShaderResourceView, D3d11Error> {
    let desc = windows::Win32::Graphics::Direct3D11::D3D11_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        ViewDimension: D3D11_SRV_DIMENSION_TEXTURE2D,
        Anonymous: windows::Win32::Graphics::Direct3D11::D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: windows::Win32::Graphics::Direct3D11::D3D11_TEX2D_SRV {
                MostDetailedMip: 0,
                MipLevels: 1,
            },
        },
    };
    let mut srv = None;
    unsafe {
        device
            .CreateShaderResourceView(texture, Some(&desc), Some(&mut srv))
            .map_err(|e| D3d11Error::Hresult(format!("CreateShaderResourceView BGRA: {e}")))?;
    }
    srv.ok_or(D3d11Error::NullTexture)
}

fn create_nv12_rtv(
    device: &ID3D11Device,
    texture: &ID3D11Texture2D,
    array_index: u32,
    desc: &D3D11_TEXTURE2D_DESC,
    format: DXGI_FORMAT,
) -> Result<ID3D11RenderTargetView, D3d11Error> {
    let rtv_desc = if desc.ArraySize > 1 {
        D3D11_RENDER_TARGET_VIEW_DESC {
            Format: format,
            ViewDimension: D3D11_RTV_DIMENSION_TEXTURE2DARRAY,
            Anonymous: windows::Win32::Graphics::Direct3D11::D3D11_RENDER_TARGET_VIEW_DESC_0 {
                Texture2DArray: D3D11_TEX2D_ARRAY_RTV {
                    MipSlice: 0,
                    FirstArraySlice: array_index,
                    ArraySize: 1,
                },
            },
        }
    } else {
        let _ = array_index;
        D3D11_RENDER_TARGET_VIEW_DESC {
            Format: format,
            ViewDimension: D3D11_RTV_DIMENSION_TEXTURE2D,
            Anonymous: windows::Win32::Graphics::Direct3D11::D3D11_RENDER_TARGET_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_RTV { MipSlice: 0 },
            },
        }
    };

    let mut rtv = None;
    unsafe {
        device
            .CreateRenderTargetView(texture, Some(&rtv_desc), Some(&mut rtv))
            .map_err(|e| D3d11Error::Hresult(format!("CreateRenderTargetView {format:?}: {e}")))?;
    }
    rtv.ok_or(D3d11Error::NullTexture)
}
