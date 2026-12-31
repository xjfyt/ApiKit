//! The desktop renderer receives sRGB colors. Resolve semantic swatches before
//! rasterization, leaving bitmaps and brand artwork in their original colors.
use folio_render::Color;
use serde::{Deserialize, Serialize};
use std::cell::Cell;
use winit::window::Theme;

#[derive(Debug, Default, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    System,
    Light,
    Dark,
}

impl Mode {
    pub fn native(self) -> Option<Theme> {
        match self {
            Self::System => None,
            Self::Light => Some(Theme::Light),
            Self::Dark => Some(Theme::Dark),
        }
    }
    pub fn dark(self, system_dark: bool) -> bool {
        self.native().map_or(system_dark, |t| t == Theme::Dark)
    }
}

// A scope lasts only for one paint callback. Tests and secondary windows may
// render different appearances, even nested on the same thread.
thread_local! { static TINT: Cell<f32> = const { Cell::new(0.) }; }
pub struct Scope(f32);
impl Drop for Scope {
    fn drop(&mut self) {
        TINT.set(self.0);
    }
}
pub fn enter(amount: f32) -> Scope {
    Scope(TINT.replace(amount))
}

fn pair(light: Color, dark: u32, amount: f32) -> Color {
    Color::hex(dark).mix(light, amount).alpha(light.a)
}
fn rgb(c: Color) -> u32 {
    let b = |x: f32| (x * 255. + 0.5) as u32;
    b(c.r) << 16 | b(c.g) << 8 | b(c.b)
}

// Unmapped colors, in particular white glyphs over saturated buttons,
// intentionally stay unchanged. The dedicated surface mapping handles paper.
pub fn paint(light: Color) -> Color {
    let amount = TINT.get();
    if amount == 0. {
        return light;
    }
    let dark = match rgb(light) {
        0x20263b | 0x17243c => 0xf1f3fc,
        0x59647b => 0xb9c2d8,
        0x8993aa => 0x98a6bf,
        0x6944da | 0x7356e5 => 0xb7a4ff,
        0x2573cb => 0x79baff,
        0x0c9468 | 0x00835e => 0x58d9ac,
        0xd44257 => 0xff8899,
        0xd78013 | 0xe09931 | 0x9a5e14 | 0xb46113 => 0xffb569,
        0xeeeaff | 0xece6ff | 0xeceaff => 0x393356,
        0xddd7ff | 0xded8ff | 0xded7ff => 0x4b4080,
        0xdfe3ef => 0x3d465a,
        0xffeff1 => 0x462b3b,
        0xf1edff | 0xf8f6ff => 0x322e4e,
        0xffcf70 => 0x855b1e,
        0xffeab0 => 0x564326,
        0xc8cde1 | 0xcbd1da | 0xd1d6e4 => 0x636e87,
        0xe8ebf4 | 0xf0f1f8 | 0xeff1f7 => 0x161b27,
        0xe9ebff | 0xf1f3f8 => 0x232836,
        0xf3f5fb | 0xf6f7fc | 0xf6f7fb | 0xf5f6fb | 0xeef1f7 => 0x282e3e,
        0xf6f8fc => 0x262d3d,
        0xfbfaff | 0xfafbff => 0x292f41,
        0xf3f6ff | 0xeff1fd => 0x212739,
        0xf5f7ff => 0x252c3b,
        0xd5c8ff => 0x30284b,
        0xd2e2ff => 0x1a253e,
        0xcdf4ff => 0x16343e,
        0xf5dafe => 0x332644,
        0x182340 => 0x03050d,
        0x7485bd => 0x8198d1,
        _ => return light,
    };
    pair(light, dark, amount)
}

pub fn surface(c: Color) -> Color {
    if rgb(c) == 0xffffff {
        pair(c, 0x1b202d, TINT.get())
    } else if rgb(c) == 0x20263b {
        // Toast and tooltip backgrounds use reverse contrast.
        pair(c, 0x485371, TINT.get())
    } else if rgb(c) == 0x6944da && c.a >= 0.95 {
        pair(c, 0x8461ee, TINT.get())
    } else {
        paint(c)
    }
}
pub fn rim(c: Color) -> Color {
    if rgb(c) == 0xffffff {
        pair(c, 0x424b64, TINT.get())
    } else {
        paint(c)
    }
}
pub fn glass_top(c: Color) -> Color {
    if rgb(c) == 0xffffff {
        pair(c, 0x343c50, TINT.get())
    } else {
        paint(c)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::*;
    #[test]
    fn colors_and_alpha_are_scoped() {
        for dark in [0., 1.] {
            let _guard = enter(dark);
            let card = surface(WHITE);
            for ink in [INK, MUTED, ACCENT, BLUE, GREEN] {
                assert!(paint(ink).contrast(card) >= 3., "{ink:?}");
            }
            assert_eq!(paint(MUTED.alpha(0.3)).a, 0.3);
            assert_eq!(paint(WHITE), WHITE);
        }
        assert_eq!(surface(WHITE), WHITE);
        assert!(Mode::System.dark(true));
        assert!(!Mode::Light.dark(true));
        assert!(Mode::Dark.dark(false));
    }
}
