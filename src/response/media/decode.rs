use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use serde::Deserialize;
use serde_json::{Value, value::RawValue};
use std::io::Cursor;
use url::Url;

const MIB: usize = 1024 * 1024;
const MAX_IMAGES: usize = 12;
const BAD_IMAGE: &str = "无法解码图片，请检查返回的 PNG、JPEG 或 WebP 数据";
const LARGE: &str = "图片超出预览上限，请查看原始响应";

// Select only the fields the preview understands. Don't build a JSON tree or
// duplicate Base64 strings for arbitrary, potentially very large API data.
#[derive(Deserialize)]
struct Wire<'a> {
    #[serde(borrow)]
    data: Option<&'a RawValue>,
    output: Option<&'a RawValue>,
    item: Option<&'a RawValue>,
    response: Option<&'a RawValue>,
    created: Option<&'a RawValue>,
    r#type: Option<&'a str>,
    b64_json: Option<&'a RawValue>,
    partial_image_b64: Option<&'a RawValue>,
    result: Option<&'a RawValue>,
    revised_prompt: Option<&'a RawValue>,
    url: Option<&'a RawValue>,
}

// The array was validated when deserializing Wire. Stop scanning after the
// first 64 entries even for large, unrelated responses with a "data" key.
fn rows(raw: Option<&RawValue>) -> impl Iterator<Item = Wire<'_>> {
    let mut tail = raw.and_then(|v| v.get().strip_prefix('[')).unwrap_or("");
    std::iter::from_fn(move || {
        let mut values = serde_json::Deserializer::from_str(tail).into_iter::<&RawValue>();
        let v = values.next()?.ok()?;
        tail = tail[values.byte_offset()..]
            .trim_start()
            .strip_prefix(',')
            .unwrap_or("");
        Some(v)
    })
    .take(64)
    .filter_map(|v| serde_json::from_str(v.get()).ok())
}

fn field(v: Option<&RawValue>) -> Option<String> {
    serde_json::from_str(v?.get()).ok()
}

fn short(text: &str) -> String {
    let mut value: String = text
        .chars()
        .take(512)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if value.len() < text.len() {
        value.push('…');
    }
    value
}

pub(crate) fn remote(s: &str) -> Option<Url> {
    if s.len() > 8192
        || !s.split_once("://").is_some_and(|(scheme, host)| {
            (scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
                && !host.starts_with('/')
        })
        || s.contains(['\\', '{', '}'])
        || s.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return None;
    }
    Url::parse(s).ok().filter(|u| {
        matches!(u.scheme(), "http" | "https")
            && u.has_host()
            && u.username().is_empty()
            && u.password().is_none()
    })
}

fn endpoint(base: &str, id: &str, completed: bool) -> Option<String> {
    if id.is_empty()
        || id.len() > 256
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
    {
        return None;
    }
    let mut url = remote(base)?;
    let path = url.path().trim_end_matches('/');
    let (_, suffix) = path.rsplit_once("/videos")?;
    if !suffix.is_empty() && suffix.strip_prefix('/') != Some(id) {
        return None;
    }
    let root = &path[..path.len() - suffix.len()];
    let tail = if completed { "/content" } else { "" };
    url.set_path(&format!("{root}/{id}{tail}"));
    url.set_query(None);
    url.set_fragment(None);
    Some(url.into())
}

fn video(text: &str, base: &str) -> Option<Video> {
    if text.len() > 64 * 1024 || !text.contains("\"video\"") {
        return None;
    }
    let v: Value = serde_json::from_str(text).ok()?;
    if v["object"] != "video" {
        return None;
    }
    let id = v["id"].as_str()?;
    let state = v["status"].as_str()?;
    let progress = v["progress"]
        .as_f64()
        .filter(|n| (0.0..=100.0).contains(n))
        .map(|n| n.round() as u8);
    let mut specs = vec![];
    if let Some(m) = v["model"].as_str() {
        specs.push(short(m));
    }
    if let Some(size) = v["size"].as_str() {
        specs.push(short(size).replace('x', " × "));
    }
    if let Some(n) = v["seconds"]
        .as_u64()
        .or_else(|| v["seconds"].as_str()?.parse().ok())
    {
        specs.push(format!("{n} 秒"));
    }
    if let (Some(a), Some(b)) = (v["created_at"].as_u64(), v["completed_at"].as_u64())
        && b >= a
    {
        specs.push(format!("生成用时 {} 秒", b - a));
    }
    let error = &v["error"];
    let mut message = vec![];
    for value in [
        error["code"].as_str(),
        error["message"].as_str().or_else(|| error.as_str()),
    ]
    .into_iter()
    .flatten()
    {
        message.push(short(value));
    }
    let next = match state {
        "completed" => v["url"]
            .as_str()
            .and_then(remote)
            .map(String::from)
            .or_else(|| endpoint(base, id, true)),
        "queued" | "in_progress" => endpoint(base, id, false),
        _ => None,
    };
    Some(Video {
        id: short(id),
        state: short(state),
        progress,
        specs: specs.join("   ·   "),
        prompt: short(v["prompt"].as_str().unwrap_or_default()),
        error: message.join("  ·  "),
        next,
    })
}

fn picture(data: &[u8], side: u32, pixels: &mut u64) -> Result<Picture, &'static str> {
    let format = image::guess_format(data).map_err(|_| BAD_IMAGE)?;
    let ext = match format {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
        ImageFormat::WebP => "webp",
        _ => return Err(BAD_IMAGE),
    };
    let mut limits = Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(64 * MIB as u64);
    let mut reader = ImageReader::with_format(Cursor::new(data), format);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|_| BAD_IMAGE)?;
    let (w, h) = decoder.dimensions();
    let cost = w as u64 * h as u64;
    if cost == 0
        || cost > 16 * 1024 * 1024
        || cost > *pixels
        || decoder.total_bytes() > 64 * MIB as u64
    {
        return Err(LARGE);
    }
    *pixels -= cost;
    let orientation = decoder
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(decoder).map_err(|_| BAD_IMAGE)?;
    img.apply_orientation(orientation);
    let (width, height) = (img.width(), img.height());
    let preview = if width.max(height) > side {
        img.thumbnail(side, side)
    } else {
        img
    }
    .into_rgba8();
    Ok(Picture {
        encoded: None,
        ext,
        width,
        height,
        length: data.len(),
        preview,
        prompt: String::new(),
        partial: false,
    })
}

struct Source<'a> {
    value: &'a RawValue,
    prompt: Option<&'a RawValue>,
    link: bool,
    partial: bool,
}
impl<'a> Source<'a> {
    fn new(row: Wire<'a>, image_url: bool, partial: bool) -> Option<Self> {
        let b64 = row.b64_json.or(row.partial_image_b64).or_else(|| {
            (row.r#type == Some("image_generation_call"))
                .then_some(row.result)
                .flatten()
        });
        let link = b64.is_none();
        let value = b64.or_else(|| {
            (image_url || row.revised_prompt.is_some() || row.url.is_some_and(looks_like_image))
                .then_some(row.url)
                .flatten()
        })?;
        Some(Self {
            value,
            prompt: row.revised_prompt,
            link,
            partial,
        })
    }

    fn read(self, side: u32, budget: &mut usize, pixels: &mut u64) -> Result<Item, &'static str> {
        let prompt =
            short(&field(self.prompt.filter(|v| v.get().len() < 16 * 1024)).unwrap_or_default());
        if self.link {
            let link = field(Some(self.value).filter(|v| v.get().len() <= 8194))
                .and_then(|u| remote(&u))
                .ok_or("仅支持不含账号和密码的 HTTP 或 HTTPS 图片链接")?;
            return Ok(Item::Link(link.into(), prompt));
        }
        if self.value.get().len() > (*budget / 3 + 1) * 4 + 2 {
            return Err(LARGE);
        }
        let owned;
        let encoded = if let Ok(text) = serde_json::from_str::<&str>(self.value.get()) {
            text
        } else {
            owned = field(Some(self.value)).ok_or(BAD_IMAGE)?;
            &owned
        };
        let data = STANDARD.decode(encoded).map_err(|_| BAD_IMAGE)?;
        *budget = budget.checked_sub(data.len()).ok_or(LARGE)?;
        let mut pic = picture(&data, side, pixels)?;
        pic.encoded = Some(data);
        pic.prompt = prompt;
        pic.partial = self.partial;
        Ok(Item::Image(pic))
    }
}

fn looks_like_image(value: &RawValue) -> bool {
    if value.get().len() > 8194 {
        return false;
    }
    field(Some(value))
        .and_then(|s| remote(&s))
        .is_some_and(|url| {
            url.path().rsplit_once('.').is_some_and(|(_, ext)| {
                ["png", "jpg", "jpeg", "webp"]
                    .iter()
                    .any(|valid| ext.eq_ignore_ascii_case(valid))
            })
        })
}

fn outputs<'a>(v: Wire<'a>) -> impl Iterator<Item = Source<'a>> {
    rows(v.output)
        .filter(|row| row.r#type == Some("image_generation_call"))
        .filter_map(|row| Source::new(row, false, false))
}

fn event(name: &str, data: &str) -> bool {
    matches!(
        name,
        "image_generation.partial_image"
            | "image_generation.completed"
            | "image_edit.partial_image"
            | "image_edit.completed"
            | "response.image_generation_call.partial_image"
    ) || (matches!(
        name,
        "response.output_item.done" | "response.completed" | "response.incomplete" | "message"
    ) && (data.contains("image_generation") || data.contains("image_edit.")))
}

/// The HTTP layer may publish many previews while one large frame is in flight.
pub(crate) fn changed(res: &Response, previous_total: usize) -> bool {
    res.stream
        .events
        .iter()
        .rev()
        .take_while(|e| e.seq > previous_total)
        .any(|e| !e.truncated && event(&e.name, &e.data))
}

fn stream(res: &Response) -> Vec<Source<'_>> {
    let mut images = Vec::new();
    let mut partials = Vec::new();
    // Prefer the final response over duplicate output_item.done notifications.
    for e in res
        .stream
        .events
        .iter()
        .rev()
        .filter(|e| !e.truncated && event(&e.name, &e.data))
    {
        let Ok(v) = serde_json::from_str::<Wire>(&e.data) else {
            continue;
        };
        let name = v.r#type.unwrap_or(&e.name);
        if let Some(response) = v.response.and_then(|r| serde_json::from_str(r.get()).ok()) {
            images.extend(outputs(response).take(MAX_IMAGES + 1));
            if !images.is_empty() {
                break;
            }
        } else if let Some(item) = v
            .item
            .and_then(|r| serde_json::from_str::<Wire>(r.get()).ok())
        {
            if item.r#type == Some("image_generation_call")
                && let Some(src) = Source::new(item, false, false)
            {
                images.push(src);
            }
        } else if name.ends_with(".partial_image") && partials.len() < MAX_IMAGES {
            if let Some(src) = Source::new(v, false, true) {
                partials.push(src);
            }
        } else if name.ends_with(".completed")
            && let Some(src) = Source::new(v, false, false)
        {
            images.push(src);
        }
        if images.len() > MAX_IMAGES {
            break;
        }
    }
    if images.is_empty() { partials } else { images }
}

pub(crate) fn prepare(res: &Response) -> Option<Media> {
    let one = |item| {
        Some(Media {
            items: vec![item],
            limited: false,
        })
    };
    let mime = res
        .headers
        .iter()
        .find(|h| h.key.eq_ignore_ascii_case("content-type"))
        .and_then(|h| h.value.split(';').next())
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let mut pixels = 32 * 1024 * 1024;
    if mime == "video/mp4" {
        let valid =
            res.error.is_empty() && res.bytes.len() < 64 * MIB && save::valid_mp4(&res.bytes);
        return one(Item::Movie(if valid {
            Ok(res.bytes.len())
        } else {
            Err("视频不完整或不支持本地播放，请检查 MP4 数据")
        }));
    }
    if mime.starts_with("image/") {
        let result = picture(&res.bytes, 1280, &mut pixels);
        return one(result.map_or_else(Item::Problem, Item::Image));
    }
    let mut sources = if res.stream.is_empty() {
        let text = if !res.bytes.is_empty() {
            std::str::from_utf8(&res.bytes).ok()?
        } else {
            &res.body
        };
        let text = text.trim_start_matches('\u{feff}').trim_start();
        if !text.starts_with('{') || text.len() > 24 * MIB {
            return None;
        }
        if let Some(video) = video(text, &res.final_url) {
            return one(Item::Video(video));
        }
        if !["\"b64_json\"", "\"image_generation_call\"", "\"url\""]
            .iter()
            .any(|s| text.contains(s))
        {
            return None;
        }
        let v = serde_json::from_str::<Wire>(text).ok()?;
        let allow_url = v.created.is_some() || res.final_url.contains("/images/");
        let rows = rows(v.data).filter_map(|row| Source::new(row, allow_url, false));
        rows.chain(outputs(v)).take(MAX_IMAGES + 1).collect()
    } else {
        stream(res)
    };
    if sources.is_empty() {
        return None;
    }
    let limited = sources.len() > MAX_IMAGES;
    sources.truncate(MAX_IMAGES);
    // At most 12 MiB of preview pixels and 16 MiB of decoded image files
    // retained per tab. Never resize or Base64-decode in the frame loop.
    let side = ((3 * MIB / sources.len()) as f64).sqrt().min(1280.) as u32;
    let mut budget = 16 * MIB;
    let items = sources
        .into_iter()
        .map(|source| {
            source
                .read(side, &mut budget, &mut pixels)
                .unwrap_or_else(Item::Problem)
        })
        .collect();
    Some(Media { items, limited })
}
