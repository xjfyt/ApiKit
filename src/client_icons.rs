//! Embedded client marks. See assets/clients for attribution and source versions.
use crate::{
    theme,
    ui::{BLUE, INK, MUTED, Rect, Ui},
};
use std::{io::Cursor, sync::OnceLock};

const SIZE: u32 = 48;

fn decode(png: &[u8]) -> Vec<u8> {
    let mut reader = png::Decoder::new(Cursor::new(png))
        .read_info()
        .expect("embedded client icon");
    let mut pixels = vec![0; (SIZE * SIZE * 4) as usize];
    let info = reader
        .next_frame(&mut pixels)
        .expect("embedded client pixels");
    assert_eq!((info.width, info.height), (SIZE, SIZE));
    assert_eq!(info.color_type, png::ColorType::Rgba);
    pixels
}

pub fn draw(ui: &mut Ui<'_, '_>, rect: Rect, lang: &str) {
    let clip = rect.intersect(ui.clip);
    if clip.w <= 0. || clip.h <= 0. || !ui.f.intersects_damage(clip) {
        return;
    }
    // Each variant gets its own lazy cache. An unopened panel costs no decoded memory.
    macro_rules! icon {
        ($name:literal) => {{
            static PIXELS: OnceLock<Vec<u8>> = OnceLock::new();
            PIXELS.get_or_init(|| {
                decode(include_bytes!(concat!("../assets/clients/", $name, ".png")))
            })
        }};
    }
    let dark = theme::paint(INK).r > 0.55;
    let pixels = match lang {
        "cURL" | "Shell" | "Bash" => return ui.icon(rect, "terminal", INK),
        "HTTP" => return ui.icon(rect, "globe", BLUE),
        "Python" => icon!("python"),
        "JavaScript" => icon!("javascript"),
        "Node.js" => icon!("nodejs"),
        "Go" => icon!("go"),
        "Java" if dark => icon!("java-dark"),
        "Java" => icon!("java"),
        "C#" => icon!("csharp"),
        "Swift" => icon!("swift"),
        "PHP" => icon!("php"),
        "Rust" if dark => icon!("rust-dark"),
        "Rust" => icon!("rust"),
        "Kotlin" => icon!("kotlin"),
        "Ruby" => icon!("ruby"),
        _ => return ui.icon(rect, "code", MUTED),
    };
    let size = rect.w.min(rect.h);
    let area = rect.inset((rect.w - size) * 0.5, (rect.h - size) * 0.5);
    ui.f.pixels_scaled(area, SIZE, SIZE, pixels, ui.clip);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{Interact, WHITE};
    use folio_render::Renderer;

    #[test]
    fn client_marks_are_visible_on_both_backgrounds() {
        let clients = apikit_core::codegen::CLIENTS;
        for (tint, scale) in [(0., 1.), (1., 2.)] {
            let _scope = theme::enter(tint);
            let mut renderer = Renderer::offscreen(
                32. * clients.len() as f32,
                32.,
                scale,
                theme::surface(WHITE),
                None,
                None,
            )
            .unwrap();
            renderer.draw(|f| {
                let mut io = Interact::default();
                let mut ui = Ui {
                    clip: f.bounds(),
                    f,
                    io: &mut io,
                    mouse: (-1., -1.),
                };
                for (i, client) in clients.iter().enumerate() {
                    draw(
                        &mut ui,
                        Rect::new(i as f32 * 32. + 7., 7., 18., 18.),
                        client.language,
                    );
                }
            });
            let image = renderer.image().unwrap();
            let side = (32. * scale) as usize;
            let background = image.pixels[0];
            for (i, client) in clients.iter().enumerate() {
                let ink = image
                    .pixels
                    .chunks_exact(image.width as usize)
                    .flat_map(|line| &line[i * side..(i + 1) * side])
                    .filter(|&&pixel| pixel != background)
                    .count();
                assert!(ink > 32, "{}", client.language);
            }
        }
    }
}
