//! AppKit owns the standard window buttons and window effects. The winit
//! content view stays first responder, even on systems with native Liquid Glass.
//! Design references: Folio's transparent backdrop and SuiLeaf's compact toolbar.

use objc2::{
    AnyThread, MainThreadMarker, MainThreadOnly, available, define_class, ffi, msg_send,
    rc::{Allocated, Retained},
    runtime::{AnyClass, AnyObject, Sel},
    sel,
};
use objc2_app_kit::{
    NSApplication, NSAutoresizingMaskOptions as Mask, NSEventModifierFlags as Mods, NSImage,
    NSMenu, NSMenuItem, NSTitlebarSeparatorStyle, NSToolbar, NSToolbarDisplayMode, NSView,
    NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectView, NSWindow,
    NSWindowDidExitFullScreenNotification, NSWindowOrderingMode, NSWindowStyleMask,
    NSWindowTabbingMode, NSWindowToolbarStyle, NSWindowWillEnterFullScreenNotification,
    NSWorkspace,
};
use objc2_foundation::{
    NSData, NSNotification, NSNotificationCenter, NSPoint, NSRect, NSString, ns_string,
};
use winit::{
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::Window,
};

pub(super) fn icon(bytes: &[u8]) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    if let Some(icon) = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(bytes)) {
        let app = NSApplication::sharedApplication(mtm);
        // SAFETY: AppKit gets a non-nil NSImage on the main thread.
        unsafe { app.setApplicationIconImage(Some(&icon)) };
    }
}

pub(super) fn reduce_motion() -> bool {
    if MainThreadMarker::new().is_none() || !available!(macos = 10.12) {
        return false;
    }
    // SAFETY: This read-only NSWorkspace property is available on macOS
    // 10.12 and later. Query only on the main thread, outside the paint loop.
    unsafe {
        msg_send![
            &*NSWorkspace::sharedWorkspace(),
            accessibilityDisplayShouldReduceMotion
        ]
    }
}

pub(super) fn setup(window: &Window) {
    let (Some(mtm), Ok(handle)) = (MainThreadMarker::new(), window.window_handle()) else {
        return;
    };
    let RawWindowHandle::AppKit(raw) = handle.as_raw() else {
        return;
    };
    // SAFETY: winit lends a live NSView on its main thread for the lifetime
    // of the window handle. No raw pointer is stored after setup.
    let view = unsafe { raw.ns_view.cast::<NSView>().as_ref() };
    let Some(win) = view.window() else { return };
    if available!(macos = 10.12) {
        win.setTabbingMode(NSWindowTabbingMode::Disallowed);
    }
    if available!(macos = 11.0) {
        install_toolbar(mtm, &win);
    }
    fit_window(&win);
    install_backdrop(mtm, view);
    install_menus(mtm);
}

fn fit_window(win: &NSWindow) {
    // SAFETY: NSWindow.screen returns a borrowed NSScreen on this thread.
    // visibleFrame is a CGRect measured in screen points excluding Dock/menu.
    let available: NSRect = unsafe {
        let screen: *mut AnyObject = msg_send![win, screen];
        if screen.is_null() {
            return;
        }
        msg_send![screen, visibleFrame]
    };
    let mut frame = win.frame();
    let width = available.size.width;
    let height = available.size.height;
    frame.size.width = frame.size.width.min((width - 30.).max(980.));
    frame.size.height = frame.size.height.min((height - 22.).max(660.));
    frame.origin.x = available.origin.x + ((width - frame.size.width) * 0.5).round();
    frame.origin.y = available.origin.y + ((height - frame.size.height) * 0.5).round();
    win.setFrame_display(frame, false);
}

define_class!(
    // SAFETY: The subclass adds no ivars or ownership requirements. Observers
    // are scoped to the NSWindow retaining this toolbar, on the main thread.
    #[unsafe(super = NSToolbar)]
    #[name = "ApiKitUnifiedToolbar"]
    struct UnifiedToolbar;
    impl UnifiedToolbar {
        #[unsafe(method(apiKitEnterFullScreen:))]
        fn enter(&self, note: &NSNotification) {
            if let Some(win) = note.object().and_then(|o| o.downcast::<NSWindow>().ok())
                && win.toolbar().is_some_and(|bar| std::ptr::eq(&*bar, &**self))
            {
                win.setToolbar(None);
            }
        }
        #[unsafe(method(apiKitLeaveFullScreen:))]
        fn leave(&self, note: &NSNotification) {
            if let Some(win) = note.object().and_then(|o| o.downcast::<NSWindow>().ok())
                && win.toolbar().is_none()
            {
                win.setToolbar(Some(self));
                if let Some(view) = win.contentView() {
                    view.setNeedsDisplay(true);
                }
            }
        }
    }
);

fn install_toolbar(mtm: MainThreadMarker, win: &NSWindow) {
    // AppKit's compact toolbar centers the standard window buttons in the
    // 42 pt CPUI header. Leave it empty to pass clicks through to the canvas.
    // Detach it in full screen to avoid a second toolbar above that header.
    static TOOLBAR_KEY: u8 = 0;
    let key = std::ptr::addr_of!(TOOLBAR_KEY).cast();
    let raw_win = std::ptr::from_ref(win).cast::<AnyObject>();
    win.setTitlebarSeparatorStyle(NSTitlebarSeparatorStyle::None);
    win.setToolbarStyle(NSWindowToolbarStyle::UnifiedCompact);
    // SAFETY: The association key has a unique static address. Only AppKit's
    // main thread installs the toolbar or delivers its NSNotification actions.
    unsafe {
        if win.toolbar().is_some() || !ffi::objc_getAssociatedObject(raw_win, key).is_null() {
            return;
        }
        let bar: Retained<UnifiedToolbar> = msg_send![
            UnifiedToolbar::alloc(mtm),
            initWithIdentifier: ns_string!("dev.apikit.workbench")
        ];
        bar.setDisplayMode(NSToolbarDisplayMode::IconOnly);
        bar.setAllowsUserCustomization(false);
        ffi::objc_setAssociatedObject(
            raw_win.cast_mut(),
            key,
            Retained::as_ptr(&bar).cast::<AnyObject>().cast_mut(),
            ffi::OBJC_ASSOCIATION_RETAIN_NONATOMIC,
        );
        let center = NSNotificationCenter::defaultCenter();
        center.addObserver_selector_name_object(
            &bar,
            sel!(apiKitEnterFullScreen:),
            Some(NSWindowWillEnterFullScreenNotification),
            Some(win),
        );
        center.addObserver_selector_name_object(
            &bar,
            sel!(apiKitLeaveFullScreen:),
            Some(NSWindowDidExitFullScreenNotification),
            Some(win),
        );
        if !win.styleMask().contains(NSWindowStyleMask::FullScreen) {
            win.setToolbar(Some(&bar));
        }
    }
}

define_class!(
    // SAFETY: The material view is purely decorative. Returning nil from
    // hitTest: keeps mouse, wheel, drag and focus events on winit's NSView.
    #[unsafe(super = NSVisualEffectView)]
    #[name = "ApiKitBackdrop"]
    struct Backdrop;
    impl Backdrop {
        #[unsafe(method_id(hitTest:))]
        fn hit_test(&self, _point: NSPoint) -> Option<Retained<NSView>> { None }
    }
);

fn install_backdrop(mtm: MainThreadMarker, parent: &NSView) {
    let mask = Mask::ViewWidthSizable | Mask::ViewHeightSizable;
    // SAFETY: Backdrop inherits the NSView designated initializer. The
    // returned retained view is owned by the parent after addSubview.
    let backdrop: Retained<Backdrop> =
        unsafe { msg_send![Backdrop::alloc(mtm), initWithFrame: parent.bounds()] };
    backdrop.setWantsLayer(true);
    backdrop.setAutoresizingMask(mask);
    backdrop.setMaterial(NSVisualEffectMaterial::Popover);
    backdrop.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
    // SAFETY: Both properties are public AppKit accessibility APIs. Honor
    // system preferences by leaving the adaptive visual-effect view alone.
    let simple: bool = unsafe {
        let () = msg_send![&*backdrop, setAccessibilityElement: false];
        let ws = NSWorkspace::sharedWorkspace();
        let reduce: bool = msg_send![&*ws, accessibilityDisplayShouldReduceTransparency];
        let contrast: bool = msg_send![&*ws, accessibilityDisplayShouldIncreaseContrast];
        reduce || contrast
    };
    if !simple && let Some(glass_class) = AnyClass::get(c"NSGlassEffectView") {
        // SAFETY: Resolve the newer NSView subclass dynamically so the app
        // can still load on older macOS. Only a plain, empty NSView is put
        // into the glass, leaving winit's canvas and responder chain intact.
        unsafe {
            let raw: Allocated<NSView> = msg_send![glass_class, alloc];
            let glass = NSView::initWithFrame(raw, backdrop.bounds());
            let empty = NSView::initWithFrame(NSView::alloc(mtm), glass.bounds());
            empty.setAutoresizingMask(mask);
            glass.setAutoresizingMask(mask);
            let () = msg_send![&*glass, setStyle: 1isize]; // NSGlassEffectViewStyleClear
            let () = msg_send![&*glass, setContentView: &*empty];
            backdrop.addSubview(&glass);
        }
    }
    parent.addSubview_positioned_relativeTo(&backdrop, NSWindowOrderingMode::Below, None);
}

fn install_menus(mtm: MainThreadMarker) {
    // Keep all edit, tab and request shortcuts with the focused CPUI control.
    let app = NSApplication::sharedApplication(mtm);
    let bar = NSMenu::new(mtm);
    let submenu = |title: &str| {
        let item = NSMenuItem::new(mtm);
        let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title));
        item.setTitle(&NSString::from_str(title));
        item.setSubmenu(Some(&menu));
        bar.addItem(&item);
        menu
    };
    let action = |menu: &NSMenu, title: &str, selector: Sel, key: &str, extra: Mods| {
        // SAFETY: All selectors below are standard single-sender AppKit
        // actions, resolved along the current main-window responder chain.
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str(title),
                Some(selector),
                &NSString::from_str(key),
            )
        };
        item.setKeyEquivalentModifierMask(Mods::Command | extra);
        menu.addItem(&item);
    };
    let menu = submenu("ApiKit");
    action(
        &menu,
        "关于 ApiKit",
        sel!(orderFrontStandardAboutPanel:),
        "",
        Mods::empty(),
    );
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    let services = NSMenu::new(mtm);
    let services_item = NSMenuItem::new(mtm);
    services_item.setTitle(ns_string!("服务"));
    services_item.setSubmenu(Some(&services));
    menu.addItem(&services_item);
    app.setServicesMenu(Some(&services));
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    action(&menu, "隐藏 ApiKit", sel!(hide:), "h", Mods::empty());
    action(
        &menu,
        "隐藏其他",
        sel!(hideOtherApplications:),
        "h",
        Mods::Option,
    );
    action(
        &menu,
        "显示全部",
        sel!(unhideAllApplications:),
        "",
        Mods::empty(),
    );
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    action(&menu, "退出 ApiKit", sel!(terminate:), "q", Mods::empty());

    let window = submenu("窗口");
    action(
        &window,
        "最小化",
        sel!(performMiniaturize:),
        "m",
        Mods::empty(),
    );
    action(&window, "缩放", sel!(performZoom:), "", Mods::empty());
    action(
        &window,
        "切换全屏",
        sel!(toggleFullScreen:),
        "f",
        Mods::Control,
    );
    window.addItem(&NSMenuItem::separatorItem(mtm));
    action(
        &window,
        "前置全部窗口",
        sel!(arrangeInFront:),
        "",
        Mods::empty(),
    );
    app.setWindowsMenu(Some(&window));
    app.setMainMenu(Some(&bar));
}
