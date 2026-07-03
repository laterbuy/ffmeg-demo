use std::ptr::NonNull;

use windows::core::Interface;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_BIND_RENDER_TARGET,
    D3D11_BIND_SHADER_RESOURCE, D3D11_RESOURCE_MISC_SHARED, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGIResource;

use super::device::D3d11Device;
use super::error::D3d11Error;
use super::frame::D3d11Frame;

/// gfxcapture device → 共享 BGRA → VPP device（同 adapter，GPU 侧 copy）。
pub struct SharedBgraBridge {
    capture_context: ID3D11DeviceContext,
    capture_bgra: ID3D11Texture2D,
    vpp_bgra: ID3D11Texture2D,
}

impl SharedBgraBridge {
    pub fn new(
        capture: &D3d11Device,
        vpp: &D3d11Device,
        width: u32,
        height: u32,
    ) -> Result<Self, D3d11Error> {
        unsafe {
            let capture_device = ID3D11Device::from_raw(capture.device.as_ptr() as *mut _);
            let capture_context =
                ID3D11DeviceContext::from_raw(capture.context.as_ptr() as *mut _);
            let vpp_device = ID3D11Device::from_raw(vpp.device.as_ptr() as *mut _);

            let capture_bgra = create_shared_bgra(&capture_device, width, height)?;

            let dxgi_resource: IDXGIResource = capture_bgra
                .cast()
                .map_err(|e| D3d11Error::Hresult(format!("IDXGIResource: {e}")))?;
            let shared_handle = dxgi_resource
                .GetSharedHandle()
                .map_err(|e| D3d11Error::Hresult(format!("GetSharedHandle: {e}")))?;

            let mut vpp_bgra = None;
            vpp_device
                .OpenSharedResource(shared_handle, &mut vpp_bgra)
                .map_err(|e| D3d11Error::Hresult(format!("OpenSharedResource: {e}")))?;
            let _ = CloseHandle(shared_handle);

            let vpp_bgra = vpp_bgra.ok_or(D3d11Error::NullTexture)?;

            std::mem::forget(capture_device);
            std::mem::forget(vpp_device);

            eprintln!("[d3d11] shared BGRA bridge {width}x{height} (capture → VPP device)");

            Ok(Self {
                capture_context,
                capture_bgra,
                vpp_bgra,
            })
        }
    }

    pub fn copy_from_capture(&self, src: &D3d11Frame<'_>) -> Result<(), D3d11Error> {
        unsafe {
            let src_ptr = src.texture.as_ptr();
            let src_tex = ID3D11Texture2D::from_raw_borrowed(&src_ptr)
                .ok_or(D3d11Error::NullTexture)?;

            self.capture_context.CopySubresourceRegion(
                &self.capture_bgra,
                0,
                0,
                0,
                0,
                src_tex,
                src.index as u32,
                None,
            );
            self.capture_context.Flush();
        }
        Ok(())
    }

    pub fn vpp_input(&self) -> NonNull<std::ffi::c_void> {
        NonNull::new(self.vpp_bgra.as_raw() as *mut std::ffi::c_void).expect("vpp_bgra")
    }
}

fn create_shared_bgra(
    device: &ID3D11Device,
    width: u32,
    height: u32,
) -> Result<ID3D11Texture2D, D3d11Error> {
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
        MiscFlags: D3D11_RESOURCE_MISC_SHARED.0 as u32,
    };

    let mut texture = None;
    unsafe {
        device
            .CreateTexture2D(&desc, None, Some(&mut texture))
            .map_err(|e| D3d11Error::Hresult(format!("CreateTexture2D shared BGRA: {e}")))?;
    }
    texture.ok_or(D3d11Error::NullTexture)
}
