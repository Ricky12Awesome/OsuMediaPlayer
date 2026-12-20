use anyhow::{Result, ensure};
use std::ffi::{CStr, c_char, c_void};

type Object = *mut c_void;
type Selector = *const c_void;

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> Object;
    fn sel_registerName(name: *const c_char) -> Selector;
    fn objc_msgSend();
}

#[link(name = "CoreServices", kind = "framework")]
unsafe extern "C" {
    static kUTTagClassMIMEType: Object;
    fn UTTypeCreatePreferredIdentifierForTag(
        tag_class: Object,
        tag: Object,
        conforming_to: Object,
    ) -> Object;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(object: Object);
}

// A fixed signature is needed for each Objective-C call, especially on arm64.
macro_rules! send {
    ($receiver:expr, $selector:literal $(, $arg:expr => $ty:ty)* ; $ret:ty) => {{
        let call: unsafe extern "C" fn(Object, Selector $(, $ty)*) -> $ret =
            std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        call($receiver, sel_registerName($selector.as_ptr()) $(, $arg)*)
    }};
}

unsafe fn class(name: &CStr) -> Object {
    unsafe { objc_getClass(name.as_ptr()) }
}

struct Pool(Object);

impl Drop for Pool {
    fn drop(&mut self) {
        unsafe { send!(self.0, c"drain"; ()) };
    }
}

pub(super) fn copy(bytes: &[u8], mime: &str) -> Result<()> {
    // The caller runs on a worker thread, so it needs its own autorelease pool.
    // NSData copies the input, and writeObjects publishes the completed item.
    unsafe {
        let pool = send!(class(c"NSAutoreleasePool"), c"new"; Object);
        ensure!(!pool.is_null(), "Creating clipboard autorelease pool");
        let _pool = Pool(pool);

        const UTF8_ENCODING: usize = 4;
        let mime_type = send!(class(c"NSString"), c"alloc"; Object);
        let mime_type = send!(mime_type, c"initWithBytes:length:encoding:",
            mime.as_ptr() => *const u8, mime.len() => usize, UTF8_ENCODING => usize; Object);
        ensure!(!mime_type.is_null(), "Creating clipboard MIME type");
        let mime_type = send!(mime_type, c"autorelease"; Object);
        let data = send!(class(c"NSData"), c"dataWithBytes:length:",
            bytes.as_ptr() => *const u8, bytes.len() => usize; Object);
        let item = send!(class(c"NSPasteboardItem"), c"new"; Object);
        let item = send!(item, c"autorelease"; Object);
        ensure!(
            !data.is_null() && !item.is_null(),
            "Creating clipboard item"
        );

        let added = send!(item, c"setData:forType:", data => Object, mime_type => Object; i8);
        ensure!(added != 0, "Adding MIME data to clipboard item");
        let uti = UTTypeCreatePreferredIdentifierForTag(
            kUTTagClassMIMEType,
            mime_type,
            std::ptr::null_mut(),
        );
        if !uti.is_null() {
            let added = send!(item, c"setData:forType:", data => Object, uti => Object; i8);
            CFRelease(uti);
            ensure!(added != 0, "Adding native type to clipboard item");
        }

        let items = send!(class(c"NSArray"), c"arrayWithObject:", item => Object; Object);
        let board = send!(class(c"NSPasteboard"), c"generalPasteboard"; Object);
        ensure!(!items.is_null() && !board.is_null(), "Opening pasteboard");
        send!(board, c"clearContents"; isize);
        let written = send!(board, c"writeObjects:", items => Object; i8);
        ensure!(written != 0, "Writing clipboard data");
    }
    Ok(())
}
