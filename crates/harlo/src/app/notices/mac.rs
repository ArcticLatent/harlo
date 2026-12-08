//! Notifications on macOS, through the system's notification centre.
//!
//! The centre only serves an app bundle: Harlo started as a bare program
//! (a development build, a test) shows none. The first notification has
//! macOS ask whether Harlo may show them; until the user allows it, none
//! are shown.
//!
//! A check that drives the window names a file in `HARLO_NOTIFICATIONS_LOG`:
//! notifications are then written there, a line each, and none is shown.

// Rust guideline compliant 2026-10-09

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, Once, PoisonError};

use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{ClassType as _, define_class, msg_send};
use objc2_foundation::{NSBundle, NSError, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotification,
    UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationResponse,
    UNNotificationSound, UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};
use tokio::sync::oneshot;

use super::CLICK_WAIT;

/// Names a file that takes the notifications in place of the screen.
const LOG_VARIABLE: &str = "HARLO_NOTIFICATIONS_LOG";

/// The notifications whose click is still waited for, by their identifier.
///
/// The centre tells one delegate for the whole program about every click,
/// so what waits for them is the whole program's too.
static WAITING: Mutex<BTreeMap<String, oneshot::Sender<()>>> = Mutex::new(BTreeMap::new());

/// Numbers this run's notifications.
static NEXT: AtomicU64 = AtomicU64::new(0);

/// Gives the centre its delegate once.
static DELEGATE: Once = Once::new();

/// Says once why macOS shows no notifications, when it gives a reason.
static REFUSED: Once = Once::new();

define_class!(
    // SAFETY: `NSObject` has no subclassing requirements, and `Delegate`
    // doesn't implement `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "HarloNotificationDelegate"]
    struct Delegate;

    // SAFETY: `NSObject` already conforms; nothing is overridden.
    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: both methods have the protocol's signatures, and call their
    // completion handler exactly once, as the protocol asks.
    unsafe impl UNUserNotificationCenterDelegate for Delegate {
        /// Shows a notification while Harlo is in front too: Harlo itself
        /// decides when one isn't wanted.
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _center: &UNUserNotificationCenter,
            _notification: &UNNotification,
            done: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            done.call((UNNotificationPresentationOptions::Banner
                | UNNotificationPresentationOptions::List
                | UNNotificationPresentationOptions::Sound,));
        }

        /// Tells whoever waits for this notification that it was clicked.
        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(
            &self,
            _center: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            done: &DynBlock<dyn Fn()>,
        ) {
            let id = response.notification().request().identifier().to_string();
            if let Some(clicked) = waiting().remove(&id) {
                // Fails only when nobody waits any more.
                let _ = clicked.send(());
            }
            done.call(());
        }
    }
);

/// The notifications waited for; a panic elsewhere doesn't lose them.
fn waiting() -> std::sync::MutexGuard<'static, BTreeMap<String, oneshot::Sender<()>>> {
    WAITING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether Harlo runs from an app bundle, which the centre needs: asked
/// for by a bare program, it ends the program.
fn bundled() -> bool {
    NSBundle::mainBundle().bundleIdentifier().is_some()
}

/// The notification centre, with Harlo's delegate set.
fn center() -> Retained<UNUserNotificationCenter> {
    let center = UNUserNotificationCenter::currentNotificationCenter();
    DELEGATE.call_once(|| {
        // SAFETY: `new` is `NSObject`'s, and `Delegate` adds no state of
        // its own to set up.
        let delegate: Retained<Delegate> = unsafe { msg_send![Delegate::class(), new] };
        center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        // The centre doesn't keep its delegate; it's needed for as long
        // as Harlo runs.
        core::mem::forget(delegate);
    });
    center
}

/// Hands a notification to the centre under `id`, heard when `sound`.
///
/// Asks for permission first: that shows the system's question the first
/// time, and answers at once afterwards. Nothing is shown when the user
/// said no.
fn deliver(id: &str, title: &str, body: &str, sound: bool) {
    let center = center();
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(title));
    content.setBody(&NSString::from_str(body));
    if sound {
        content.setSound(Some(&UNNotificationSound::defaultSound()));
    }
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
        &NSString::from_str(id),
        &content,
        None,
    );
    let allowed = {
        let center = center.clone();
        RcBlock::new(move |granted: Bool, error: *mut NSError| {
            if granted.as_bool() {
                center.addNotificationRequest_withCompletionHandler(&request, None);
                return;
            }
            // SAFETY: the centre hands its handler either no error or one
            // that lives for the length of this call.
            if let Some(error) = unsafe { error.as_ref() } {
                // Said once: every later notification gets the same answer.
                REFUSED.call_once(|| {
                    eprintln!(
                        "harlo: macOS shows no notifications for Harlo: {}",
                        error.localizedDescription()
                    );
                });
            }
        })
    };
    center.requestAuthorizationWithOptions_completionHandler(
        UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
        &allowed,
    );
}

/// Writes the notification to the file a check named, if one did; whether
/// it was written there.
fn logged(title: &str, body: &str) -> bool {
    use std::io::Write as _;

    let Some(path) = std::env::var_os(LOG_VARIABLE) else {
        return false;
    };
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path);
    if let Ok(mut file) = file {
        // A check that can't read it fails by itself.
        let _ = writeln!(file, "{title}\t{}", body.replace('\n', " "));
    }
    true
}

/// An identifier for this run's next notification.
fn next_id() -> String {
    format!(
        "harlo-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

/// Shows a notification, and returns whether it was clicked. It's silent:
/// Harlo plays the event's own sound.
///
/// Nothing is shown when Harlo doesn't run from its app bundle, or the
/// user doesn't allow its notifications; the session still shows what
/// happened.
pub(in crate::app) async fn show(title: &str, body: &str) -> bool {
    if logged(title, body) || !bundled() {
        return false;
    }
    let id = next_id();
    let (clicked, click) = oneshot::channel();
    waiting().insert(id.clone(), clicked);
    deliver(&id, title, body, false);
    // Gone unclicked after a while: nothing to open.
    let clicked = matches!(tokio::time::timeout(CLICK_WAIT, click).await, Ok(Ok(())));
    waiting().remove(&id);
    clicked
}

/// Shows a notification nobody is expected to click, heard when `sound`
/// names one (the system's own is played, whichever is named).
///
/// Nothing is shown when Harlo doesn't run from its app bundle.
pub(in crate::app) async fn post(title: &str, body: &str, _icon: &str, sound: Option<&str>) {
    if !logged(title, body) && bundled() {
        deliver(&next_id(), title, body, sound.is_some());
    }
}
