use anyhow::{Context, Result};
use std::{ffi::c_void, io, ptr};

type Handle = *mut c_void;

#[link(name = "user32")]
unsafe extern "system" {
    fn CreateWindowExW(
        ex_style: u32,
        class: *const u16,
        name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: Handle,
        menu: Handle,
        instance: Handle,
        param: Handle,
    ) -> Handle;
    fn DestroyWindow(window: Handle) -> i32;
    fn RegisterClipboardFormatW(name: *const u16) -> u32;
    fn OpenClipboard(owner: Handle) -> i32;
    fn EmptyClipboard() -> i32;
    fn SetClipboardData(format: u32, memory: Handle) -> Handle;
    fn CloseClipboard() -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalAlloc(flags: u32, size: usize) -> Handle;
    fn GlobalLock(memory: Handle) -> Handle;
    fn GlobalUnlock(memory: Handle) -> i32;
    fn GlobalFree(memory: Handle) -> Handle;
}

struct ClipboardOwner(Handle);

impl Drop for ClipboardOwner {
    fn drop(&mut self) {
        unsafe { DestroyWindow(self.0) };
    }
}

struct OpenClipboardGuard;

impl Drop for OpenClipboardGuard {
    fn drop(&mut self) {
        unsafe { CloseClipboard() };
    }
}

struct ClipboardMemory(Handle);

impl Drop for ClipboardMemory {
    fn drop(&mut self) {
        unsafe { GlobalFree(self.0) };
    }
}

pub(super) fn copy(bytes: &[u8], mime: &str) -> Result<()> {
    const GMEM_MOVEABLE: u32 = 0x0002;
    const HWND_MESSAGE: Handle = -3_isize as Handle;

    let format_name: Vec<u16> = mime.encode_utf16().chain([0]).collect();
    let class: Vec<u16> = "STATIC".encode_utf16().chain([0]).collect();

    // Clipboard ownership needs an HWND on this worker thread. A message-only
    // window is invisible and can be destroyed after Windows owns the data.
    unsafe {
        let format = RegisterClipboardFormatW(format_name.as_ptr());
        check(format != 0, "Registering clipboard MIME format")?;
        let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
        check(!memory.is_null(), "Allocating clipboard data")?;
        let memory = ClipboardMemory(memory);
        let destination = GlobalLock(memory.0);
        check(!destination.is_null(), "Locking clipboard data")?;
        ptr::copy_nonoverlapping(bytes.as_ptr(), destination.cast::<u8>(), bytes.len());
        // A successful unlock of the final lock also returns zero.
        GlobalUnlock(memory.0);

        let owner = CreateWindowExW(
            0,
            class.as_ptr(),
            ptr::null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
        );
        check(!owner.is_null(), "Creating clipboard owner")?;
        let owner = ClipboardOwner(owner);
        check(OpenClipboard(owner.0) != 0, "Opening clipboard")?;
        let _clipboard = OpenClipboardGuard;
        check(EmptyClipboard() != 0, "Clearing clipboard")?;
        check(
            !SetClipboardData(format, memory.0).is_null(),
            "Writing clipboard data",
        )?;
        // Windows owns this allocation once SetClipboardData succeeds.
        std::mem::forget(memory);
    }
    Ok(())
}

fn check(success: bool, operation: &'static str) -> Result<()> {
    if success {
        Ok(())
    } else {
        Err(io::Error::last_os_error()).context(operation)
    }
}
