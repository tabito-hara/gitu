//! macOS input-source management, called only from the main UI thread.

use std::{cell::RefCell, ffi::c_void, marker::PhantomData, ptr::NonNull, rc::Rc};

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn TISCopyCurrentKeyboardInputSource() -> *mut c_void;
    fn TISCopyCurrentASCIICapableKeyboardLayoutInputSource() -> *mut c_void;
    fn TISSelectInputSource(source: *mut c_void) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(value: *const c_void);
}

struct Source(NonNull<c_void>);

impl Source {
    fn select(&self) {
        // SAFETY: Source owns a retained TIS input-source reference.
        let status = unsafe { TISSelectInputSource(self.0.as_ptr()) };
        if status != 0 {
            log::warn!("Could not switch macOS input source: OSStatus {status}");
        }
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        // SAFETY: Each reference returned by a TIS Copy function is released once.
        unsafe { CFRelease(self.0.as_ptr()) };
    }
}

struct Sources {
    original: Source,
    ascii: Source,
}

thread_local! {
    static SOURCES: RefCell<Option<Sources>> = const { RefCell::new(None) };
}

/// Restores the startup input source on normal exit, errors, and panic unwinding.
/// Keep this guard on the main UI thread for the entire interactive session.
pub struct Session(PhantomData<Rc<()>>);

impl Session {
    pub fn new() -> Self {
        // SAFETY: Called on the main UI thread. Copy functions return owned refs
        // (or null); Source handles their lifetime.
        let original = unsafe { TISCopyCurrentKeyboardInputSource() };
        let ascii = unsafe { TISCopyCurrentASCIICapableKeyboardLayoutInputSource() };
        let original = NonNull::new(original).map(Source);
        let ascii = NonNull::new(ascii).map(Source);
        if let (Some(original), Some(ascii)) = (original, ascii) {
            SOURCES.with(|sources| {
                *sources.borrow_mut() = Some(Sources { original, ascii });
            });
        } else {
            log::warn!("Could not obtain macOS input sources; automatic switching disabled");
        }
        Self(PhantomData)
    }
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        SOURCES.with(|sources| {
            if let Some(sources) = sources.borrow_mut().take() {
                sources.original.select();
            }
        });
    }
}

pub(crate) fn select_ascii() {
    SOURCES.with(|sources| {
        if let Some(sources) = sources.borrow().as_ref() {
            sources.ascii.select();
        }
    });
}
