//! The browser's `NSApplication`, which Chromium needs to be of its kind.

// Rust guideline compliant 2026-10-09

#![expect(unsafe_code, reason = "declaring a class for the Objective-C runtime")]

use std::error::Error;
use std::sync::atomic::{AtomicBool, Ordering};

use cef::application_mac::{CefAppProtocol, CrAppControlProtocol, CrAppProtocol};
use objc2::runtime::Bool;
use objc2::{ClassType as _, MainThreadMarker, define_class, msg_send};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSEvent};

/// Whether an event is being handled. There is one application.
static HANDLING: AtomicBool = AtomicBool::new(false);

define_class!(
    // SAFETY: `NSApplication` may be subclassed, and this one adds no state
    // and no `Drop`.
    #[unsafe(super(NSApplication))]
    #[name = "HarloBrowserApplication"]
    struct Application;

    impl Application {
        #[unsafe(method(sendEvent:))]
        fn send_event(&self, event: &NSEvent) {
            let before = HANDLING.swap(true, Ordering::Relaxed);
            // SAFETY: The superclass has this method, with this signature.
            let () = unsafe { msg_send![super(self), sendEvent: event] };
            HANDLING.store(before, Ordering::Relaxed);
        }
    }

    unsafe impl CrAppProtocol for Application {
        #[unsafe(method(isHandlingSendEvent))]
        unsafe fn is_handling_send_event(&self) -> Bool {
            HANDLING.load(Ordering::Relaxed).into()
        }
    }

    unsafe impl CrAppControlProtocol for Application {
        #[unsafe(method(setHandlingSendEvent:))]
        unsafe fn set_handling_send_event(&self, handling: Bool) {
            HANDLING.store(handling.as_bool(), Ordering::Relaxed);
        }
    }

    unsafe impl CefAppProtocol for Application {}
);

/// Makes the process's application, out of the Dock and without windows.
///
/// # Errors
///
/// Returns an error off the main thread.
pub(super) fn start() -> Result<(), Box<dyn Error>> {
    let main = MainThreadMarker::new().ok_or("not on the main thread")?;
    // SAFETY: Asked of this class first, the shared application is one of it.
    let _: *mut NSApplication = unsafe { msg_send![Application::class(), sharedApplication] };
    NSApplication::sharedApplication(main)
        .setActivationPolicy(NSApplicationActivationPolicy::Prohibited);
    Ok(())
}
