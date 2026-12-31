use super::*;
use apikit_core::{Row, stream::Event};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

const PNG: &[u8] = include_bytes!("../../../assets/toolbar.png");
const MP4: &[u8] = include_bytes!("../../demo/preview.mp4");

fn json_response(v: Value) -> Response {
    Response {
        body: v.to_string(),
        ..Default::default()
    }
}

fn binary(mime: &str, bytes: &[u8]) -> Response {
    Response {
        bytes: bytes.into(),
        headers: vec![Row::new("Content-Type", mime)],
        ..Default::default()
    }
}

fn gallery() -> Response {
    json_response(json!({"created":42,"data":[
        {"b64_json":STANDARD.encode(PNG),"revised_prompt":"蓝色渐变背景上的白色 ApiKit 符号"},
        {"url":"https://example.org/images/one.png?token=private"},
        {"b64_json":"not a b64 string"},
    ]}))
}

fn video(state: &str) -> Response {
    let mut res = json_response(
        json!({"object":"video","id":"video_demo","model":"sora-2","seconds":"4","progress":62,"size":"320x180","status":state,"prompt":"蓝色背景上，光点沿网络节点流动"}),
    );
    res.final_url = "http://localhost:1234/v1/videos?foo=bar".into();
    res
}

fn push(res: &mut Response, name: &str, data: Value) {
    res.stream.total += 1;
    res.stream.events.push(
        Event {
            name: name.to_owned(),
            data: data.to_string(),
            seq: res.stream.total,
            ..Default::default()
        }
        .into(),
    );
}

#[test]
fn gallery_preserves_original_and_never_copies_signed_links_implicitly() {
    let res = gallery();
    let media = prepare(&res).unwrap();
    let [Item::Image(pic), Item::Link(url, _), Item::Problem(_)] = media.items.as_slice() else {
        panic!("unexpected gallery")
    };
    assert_eq!(pic.encoded.as_deref(), Some(PNG));
    assert!(pic.prompt.contains("ApiKit"));
    assert!(url.contains("token=private"));
    let mut panel = Panel::default();
    panel.apply(Action::Expand, &res, &media).unwrap();
    assert!(panel.expanded);
    assert!(panel.apply(Action::Play, &res, &media).is_err());
    panel.apply(Action::Select(1), &res, &media).unwrap();
    assert!(!panel.text(&media).contains("private"));
    assert!(panel.apply(Action::Save, &res, &media).is_err());
}

#[test]
fn binary_media_requires_supported_file_data() {
    let media = prepare(&binary("IMAGE/PNG; x=1", PNG)).unwrap();
    let Item::Image(img) = &media.items[0] else {
        panic!("png")
    };
    assert!(img.encoded.is_none());
    assert_eq!(img.length, PNG.len());
    for mime in ["image/png", "image/svg+xml"] {
        assert!(matches!(
            prepare(&binary(mime, b"<svg/>")).unwrap().items[0],
            Item::Problem(_)
        ));
    }
    assert!(matches!(
        prepare(&binary("video/mp4", PNG)).unwrap().items[0],
        Item::Movie(Err(_))
    ));
    assert!(matches!(
        prepare(&binary("video/mp4", MP4)).unwrap().items[0],
        Item::Movie(Ok(_))
    ));
}

#[test]
fn responses_and_images_stream_prefer_final_over_preview_and_deduplicate() {
    let b64 = STANDARD.encode(PNG);
    let call = json!({"type":"image_generation_call","result":b64});
    let output = json!({"output":[{"type":"message","result":"ignored"},call]});
    let media = prepare(&json_response(output.clone())).unwrap();
    assert!(matches!(&media.items[..],[Item::Image(p)] if !p.partial));
    let mut stream = Response::default();
    push(
        &mut stream,
        "response.image_generation_call.partial_image",
        json!({"partial_image_b64":b64}),
    );
    assert!(changed(&stream, 0));
    assert!(!changed(&stream, 1));
    assert!(matches!(&prepare(&stream).unwrap().items[..],[Item::Image(p)] if p.partial));
    push(
        &mut stream,
        "response.output_item.done",
        json!({"item":call}),
    );
    push(
        &mut stream,
        "response.completed",
        json!({"response":output}),
    );
    assert!(matches!(&prepare(&stream).unwrap().items[..],[Item::Image(p)] if !p.partial));
    let mut stream = Response::default();
    push(
        &mut stream,
        "image_generation.partial_image",
        json!({"b64_json":b64}),
    );
    assert!(matches!(&prepare(&stream).unwrap().items[..],[Item::Image(p)] if p.partial));
    push(
        &mut stream,
        "image_generation.completed",
        json!({"b64_json":b64}),
    );
    assert!(matches!(&prepare(&stream).unwrap().items[..],[Item::Image(p)] if !p.partial));
}

#[test]
fn tasks_build_reviewable_same_endpoint_paths_only() {
    let mut response = video("completed");
    response.final_url = "https://example.org/base/v1/videos/video_demo?token=private".into();
    let media = prepare(&response).unwrap();
    let Item::Video(v) = &media.items[0] else {
        panic!("missing job")
    };
    assert_eq!(
        v.next.as_deref(),
        Some("https://example.org/base/v1/videos/video_demo/content")
    );
    assert!(v.specs.contains("4 秒"));
    for state in ["queued", "in_progress"] {
        let media = prepare(&video(state)).unwrap();
        let Item::Video(v) = &media.items[0] else {
            panic!()
        };
        assert_eq!(v.progress, Some(62));
        assert_eq!(
            v.next.as_deref(),
            Some("http://localhost:1234/v1/videos/video_demo")
        );
    }
    response.body=json!({"object":"video","id":"../etc","status":"failed","error":{"code":"blocked","message":"failed test"}}).to_string();
    let media = prepare(&response).unwrap();
    let Item::Video(v) = &media.items[0] else {
        panic!()
    };
    assert!(v.next.is_none());
    assert!(v.error.contains("failed test"));
    response.body =
        json!({"object":"video","id":"../etc","status":"completed","url":"file:///etc/passwd"})
            .to_string();
    assert!(matches!(&prepare(&response).unwrap().items[0],Item::Video(v) if v.next.is_none()));
}

#[test]
fn unrelated_payloads_and_unsupported_urls_are_not_followed() {
    for url in [
        "https://user:pass@example.com/",
        "file:///tmp/test",
        "data:text/plain,abc",
        "https://example.com/\n",
        "https://example.com/{{pre}}",
    ] {
        assert!(remote(url).is_none());
    }
    assert!(
        prepare(&json_response(
            json!({"data":[{"url":"https://example.org/" }]})
        ))
        .is_none()
    );
    let many = json_response(
        json!({"created":123,"data":vec![json!({"url":"https://example.org/" }); 128]}),
    );
    let media = prepare(&many).unwrap();
    assert!(media.limited);
    assert_eq!(media.items.len(), 12);
}

#[test]
fn scaled_views_have_clipped_controls_and_scroll_in_both_themes() {
    for (name, res) in [
        ("gallery", gallery()),
        ("video", video("in_progress")),
        ("mp4", binary("video/mp4", MP4)),
    ] {
        let media = prepare(&res).unwrap();
        for (dark, w, h) in [(0., 840., 267.), (1., 500., 202.), (1., 420., 102.)] {
            let _scope = crate::theme::enter(dark);
            let mut g = folio_render::Renderer::offscreen(
                w,
                h,
                1.,
                crate::theme::surface(WHITE),
                None,
                None,
            )
            .unwrap();
            let mut io = Interact::default();
            let mut panel = Panel::default();
            let mut offset = 0.;
            assert!(g.draw(|f| {
                let clip = f.bounds();
                let mut ui = Ui {
                    f,
                    clip,
                    io: &mut io,
                    mouse: (-1., -1.),
                };
                panel.draw(&mut ui, clip, &res, &media, &mut offset);
                assert_eq!(ui.clip, clip);
            }));
            if let Some(path) = std::env::var_os("APIKIT_SNAPSHOTS") {
                let img = g.image().unwrap();
                let mut rgba = Vec::new();
                img.write_rgba(&mut rgba);
                image::save_buffer(
                    std::path::Path::new(&path).join(format!("media-{name}-{w}.png")),
                    &rgba,
                    img.width,
                    img.height,
                    image::ColorType::Rgba8,
                )
                .unwrap();
            }
            if name == "gallery" {
                assert!(
                    io.hits
                        .rect_of(&A::Resp(crate::response::Action::Media(Action::Save)))
                        .is_some()
                );
                panel.apply(Action::Expand, &res, &media).unwrap();
                g.invalidate();
                assert!(g.draw(|f| {
                    let clip = f.bounds();
                    let mut ui = Ui {
                        f,
                        clip,
                        io: &mut io,
                        mouse: (-1., -1.),
                    };
                    panel.draw(&mut ui, clip, &res, &media, &mut offset);
                    offset = f32::MAX;
                    panel.draw(&mut ui, clip, &res, &media, &mut offset);
                    assert!(offset > 0. && offset <= w);
                }));
            }
        }
    }
}

#[test]
fn oversized_images_do_not_get_preview_surfaces() {
    let mut tmp = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(8193, 1)
        .write_to(&mut tmp, image::ImageFormat::Png)
        .unwrap();
    assert!(matches!(
        prepare(&binary("image/png", tmp.get_ref())).unwrap().items[0],
        Item::Problem(_)
    ));
    for (format, mime) in [
        (image::ImageFormat::Jpeg, "image/jpeg"),
        (image::ImageFormat::WebP, "image/webp"),
    ] {
        let mut tmp = std::io::Cursor::new(Vec::new());
        image::RgbImage::new(1400, 32)
            .write_to(&mut tmp, format)
            .unwrap();
        let media = prepare(&binary(mime, tmp.get_ref())).unwrap();
        let Item::Image(pic) = &media.items[0] else {
            panic!("unsupported format")
        };
        assert_eq!(pic.width, 1400);
        assert_eq!(pic.preview.width(), 1280);
    }
}

#[test]
fn link_only_payloads_require_an_image_signal() {
    for url in [
        "https:example.com",
        "https:///example.com",
        "https://example.com/{{api}}",
        "https://example.com\\",
    ] {
        assert!(remote(url).is_none());
    }
    let res = json_response(json!({"data":[{"url":"https://example.com/file.JPG?sig=secret"}]}));
    let media = prepare(&res).unwrap();
    assert!(matches!(&media.items[..], [Item::Link(_, _)]));
    assert!(!Panel::default().text(&media).contains("secret"));
}
