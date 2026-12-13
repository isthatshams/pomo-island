//! The Dynamic-Island style window.
//!
//! The Tauri window is converted into a non-activating `NSPanel` (like Spotlight/Raycast):
//! it can take keyboard input *without* stealing activation from the app you're working in,
//! so when it closes your typing goes straight back to where it was.
//! It floats above the menu bar, on every Space, including over full-screen apps.

use serde::Serialize;
use tauri::{AppHandle, Manager, WebviewWindow};

#[derive(Serialize, Clone, Copy, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Geometry {
    pub has_notch: bool,
    pub notch_width: f64,
    /// notch height, or menu-bar height on screens without a notch
    pub top_inset: f64,
    pub screen_width: f64,
}

/// A rectangle in global CoreGraphics coordinates (origin = top-left of the primary display).
#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    fn contains(&self, px: f64, py: f64, pad: f64) -> bool {
        px >= self.x - pad && px <= self.x + self.w + pad && py >= self.y - pad && py <= self.y + self.h + pad
    }
}

/// Where the island currently is (`visible`), and the hot zone at the notch that reveals it (`zone`).
struct HoverRects {
    visible: Option<Rect>,
    zone: Option<Rect>,
}
static HOVER: std::sync::Mutex<HoverRects> = std::sync::Mutex::new(HoverRects { visible: None, zone: None });

/// Run `f` on the main thread and wait for its result (AppKit is main-thread only).
#[cfg(target_os = "macos")]
fn on_main<R: Send + 'static>(app: &AppHandle, f: impl FnOnce() -> R + Send + 'static) -> Option<R> {
    if objc2::MainThreadMarker::new().is_some() {
        return Some(f());
    }
    let (tx, rx) = std::sync::mpsc::channel();
    app.run_on_main_thread(move || {
        let _ = tx.send(f());
    })
    .ok()?;
    rx.recv().ok()
}

#[cfg(target_os = "macos")]
mod mac {
    use super::Geometry;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, Bool};
    use objc2::{ClassType, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
    use objc2_app_kit::{
        NSPanel, NSResponder, NSScreen, NSSound, NSView, NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask,
    };
    use objc2_foundation::{NSObject, NSPoint, NSRect, NSSize, NSString};
    use tauri::WebviewWindow;

    define_class!(
        // A panel that is allowed to become key (receive typing) while borderless.
        #[unsafe(super(NSPanel, NSWindow, NSResponder, NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "PomoIslandPanel"]
        pub struct IslandPanel;

        impl IslandPanel {
            #[unsafe(method(canBecomeKeyWindow))]
            fn can_become_key_window(&self) -> bool {
                true
            }
            #[unsafe(method(canBecomeMainWindow))]
            fn can_become_main_window(&self) -> bool {
                false
            }
        }
    );

    /// Above the menu bar (NSMainMenuWindowLevel = 24, NSStatusWindowLevel = 25).
    const ISLAND_LEVEL: isize = 27;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGPoint {
        x: f64,
        y: f64,
    }
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventCreate(source: *const std::ffi::c_void) -> *mut std::ffi::c_void;
        fn CGEventGetLocation(event: *mut std::ffi::c_void) -> CGPoint;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(cf: *const std::ffi::c_void);
    }

    /// Pointer position in global CG coordinates. Thread-safe and cheap.
    pub fn mouse() -> Option<(f64, f64)> {
        unsafe {
            let ev = CGEventCreate(std::ptr::null());
            if ev.is_null() {
                return None;
            }
            let p = CGEventGetLocation(ev);
            CFRelease(ev);
            Some((p.x, p.y))
        }
    }

    fn primary_height(mtm: MainThreadMarker) -> f64 {
        NSScreen::screens(mtm).firstObject().map(|s| s.frame().size.height).unwrap_or(0.0)
    }

    /// Cocoa (bottom-left origin) → CG (top-left origin).
    fn to_cg(mtm: MainThreadMarker, r: NSRect) -> super::Rect {
        let ph = primary_height(mtm);
        super::Rect { x: r.origin.x, y: ph - (r.origin.y + r.size.height), w: r.size.width, h: r.size.height }
    }

    /// Recompute the hot zone: the notch itself (a little wider), or a thin strip at the top centre.
    pub fn update_zone() {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let Some(screen) = target_screen(mtm) else { return };
        let f = screen.frame();
        let g = geometry();
        let (w, h) = if g.has_notch { (g.notch_width + 24.0, g.top_inset) } else { (260.0, 4.0) };
        let zone = NSRect::new(
            NSPoint::new(f.origin.x + (f.size.width - w) / 2.0, f.origin.y + f.size.height - h),
            NSSize::new(w, h),
        );
        super::HOVER.lock().unwrap().zone = Some(to_cg(mtm, zone));
    }

    pub fn ns_window(win: &WebviewWindow) -> Option<&'static NSWindow> {
        let ptr = win.ns_window().ok()? as *mut NSWindow;
        if ptr.is_null() {
            return None;
        }
        Some(unsafe { &*ptr })
    }

    pub fn configure(win: &WebviewWindow) {
        let Some(w) = ns_window(win) else { return };
        unsafe {
            // Swap the window's class to our NSPanel subclass.
            let obj = w as *const NSWindow as *mut AnyObject;
            let cls: &AnyClass = IslandPanel::class();
            objc2::ffi::object_setClass(obj, cls);

            let panel: &NSPanel = &*(obj as *const NSPanel);
            panel.setStyleMask(NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel);
            panel.setFloatingPanel(true);
            panel.setBecomesKeyOnlyIfNeeded(false);
            panel.setHidesOnDeactivate(false);
            // Cmd+H hides the app; the island must stay, or check-ins never show.
            panel.setCanHide(false);
            panel.setWorksWhenModal(true);
            panel.setLevel(ISLAND_LEVEL);
            panel.setCollectionBehavior(
                NSWindowCollectionBehavior::CanJoinAllSpaces
                    | NSWindowCollectionBehavior::Stationary
                    | NSWindowCollectionBehavior::FullScreenAuxiliary
                    | NSWindowCollectionBehavior::IgnoresCycle,
            );
            panel.setHasShadow(false);
            panel.setMovable(false);
            panel.setOpaque(false);

            // AppKit quirk: adding NonactivatingPanel after the window exists doesn't update the
            // window-server tag that lets the panel take keys while another app stays active.
            let prevents = sel!(_setPreventsActivation:);
            let responds: bool = msg_send![panel, respondsToSelector: prevents];
            if responds {
                let _: () = msg_send![panel, _setPreventsActivation: Bool::YES];
            }
        }
    }

    /// Find the WKWebView inside the window so it can receive keyboard focus.
    fn find_webview(view: &NSView) -> Option<Retained<NSView>> {
        let name = view.class().name().to_string_lossy().to_string();
        if name.contains("WKWebView") || name.contains("WryWebView") {
            return Some(unsafe { Retained::retain(view as *const NSView as *mut NSView) }.unwrap());
        }
        for sub in view.subviews().iter() {
            if let Some(found) = find_webview(&sub) {
                return Some(found);
            }
        }
        None
    }

    fn target_screen(mtm: MainThreadMarker) -> Option<Retained<NSScreen>> {
        NSScreen::mainScreen(mtm).or_else(|| NSScreen::screens(mtm).firstObject())
    }

    pub fn geometry() -> Geometry {
        let Some(mtm) = MainThreadMarker::new() else { return Geometry::default() };
        let Some(screen) = target_screen(mtm) else { return Geometry::default() };
        let frame = screen.frame();
        let visible = screen.visibleFrame();
        let insets = screen.safeAreaInsets();
        if insets.top > 0.0 {
            let l = screen.auxiliaryTopLeftArea();
            let r = screen.auxiliaryTopRightArea();
            Geometry {
                has_notch: true,
                notch_width: (frame.size.width - l.size.width - r.size.width).max(0.0),
                top_inset: insets.top,
                screen_width: frame.size.width,
            }
        } else {
            let menu_bar = (frame.origin.y + frame.size.height) - (visible.origin.y + visible.size.height);
            Geometry {
                has_notch: false,
                notch_width: 0.0,
                top_inset: if menu_bar > 0.0 { menu_bar } else { 24.0 },
                screen_width: frame.size.width,
            }
        }
    }

    /// Place the panel flush with the top edge, centred, and show it.
    pub fn layout(win: &WebviewWindow, width: f64, height: f64, focus: bool) {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let Some(w) = ns_window(win) else { return };
        let Some(screen) = target_screen(mtm) else { return };
        let f = screen.frame();
        let x = (f.origin.x + (f.size.width - width) / 2.0).round();
        let y = f.origin.y + f.size.height - height;
        let frame = NSRect::new(NSPoint::new(x, y), NSSize::new(width, height));
        w.setFrame_display(frame, true);
        super::HOVER.lock().unwrap().visible = Some(to_cg(mtm, frame));
        if focus {
            w.makeKeyAndOrderFront(None);
            if let Some(web) = w.contentView().and_then(|cv| find_webview(&cv)) {
                w.makeFirstResponder(Some(&web));
            }
            if cfg!(debug_assertions) {
                eprintln!("[island] focus requested: isKey={} styleMask={:?}", w.isKeyWindow(), w.styleMask());
            }
        } else {
            w.orderFrontRegardless();
        }
    }

    pub fn hide(win: &WebviewWindow) {
        if let Some(w) = ns_window(win) {
            w.orderOut(None);
        }
        super::HOVER.lock().unwrap().visible = None;
    }

    pub fn release_focus(win: &WebviewWindow) {
        if let Some(w) = ns_window(win) {
            w.resignKeyWindow();
        }
    }

    pub fn play_sound(name: &str) {
        if let Some(sound) = NSSound::soundNamed(&NSString::from_str(name)) {
            sound.play();
        }
    }
}

/// Linux and other non-macOS desktops: a plain always-on-top, borderless window placed at the
/// top centre of the primary monitor. No notch, no non-activating panel; on Wayland the
/// compositor may ignore the requested position. Coordinates here are physical pixels.
#[cfg(not(target_os = "macos"))]
mod generic {
    use super::{Geometry, HOVER, Rect};
    use tauri::{AppHandle, LogicalSize, Monitor, PhysicalPosition, WebviewWindow};

    fn monitor(app: &AppHandle) -> Option<Monitor> {
        app.primary_monitor().ok().flatten().or_else(|| app.available_monitors().ok()?.into_iter().next())
    }

    pub fn geometry(app: &AppHandle) -> Geometry {
        let Some(m) = monitor(app) else { return Geometry::default() };
        let scale = m.scale_factor();
        let bar = (m.work_area().position.y - m.position().y).max(0) as f64 / scale;
        Geometry {
            has_notch: false,
            notch_width: 0.0,
            top_inset: if bar > 0.0 { bar } else { 24.0 },
            screen_width: m.size().width as f64 / scale,
        }
    }

    pub fn update_zone(app: &AppHandle) {
        let Some(m) = monitor(app) else { return };
        let scale = m.scale_factor();
        let (w, h) = (260.0 * scale, 4.0 * scale);
        let (mx, my) = (m.position().x as f64, m.position().y as f64);
        HOVER.lock().unwrap().zone = Some(Rect { x: mx + (m.size().width as f64 - w) / 2.0, y: my, w, h });
    }

    pub fn mouse(app: &AppHandle) -> Option<(f64, f64)> {
        app.cursor_position().ok().map(|p| (p.x, p.y))
    }

    pub fn layout(app: &AppHandle, win: &WebviewWindow, width: f64, height: f64, focus: bool) {
        let Some(m) = monitor(app) else { return };
        let scale = m.scale_factor();
        let (pw, ph) = (width * scale, height * scale);
        let x = (m.position().x as f64 + (m.size().width as f64 - pw) / 2.0).round();
        let y = m.position().y as f64;
        let _ = win.set_size(LogicalSize::new(width, height));
        let _ = win.set_position(PhysicalPosition::new(x as i32, y as i32));
        let _ = win.set_always_on_top(true);
        let _ = win.show();
        if focus {
            let _ = win.set_focus();
        }
        HOVER.lock().unwrap().visible = Some(Rect { x, y, w: pw, h: ph });
    }

    pub fn hide(win: &WebviewWindow) {
        let _ = win.hide();
        HOVER.lock().unwrap().visible = None;
    }
}

fn island(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window("island")
}

pub fn configure(win: &WebviewWindow) {
    #[cfg(target_os = "macos")]
    mac::configure(win);
}

pub fn geometry(app: &AppHandle) -> Geometry {
    #[cfg(target_os = "macos")]
    {
        return on_main(app, mac::geometry).unwrap_or_default();
    }
    #[cfg(not(target_os = "macos"))]
    generic::geometry(app)
}

pub fn layout(app: &AppHandle, width: f64, height: f64, focus: bool) {
    let Some(win) = island(app) else { return };
    #[cfg(target_os = "macos")]
    {
        let _ = on_main(app, move || mac::layout(&win, width, height, focus));
    }
    #[cfg(not(target_os = "macos"))]
    generic::layout(app, &win, width, height, focus);
}

pub fn hide(app: &AppHandle) {
    let Some(win) = island(app) else { return };
    #[cfg(target_os = "macos")]
    {
        let _ = on_main(app, move || mac::hide(&win));
    }
    #[cfg(not(target_os = "macos"))]
    generic::hide(&win);
}

pub fn release_focus(app: &AppHandle) {
    let Some(win) = island(app) else { return };
    #[cfg(target_os = "macos")]
    {
        let _ = on_main(app, move || mac::release_focus(&win));
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (app, win);
}

pub fn play_sound(app: &AppHandle, name: &'static str) {
    #[cfg(target_os = "macos")]
    {
        let _ = app.run_on_main_thread(move || mac::play_sound(name));
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (app, name);
}

/// Watches the pointer and emits `island:hover` (bool) whenever it enters/leaves the island
/// (or, while hidden, the notch hot zone). Polling at ~16 Hz costs next to nothing and works
/// regardless of which app is active.
pub fn spawn_hover_watch(app: AppHandle) {
    std::thread::Builder::new()
        .name("pomo-hover".into())
        .spawn(move || {
            use tauri::Emitter;
            let mut inside = false;
            let mut n: u32 = 0;
            loop {
                if n % 16 == 0 {
                    #[cfg(target_os = "macos")]
                    let _ = app.run_on_main_thread(mac::update_zone);
                    #[cfg(not(target_os = "macos"))]
                    generic::update_zone(&app);
                }
                n = n.wrapping_add(1);
                #[cfg(target_os = "macos")]
                let pos = mac::mouse();
                #[cfg(not(target_os = "macos"))]
                let pos = generic::mouse(&app);
                if let Some((x, y)) = pos {
                    let now = {
                        let h = HOVER.lock().unwrap();
                        match (h.visible, h.zone) {
                            (Some(r), _) => r.contains(x, y, 2.0),
                            (None, Some(z)) => z.contains(x, y, 0.0),
                            _ => false,
                        }
                    };
                    if now != inside {
                        inside = now;
                        let _ = app.emit("island:hover", inside);
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(60));
            }
        })
        .expect("spawn hover thread");
}
