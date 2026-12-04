//! Site 2: the Direct3D 11 device shared by capture and readback.

use anyhow::{anyhow, Context as _, Result};
use windows::core::Interface;
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::WinRT::Direct3D11::CreateDirect3D11DeviceFromDXGIDevice;

/// The device, its immediate context and the WinRT view of the device that the frame pool needs.
pub struct Gpu {
    pub device: ID3D11Device,
    pub context: ID3D11DeviceContext,
    pub winrt: IDirect3DDevice,
    /// "NVIDIA GeForce ... (hardware)" or "... (software WARP)" for the log and the window.
    pub description: String,
}

fn create_with(driver: D3D_DRIVER_TYPE) -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let mut device = None;
    let mut context = None;
    // SAFETY: the out-pointers refer to live `Option`s on this stack frame; no adapter, no
    // software module and no feature-level list are passed (all `None`/default), and the SDK
    // version is the constant the header documents. On success both options hold owned COM
    // references that Rust releases.
    unsafe {
        D3D11CreateDevice(
            None,
            driver,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
    }?;
    match (device, context) {
        (Some(d), Some(c)) => Ok((d, c)),
        _ => Err(anyhow!("Direct3D returned no device")),
    }
}

fn adapter_name(dxgi: &IDXGIDevice) -> String {
    // SAFETY: plain calls on live interfaces; `GetDesc` returns the description by value.
    let desc = unsafe { dxgi.GetAdapter().and_then(|a| a.GetDesc()) };
    match desc {
        Ok(d) => {
            let end = d
                .Description
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(d.Description.len());
            String::from_utf16_lossy(d.Description.get(..end).unwrap_or(&[]))
        }
        Err(_) => "unknown adapter".to_string(),
    }
}

/// Create the device: the hardware adapter first, Microsoft's software adapter (WARP) when there
/// is no usable GPU (a VM or a remote session), with the reason kept for the message.
pub fn create() -> Result<Gpu> {
    let (device, context, kind) = match create_with(D3D_DRIVER_TYPE_HARDWARE) {
        Ok((d, c)) => (d, c, "hardware"),
        Err(hw) => {
            tracing::warn!("no hardware Direct3D device ({hw:#}); trying the software adapter");
            let (d, c) = create_with(D3D_DRIVER_TYPE_WARP)
                .with_context(|| format!("hardware: {hw:#}; software adapter"))?;
            (d, c, "software WARP")
        }
    };
    // The frame pool uses the device from its own thread while ours copies: switch on the
    // device's internal locking (documented for this use). Failure is not fatal.
    if let Ok(mt) = context.cast::<ID3D11Multithread>() {
        // SAFETY: plain call on a live interface, no pointers.
        let _ = unsafe { mt.SetMultithreadProtected(true) };
    }
    let dxgi: IDXGIDevice = device.cast().context("Direct3D device has no DXGI view")?;
    let name = adapter_name(&dxgi);
    // SAFETY: `dxgi` is a live `IDXGIDevice`; the function returns a new owned WinRT object.
    let inspectable = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }
        .context("could not wrap the Direct3D device for capture")?;
    let winrt: IDirect3DDevice = inspectable
        .cast()
        .context("the wrapped device is not an IDirect3DDevice")?;
    Ok(Gpu {
        device,
        context,
        winrt,
        description: format!("{name} ({kind})"),
    })
}
