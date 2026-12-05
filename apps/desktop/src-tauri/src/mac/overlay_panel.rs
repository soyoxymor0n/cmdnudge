//! Native hold-Command shortcut overlay (#44): a reusable non-activating NSPanel so showing
//! shortcuts while Command is held needs zero WKWebView processes.

use crate::overlay::{Row, MAX_ROWS};
use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::AnyObject;
use objc2::{msg_send, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSFont, NSPanel, NSScreen, NSTextField, NSVisualEffectBlendingMode,
    NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView, NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use std::cell::RefCell;

struct OverlayPanel {
    panel: Retained<NSPanel>,
    header: Retained<NSTextField>,
    empty: Retained<NSTextField>,
    rows: Vec<(Retained<NSTextField>, Retained<NSTextField>)>,
}

thread_local! {
    static OVERLAY: RefCell<Option<OverlayPanel>> = const { RefCell::new(None) };
}

fn label(mtm: MainThreadMarker) -> Retained<NSTextField> {
    let l = NSTextField::labelWithString(&NSString::from_str(""), mtm);
    l.setSelectable(false);
    l
}

fn build(mtm: MainThreadMarker) -> OverlayPanel {
    let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(320.0, 200.0));
    let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
        NSPanel::alloc(mtm),
        rect,
        NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
        NSBackingStoreType::Buffered,
        false,
    );
    unsafe { panel.setReleasedWhenClosed(false) };
    panel.setFloatingPanel(true);
    panel.setBecomesKeyOnlyIfNeeded(true);
    panel.setHidesOnDeactivate(false);
    panel.setLevel(25); // NSStatusWindowLevel: above normal and floating windows
    panel.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::IgnoresCycle,
    );
    panel.setIgnoresMouseEvents(true);
    panel.setOpaque(false);
    panel.setBackgroundColor(Some(&NSColor::clearColor()));
    panel.setHasShadow(true);

    let effect = NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(mtm), rect);
    effect.setMaterial(NSVisualEffectMaterial::Popover);
    effect.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
    effect.setState(NSVisualEffectState::Active);
    effect.setWantsLayer(true);
    unsafe {
        let layer: Option<Retained<AnyObject>> = msg_send![&*effect, layer];
        if let Some(layer) = layer {
            let _: () = msg_send![&*layer, setCornerRadius: 12.0f64];
            let _: () = msg_send![&*layer, setMasksToBounds: true];
        }
    }
    panel.setContentView(Some(&effect));

    let header = label(mtm);
    header.setFont(Some(&NSFont::systemFontOfSize_weight(12.5, 0.25)));
    header.setTextColor(Some(&NSColor::secondaryLabelColor()));
    effect.addSubview(&header);

    let empty = label(mtm);
    empty.setStringValue(&NSString::from_str("No Mac shortcuts in the library for this app yet."));
    empty.setFont(Some(&NSFont::systemFontOfSize(13.0)));
    empty.setTextColor(Some(&NSColor::secondaryLabelColor()));
    empty.sizeToFit();
    empty.setHidden(true);
    effect.addSubview(&empty);

    let mut rows = Vec::with_capacity(MAX_ROWS);
    let label_font = NSFont::systemFontOfSize(13.0);
    let chord_font = NSFont::monospacedSystemFontOfSize_weight(12.0, 0.23);
    for _ in 0..MAX_ROWS {
        let l = label(mtm);
        l.setFont(Some(&label_font));
        l.setTextColor(Some(&NSColor::labelColor()));
        l.setHidden(true);
        let k = label(mtm);
        k.setFont(Some(&chord_font));
        k.setTextColor(Some(&NSColor::secondaryLabelColor()));
        k.setHidden(true);
        effect.addSubview(&l);
        effect.addSubview(&k);
        rows.push((l, k));
    }

    OverlayPanel { panel, header, empty, rows }
}

/// Shows the overlay centered on the main screen. Must run on the main thread.
pub fn show(app_name: &str, rows: &[Row]) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    autoreleasepool(|_| {
        OVERLAY.with(|cell| {
            let mut cell = cell.borrow_mut();
            let o = cell.get_or_insert_with(|| build(mtm));

            o.header.setStringValue(&NSString::from_str(&format!("{app_name} · Mac shortcuts")));
            o.header.sizeToFit();

            let count = rows.len().min(o.rows.len());
            let (pad_x, pad_y, head_gap, row_gap, col_gap) = (16.0, 14.0, 10.0, 6.0, 24.0);

            let mut body_w = 0.0f64;
            let mut body_h = 0.0f64;
            if count == 0 {
                o.empty.setHidden(false);
                o.empty.sizeToFit();
                let sz = o.empty.frame().size;
                body_w = sz.width;
                body_h = sz.height;
                for (l, k) in &o.rows {
                    l.setHidden(true);
                    k.setHidden(true);
                }
            } else {
                o.empty.setHidden(true);
                for (i, (l, k)) in o.rows.iter().enumerate() {
                    if i < count {
                        l.setStringValue(&NSString::from_str(&rows[i].label));
                        l.sizeToFit();
                        l.setHidden(false);
                        k.setStringValue(&NSString::from_str(&rows[i].chord));
                        k.sizeToFit();
                        k.setHidden(false);
                        let ls = l.frame().size;
                        let ks = k.frame().size;
                        body_w = body_w.max(ls.width + col_gap + ks.width);
                        body_h += ls.height.max(ks.height);
                        if i + 1 < count {
                            body_h += row_gap;
                        }
                    } else {
                        l.setHidden(true);
                        k.setHidden(true);
                    }
                }
            }

            let hs = o.header.frame().size;
            let w = (hs.width.max(body_w) + pad_x * 2.0).max(260.0).ceil();
            let h = (pad_y * 2.0 + hs.height + head_gap + body_h).ceil();

            let mut y = h - pad_y - hs.height;
            o.header.setFrameOrigin(NSPoint::new(pad_x, y));

            if count == 0 {
                o.empty.setFrameOrigin(NSPoint::new(pad_x, pad_y));
            } else {
                y -= head_gap;
                for (l, k) in o.rows.iter().take(count) {
                    let ls = l.frame().size;
                    let ks = k.frame().size;
                    let rh = ls.height.max(ks.height);
                    y -= rh;
                    l.setFrameOrigin(NSPoint::new(pad_x, y + (rh - ls.height) / 2.0));
                    k.setFrameOrigin(NSPoint::new(w - pad_x - ks.width, y + (rh - ks.height) / 2.0));
                    y -= row_gap;
                }
            }

            let vf = NSScreen::mainScreen(mtm)
                .map(|s| s.visibleFrame())
                .unwrap_or(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1440.0, 900.0)));
            let fx = vf.origin.x + (vf.size.width - w) / 2.0;
            let fy = vf.origin.y + (vf.size.height - h) / 2.0;
            o.panel.setFrame_display(NSRect::new(NSPoint::new(fx, fy), NSSize::new(w, h)), true);
            o.panel.orderFrontRegardless();
            o.panel.invalidateShadow();
        });
    });
}

/// Hides the overlay panel if it has been created. Must run on the main thread.
pub fn hide() {
    autoreleasepool(|_| {
        OVERLAY.with(|cell| {
            if let Some(o) = cell.borrow().as_ref() {
                o.panel.orderOut(None);
            }
        });
    });
}
