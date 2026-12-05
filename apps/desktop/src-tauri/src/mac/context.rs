//! Who is in front, which layout is active, which permissions we have.

use super::ffi::*;
use objc2::rc::{autoreleasepool, Retained};
use objc2::{define_class, msg_send, sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSRunningApplication, NSWorkspace, NSWorkspaceDidActivateApplicationNotification};
use objc2_foundation::{NSDictionary, NSDistributedNotificationCenter, NSNotification, NSNumber, NSObject, NSString};
use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::OnceLock;

pub struct AppInfo {
    pub bundle_id: String,
    pub name: String,
}

/// The app that receives the key press. Only its bundle id (for the app family) and its
/// name (for "would quit Slack") are read; window titles never are.
pub fn frontmost_app() -> AppInfo {
    autoreleasepool(|_| {
        let ws = NSWorkspace::sharedWorkspace();
        match ws.frontmostApplication() {
            Some(app) => AppInfo {
                bundle_id: app.bundleIdentifier().map(|s| s.to_string()).unwrap_or_default(),
                name: app.localizedName().map(|s| s.to_string()).unwrap_or_else(|| "the app".into()),
            },
            None => AppInfo { bundle_id: String::new(), name: "the app".into() },
        }
    })
}

pub fn frontmost_pid_and_bundle() -> Option<(i32, String)> {
    autoreleasepool(|_| {
        NSWorkspace::sharedWorkspace().frontmostApplication().map(|a| {
            (
                a.processIdentifier(),
                a.bundleIdentifier().map(|s| s.to_string()).unwrap_or_default(),
            )
        })
    })
}

pub fn bundle_id_for_pid(pid: i32) -> Option<String> {
    autoreleasepool(|_| {
        NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
            .and_then(|a| a.bundleIdentifier())
            .map(|s| s.to_string())
    })
}

/// TIS input source id, e.g. "com.apple.keylayout.Austrian". Call on the main thread.
pub fn input_source_id() -> Option<String> {
    autoreleasepool(|_| unsafe {
        let src = TISCopyCurrentKeyboardLayoutInputSource();
        if src.is_null() {
            return None;
        }
        let id = TISGetInputSourceProperty(src, kTISPropertyInputSourceID);
        let out = (!id.is_null()).then(|| (*(id as *const NSString)).to_string());
        CFRelease(src as *const c_void);
        out
    })
}

pub fn input_monitoring_granted() -> bool {
    unsafe { CGPreflightListenEventAccess() }
}

pub fn accessibility_granted() -> bool {
    unsafe { AXIsProcessTrusted() }
}

pub fn request_input_monitoring() -> bool {
    unsafe { CGRequestListenEventAccess() }
}

pub fn request_accessibility() -> bool {
    autoreleasepool(|_| {
        let key = NSString::from_str("AXTrustedCheckOptionPrompt");
        let yes = NSNumber::new_bool(true);
        let dict = NSDictionary::from_slices(&[&*key], &[&*yes]);
        unsafe { AXIsProcessTrustedWithOptions(Retained::as_ptr(&dict) as *const c_void) }
    })
}

pub fn secure_input() -> bool {
    unsafe { IsSecureEventInputEnabled() != 0 }
}

/// Whether the screen is being shared or recorded right now (#24): any app capturing the screen
/// (Zoom, Teams, Meet in a browser, QuickTime, screencapture) registers as a screen watcher with the
/// window server. CGSIsScreenWatcherPresent is private API, so it is looked up at run time; if a
/// future macOS drops it, this answers false and toasts simply keep showing.
pub fn screen_shared() -> bool {
    static F: OnceLock<Option<extern "C" fn() -> i32>> = OnceLock::new();
    let f = F.get_or_init(|| unsafe {
        let name = c"CGSIsScreenWatcherPresent";
        let p = libc_dlsym(RTLD_DEFAULT, name.as_ptr());
        (!p.is_null()).then(|| std::mem::transmute::<*mut c_void, extern "C" fn() -> i32>(p))
    });
    f.is_some_and(|f| f() != 0)
}

const RTLD_DEFAULT: *mut c_void = -2isize as *mut c_void;
unsafe extern "C" {
    #[link_name = "dlsym"]
    fn libc_dlsym(handle: *mut c_void, symbol: *const std::ffi::c_char) -> *mut c_void;
}

pub fn reduce_motion() -> bool {
    autoreleasepool(|_| NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion())
}

static ON_WORKSPACE_ACTIVATE: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();
static ON_INPUT_SOURCE_CHANGE: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "CmdnudgeWorkspaceObserver"]
    struct WorkspaceObserver;

    impl WorkspaceObserver {
        #[unsafe(method(didActivate:))]
        fn did_activate(&self, _note: Option<&NSNotification>) {
            if let Some(f) = ON_WORKSPACE_ACTIVATE.get() {
                f();
            }
        }
    }
);

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "CmdnudgeInputSourceObserver"]
    struct InputSourceObserver;

    impl InputSourceObserver {
        #[unsafe(method(didChangeInputSource:))]
        fn did_change_input_source(&self, _note: Option<&NSNotification>) {
            if let Some(f) = ON_INPUT_SOURCE_CHANGE.get() {
                f();
            }
        }
    }
);

thread_local! {
    static WORKSPACE_OBSERVER: RefCell<Option<Retained<WorkspaceObserver>>> = const { RefCell::new(None) };
    static INPUT_SOURCE_OBSERVER: RefCell<Option<Retained<InputSourceObserver>>> = const { RefCell::new(None) };
}

/// Observe frontmost-app changes without polling; must be called on the main thread.
pub fn observe_workspace_activation(f: impl Fn() + Send + Sync + 'static) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    if ON_WORKSPACE_ACTIVATE.set(Box::new(f)).is_err() {
        return;
    }
    autoreleasepool(|_| {
        let obs: Retained<WorkspaceObserver> = unsafe { msg_send![WorkspaceObserver::alloc(mtm), init] };
        let center = NSWorkspace::sharedWorkspace().notificationCenter();
        unsafe {
            center.addObserver_selector_name_object(
                &obs,
                sel!(didActivate:),
                Some(NSWorkspaceDidActivateApplicationNotification),
                None,
            );
        }
        WORKSPACE_OBSERVER.with(|cell| {
            *cell.borrow_mut() = Some(obs);
        });
    });
}

/// Observe keyboard layout / input source changes without polling; must be called on the main thread.
pub fn observe_input_source_change(f: impl Fn() + Send + Sync + 'static) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    if ON_INPUT_SOURCE_CHANGE.set(Box::new(f)).is_err() {
        return;
    }
    autoreleasepool(|_| {
        let obs: Retained<InputSourceObserver> = unsafe { msg_send![InputSourceObserver::alloc(mtm), init] };
        let center = NSDistributedNotificationCenter::defaultCenter();
        unsafe {
            let name = &*(kTISNotifySelectedKeyboardInputSourceChanged as *const NSString);
            center.addObserver_selector_name_object(&obs, sel!(didChangeInputSource:), Some(name), None);
        }
        INPUT_SOURCE_OBSERVER.with(|cell| {
            *cell.borrow_mut() = Some(obs);
        });
    });
}

#[cfg(test)]
mod tests {
    /// The private symbol must still exist on the macOS this runs on; without it #24 never pauses.
    #[test]
    fn screen_watcher_symbol_resolves() {
        let p = unsafe { super::libc_dlsym(super::RTLD_DEFAULT, c"CGSIsScreenWatcherPresent".as_ptr()) };
        assert!(!p.is_null());
    }

    /// Manual: a real screen recording flips it (seen true on macOS 27, 2026-11-07). Ignored because
    /// `screencapture -V` can wait minutes for the recording permission on a locked or headless Mac.
    #[test]
    #[ignore]
    fn screen_watcher_follows_a_recording() {
        let out = std::env::temp_dir().join(format!("cmdnudge-share-{}.mov", std::process::id()));
        let mut rec = std::process::Command::new("screencapture").args(["-x", "-V", "3"]).arg(&out).spawn().unwrap();
        let seen = (0..20).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(150));
            super::screen_shared()
        });
        let _ = rec.wait();
        let _ = std::fs::remove_file(&out);
        assert!(seen);
    }

    #[repr(C)]
    struct MallocStatistics {
        blocks_in_use: u32,
        size_in_use: usize,
        max_size_in_use: usize,
        size_allocated: usize,
    }

    unsafe extern "C" {
        fn malloc_zone_statistics(zone: *mut std::ffi::c_void, stats: *mut MallocStatistics);
    }

    fn heap_stats() -> (u32, usize) {
        let mut stats = MallocStatistics {
            blocks_in_use: 0,
            size_in_use: 0,
            max_size_in_use: 0,
            size_allocated: 0,
        };
        unsafe { malloc_zone_statistics(std::ptr::null_mut(), &mut stats) };
        (stats.blocks_in_use, stats.size_in_use)
    }

    #[test]
    fn frontmost_app_does_not_leak_on_background_thread() {
        // Initialize the shared library before snapshotting process-wide malloc stats so
        // concurrent tests calling library::get() don't skew the delta.
        let _ = crate::library::get();
        let (block_delta, byte_delta) = std::thread::spawn(|| {
            for _ in 0..50 {
                std::hint::black_box(super::frontmost_app());
            }
            let (before_blocks, before_bytes) = heap_stats();
            for _ in 0..100_000 {
                std::hint::black_box(super::frontmost_app());
            }
            let (after_blocks, after_bytes) = heap_stats();
            (
                after_blocks.saturating_sub(before_blocks),
                after_bytes.saturating_sub(before_bytes),
            )
        })
        .join()
        .unwrap();

        assert!(
            byte_delta < 2 * 1024 * 1024 && block_delta < 10_000,
            "autoreleasepool leak detected: +{byte_delta} bytes, +{block_delta} blocks"
        );
    }
}
