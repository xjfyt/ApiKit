//! Platform chrome and hit testing. All coordinates in this module are points
//! (logical pixels). The actual workbench is rendered by CPUI on both platforms.

use winit::{
    dpi::LogicalSize,
    window::{ResizeDirection, Window, WindowAttributes},
};

#[cfg(target_os = "macos")]
mod macos;

pub fn attributes() -> WindowAttributes {
    let attrs = Window::default_attributes()
        .with_title("ApiKit")
        .with_inner_size(LogicalSize::new(1350.0, 820.0))
        .with_min_inner_size(LogicalSize::new(980.0, 660.0));

    #[cfg(target_os = "macos")]
    let attrs = {
        use winit::platform::macos::WindowAttributesExtMacOS;
        attrs
            .with_transparent(true)
            .with_title_hidden(true)
            .with_titlebar_transparent(true)
            .with_titlebar_buttons_hidden(false)
            .with_fullsize_content_view(true)
            .with_movable_by_window_background(false)
    };
    #[cfg(windows)]
    let attrs = {
        use winit::platform::windows::{CornerPreference, WindowAttributesExtWindows};
        attrs
            .with_decorations(false)
            .with_undecorated_shadow(true)
            .with_corner_preference(CornerPreference::Round)
    };
    attrs
}

/// Called once just after creating the window, before its first paint.
pub fn setup(_window: &Window) {
    #[cfg(target_os = "macos")]
    macos::setup(_window);
}

/// Set the Dock icon when launching directly via Cargo without an app bundle.
/// Windows uses the RGBA icon on the winit window.
pub fn icon(_bytes: &[u8]) {
    #[cfg(target_os = "macos")]
    macos::icon(_bytes);
}

/// Default for a new profile. An explicit in-app preference takes precedence.
pub fn reduce_motion() -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::reduce_motion()
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
        };
        let mut enabled = 1i32;
        // SAFETY: SPI_GETCLIENTAREAANIMATION requires a writable BOOL pointer.
        // The storage outlives the call, which neither retains it nor writes
        // any system settings. Default to normal motion if the query fails.
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                std::ptr::from_mut(&mut enabled).cast(),
                0,
            )
        };
        ok != 0 && enabled == 0
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        false
    }
}

/// Hit testing is only needed for the undecorated Windows surface.
pub fn resize_edge(_window: &Window, _x: f32, _y: f32) -> Option<ResizeDirection> {
    #[cfg(windows)]
    if _window.is_resizable() && !_window.is_maximized() && _window.fullscreen().is_none() {
        let size = _window
            .inner_size()
            .to_logical::<f32>(_window.scale_factor());
        return edge(size.width, size.height, _x, _y);
    }
    None
}

#[cfg(any(windows, test))]
fn edge(width: f32, height: f32, x: f32, y: f32) -> Option<ResizeDirection> {
    use ResizeDirection::*;
    const GRIP: f32 = 5.0;
    const CORNER: f32 = 12.0;
    if !(0.0..width).contains(&x) || !(0.0..height).contains(&y) {
        return None;
    }
    let (left, right, top, bottom) = (x, width - x, y, height - y);
    if left.min(right).min(top).min(bottom) >= GRIP {
        return None;
    }
    Some(
        match (left < CORNER, right < CORNER, top < CORNER, bottom < CORNER) {
            (true, _, true, _) => NorthWest,
            (_, true, true, _) => NorthEast,
            (true, _, _, true) => SouthWest,
            (_, true, _, true) => SouthEast,
            (true, _, _, _) => West,
            (_, true, _, _) => East,
            (_, _, true, _) => North,
            _ => South,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::{ResizeDirection::*, edge};

    #[test]
    fn windows_resize_grips_leave_control_interiors_clickable() {
        for (x, y, expected) in [
            (0.0, 8.0, NorthWest),
            (979.5, 10.5, NorthEast),
            (11.5, 656.0, SouthWest),
            (976.0, 655.5, SouthEast),
            (1.25, 42.0, West),
            (979.0, 18.0, East),
            (200.0, 4.5, North),
            (566.0, 657.0, South),
        ] {
            assert_eq!(edge(980.0, 660.0, x, y), Some(expected));
        }
        for (x, y) in [
            (10.0, 10.0),
            (960.0, 24.0),
            (980.0, 12.0),
            (-1.0, 1.0),
            (f32::NAN, 0.0),
        ] {
            assert_eq!(edge(980.0, 660.0, x, y), None);
        }
    }
}
