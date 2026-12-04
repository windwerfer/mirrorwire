//! Site 4: the GPU texture to CPU handoff. A staging texture, `CopyResource`, `Map`, and the one
//! slice over mapped memory, guarded by the tested arithmetic of `crate::handoff`. Backend
//! neutral: any backend that yields an `ID3D11Texture2D` uses it.

use crate::handoff::{copy_rows, plan_copy};
use anyhow::{anyhow, bail, Context as _, Result};
use windows::core::Interface;
use windows::Graphics::DirectX::Direct3D11::IDirect3DSurface;
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Device, ID3D11DeviceContext, ID3D11Resource, ID3D11Texture2D, D3D11_CPU_ACCESS_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::System::WinRT::Direct3D11::IDirect3DDxgiInterfaceAccess;

/// The texture behind a WinRT capture surface.
pub fn texture_of(surface: &IDirect3DSurface) -> Result<ID3D11Texture2D> {
    let access: IDirect3DDxgiInterfaceAccess = surface
        .cast()
        .context("the capture surface has no DXGI interface")?;
    // SAFETY: `access` is a live interface; `GetInterface` returns a new owned reference to the
    // texture or an error.
    unsafe { access.GetInterface::<ID3D11Texture2D>() }.context("the capture surface is no texture")
}

fn desc_of(texture: &ID3D11Texture2D) -> D3D11_TEXTURE2D_DESC {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    // SAFETY: `desc` is a live local the call fills in.
    unsafe { texture.GetDesc(&mut desc) };
    desc
}

/// Unmaps on drop, so an early return cannot leave the staging texture mapped.
struct Mapped<'a> {
    context: &'a ID3D11DeviceContext,
    resource: ID3D11Resource,
    data: *const u8,
    row_pitch: usize,
}

impl Drop for Mapped<'_> {
    fn drop(&mut self) {
        // SAFETY: balances the successful `Map` of this resource and subresource 0.
        unsafe { self.context.Unmap(&self.resource, 0) };
    }
}

pub struct Readback {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    staging: Option<(ID3D11Texture2D, (u32, u32))>,
}

impl Readback {
    pub fn new(device: &ID3D11Device, context: &ID3D11DeviceContext) -> Self {
        Self {
            device: device.clone(),
            context: context.clone(),
            staging: None,
        }
    }

    fn staging_for(&mut self, desc: &D3D11_TEXTURE2D_DESC) -> Result<ID3D11Texture2D> {
        let size = (desc.Width, desc.Height);
        if let Some((tex, s)) = &self.staging {
            if *s == size {
                return Ok(tex.clone());
            }
        }
        let mut d = *desc;
        d.Usage = D3D11_USAGE_STAGING;
        d.BindFlags = 0;
        d.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        d.MiscFlags = 0;
        d.MipLevels = 1;
        d.ArraySize = 1;
        let mut tex = None;
        // SAFETY: `d` is a fully initialised description and `tex` a live out-`Option`.
        unsafe { self.device.CreateTexture2D(&d, None, Some(&mut tex)) }
            .context("could not create the staging texture")?;
        let tex = tex.ok_or_else(|| anyhow!("Direct3D returned no staging texture"))?;
        self.staging = Some((tex.clone(), size));
        Ok(tex)
    }

    /// Copy the `content` area of `texture` into `out` as tightly packed BGRA; returns its size.
    pub fn read(
        &mut self,
        texture: &ID3D11Texture2D,
        content: (u32, u32),
        out: &mut Vec<u8>,
    ) -> Result<(u32, u32)> {
        let desc = desc_of(texture);
        if desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM {
            bail!(
                "the capture has pixel format {} instead of BGRA (an HDR monitor?); HDR is not \
                 supported yet",
                desc.Format.0
            );
        }
        let staging = self.staging_for(&desc)?;
        let src: ID3D11Resource = texture.cast()?;
        let dst: ID3D11Resource = staging.cast()?;
        // SAFETY: both resources are live textures of the same size and format on this device
        // (the staging one was created from this texture's description).
        unsafe { self.context.CopyResource(&dst, &src) };
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: `dst` is a staging texture with CPU read access; `mapped` is a live local.
        unsafe {
            self.context
                .Map(&dst, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
        }
        .context("could not read the captured frame back (graphics device lost?)")?;
        let guard = Mapped {
            context: &self.context,
            resource: dst,
            data: mapped.pData as *const u8,
            row_pitch: mapped.RowPitch as usize,
        };
        let plan = plan_copy(content, (desc.Width, desc.Height), guard.row_pitch)
            .map_err(|e| anyhow!("unusable captured frame: {e}"))?;
        if guard.data.is_null() {
            bail!("Direct3D mapped the frame to a null pointer");
        }
        // SAFETY: the pointer is the start of the mapped subresource, valid while `guard` lives;
        // `plan_copy` proved `mapped_len` = (height - 1) * RowPitch + width * 4 with checked
        // arithmetic, clipped to the texture's own width and height, so every byte is inside the
        // mapping. The slice is read-only, never leaves this function and is copied out at once.
        let bytes = unsafe { std::slice::from_raw_parts(guard.data, plan.mapped_len) };
        if !copy_rows(&plan, bytes, guard.row_pitch, out) {
            bail!("captured frame is smaller than its description");
        }
        Ok((plan.width, plan.height))
    }
}
