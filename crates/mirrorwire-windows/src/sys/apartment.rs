//! Site 1: the WinRT apartment of the capture thread.

use anyhow::{anyhow, Result};
use std::marker::PhantomData;
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};

/// A multithreaded WinRT apartment for the current thread, left again on drop. Not `Send`: it
/// must be dropped on the thread that created it.
pub struct Apartment {
    _not_send: PhantomData<*const ()>,
}

impl Apartment {
    pub fn enter() -> Result<Self> {
        // SAFETY: no pointers are passed; the thread has no apartment yet (it is a fresh capture
        // thread), and the matching `RoUninitialize` runs in `Drop` on the same thread.
        unsafe { RoInitialize(RO_INIT_MULTITHREADED) }
            .map_err(|e| anyhow!("could not initialise Windows Runtime: {e}"))?;
        Ok(Self {
            _not_send: PhantomData,
        })
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: balances the successful `RoInitialize` of `enter`, on the same thread.
        unsafe { RoUninitialize() };
    }
}
