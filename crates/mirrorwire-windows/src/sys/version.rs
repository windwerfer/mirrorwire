//! The real Windows version for the Presenter gate.

use crate::gate::WinVersion;
use windows::Wdk::System::SystemServices::RtlGetVersion;
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;

/// `RtlGetVersion` (ntdll). Not subject to the manifest/compatibility shims that make
/// `GetVersionEx` report an old version. `None` if the call fails.
pub fn windows_version() -> Option<WinVersion> {
    let mut info = OSVERSIONINFOW {
        dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` is a live, zero-initialised `OSVERSIONINFOW` with `dwOSVersionInfoSize`
    // set to its size, which is all the function requires; it only writes the struct.
    let status = unsafe { RtlGetVersion(&mut info) };
    status.is_ok().then_some(WinVersion {
        major: info.dwMajorVersion,
        minor: info.dwMinorVersion,
        build: info.dwBuildNumber,
    })
}
