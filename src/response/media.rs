//! Passive media previews. Decode on the network worker, never while drawing.
//! URLs are inert until the user explicitly requests a new, unsent GET draft.
mod decode;
mod paint;
mod save;
#[cfg(test)]
mod tests;

use crate::ui::*;
use apikit_core::Response;

pub(crate) use decode::{changed, prepare, remote};

pub(crate) struct Media {
    items: Vec<Item>,
    limited: bool,
}

impl Media {
    pub(crate) fn is_video(&self) -> bool {
        matches!(self.items.first(), Some(Item::Video(_) | Item::Movie(_)))
    }
}

enum Item {
    Image(Picture),
    Link(String, String),
    Problem(&'static str),
    Video(Video),
    Movie(Result<usize, &'static str>),
}

struct Picture {
    // For a direct image the response already owns these bytes.
    encoded: Option<Vec<u8>>,
    ext: &'static str,
    width: u32,
    height: u32,
    length: usize,
    preview: image::RgbaImage,
    prompt: String,
    partial: bool,
}

struct Video {
    id: String,
    state: String,
    progress: Option<u8>,
    specs: String,
    prompt: String,
    error: String,
    next: Option<String>,
}

impl Video {
    fn label(&self) -> &str {
        match self.state.as_str() {
            "queued" => "排队中",
            "in_progress" => "生成中",
            "completed" => "已完成",
            "failed" => "生成失败",
            "cancelled" | "canceled" => "已取消",
            _ => &self.state,
        }
    }
}

impl Picture {
    fn specs(&self) -> String {
        format!(
            "{}   ·   {} × {}   ·   {}",
            self.ext.to_ascii_uppercase(),
            self.width,
            self.height,
            super::bytes(self.length)
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Select(usize),
    Expand,
    Save,
    Play,
}

#[derive(Default)]
pub(super) struct Panel {
    index: usize,
    expanded: bool,
    reset: bool,
}

impl Panel {
    pub(super) fn apply(
        &mut self,
        action: Action,
        res: &Response,
        media: &Media,
    ) -> Result<(), String> {
        match action {
            Action::Select(i) if i < media.items.len() => {
                self.index = i;
                self.reset = true;
            }
            Action::Expand if matches!(media.items.get(self.index), Some(Item::Image(_))) => {
                self.expanded = !self.expanded;
                self.reset = true;
            }
            Action::Save | Action::Play => match media.items.get(self.index) {
                Some(Item::Image(img)) if action == Action::Save => {
                    save::save(img.encoded.as_deref().unwrap_or(&res.bytes), img.ext, false)?
                }
                Some(Item::Movie(Ok(_))) => save::save(&res.bytes, "mp4", action == Action::Play)?,
                _ => return Err("当前内容无法保存或播放".into()),
            },
            _ => (),
        }
        Ok(())
    }

    // Keep signed query strings out of the generic search/copy affordance.
    // A separate, explicit “复制链接” control copies the complete link.
    pub(super) fn text(&self, media: &Media) -> String {
        match media.items.get(self.index) {
            Some(Item::Image(img)) => format!("{}\n{}", img.specs(), img.prompt),
            Some(Item::Link(link, prompt)) => {
                format!("远程图片  {}\n{prompt}", paint::origin(link))
            }
            Some(Item::Problem(reason) | Item::Movie(Err(reason))) => (*reason).into(),
            Some(Item::Movie(Ok(size))) => format!("MP4  {}", super::bytes(*size)),
            Some(Item::Video(v)) => {
                let percent = v.progress.map_or(String::new(), |p| format!("  {p}%"));
                format!(
                    "{}  {}{percent}\n{}\n{}\n{}\n{}",
                    v.label(),
                    v.state,
                    v.specs,
                    v.id,
                    v.prompt,
                    v.error
                )
            }
            None => String::new(),
        }
    }
}
