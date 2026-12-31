//! Explicit local export. The response supplies neither a path nor a command.
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::Path,
};

pub(super) fn save(bytes: &[u8], ext: &str, open: bool) -> Result<(), String> {
    use image::ImageFormat;
    let valid = match (ext, open) {
        ("mp4", _) => valid_mp4(bytes),
        ("png", false) => image::guess_format(bytes).ok() == Some(ImageFormat::Png),
        ("jpg" | "jpeg", false) => image::guess_format(bytes).ok() == Some(ImageFormat::Jpeg),
        ("webp", false) => image::guess_format(bytes).ok() == Some(ImageFormat::WebP),
        _ => false,
    };
    if !valid {
        return Err("媒体内容与文件类型不符，已取消保存".into());
    }
    let Some(dir) = rfd::FileDialog::new()
        .set_title(if open {
            "选择保存位置，保存后播放视频"
        } else {
            "选择媒体保存位置"
        })
        .pick_folder()
    else {
        return Ok(());
    };
    if !local_path(&dir) || !dir.is_dir() || !fs::canonicalize(&dir).is_ok_and(|p| local_path(&p)) {
        return Err("请选择本地文件夹".into());
    }

    let name = format!(
        "ApiKit-{}.{ext}",
        chrono::Local::now().format("%Y%m%d-%H%M%S-%3f")
    );
    let path = dir.join(name);
    write_new(&path, bytes).map_err(|err| format!("保存媒体失败，{err}"))?;
    if open && !play(&path) {
        return Err("视频已保存，但无法启动默认播放器".into());
    }
    Ok(())
}

fn local_path(path: &Path) -> bool {
    // Reject relative paths, device paths, and UNC shares. canonicalize() on
    // Windows adds the verbatim disk prefix even for ordinary local files.
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        if !matches!(path.components().next(), Some(Component::Prefix(p))
            if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
        {
            return false;
        }
    }
    path.is_absolute()
        && !path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
}

fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    if let Err(err) = file.write_all(bytes) {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(err);
    }
    Ok(())
}

#[cfg(not(windows))]
fn play(path: &Path) -> bool {
    #[cfg(target_os = "macos")]
    let opener = "/usr/bin/open";
    #[cfg(not(target_os = "macos"))]
    let opener = "/usr/bin/xdg-open";
    std::process::Command::new(opener)
        .arg(path)
        .status()
        .is_ok_and(|s| s.success())
}

#[cfg(windows)]
fn play(path: &Path) -> bool {
    use std::{
        os::windows::ffi::OsStrExt,
        ptr::{null, null_mut},
    };
    use windows_sys::{
        Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
        core::w,
    };
    let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: Both UTF-16 strings are nul terminated and live throughout the call.
    // Only our newly created .mp4 is opened, with no command line or server input.
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            w!("open"),
            path.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    result as isize > 32
}

/// Accept only standalone, unfragmented MP4 movies with local audio/video tracks.
/// This checks the container, not codec support in the user's media player.
pub(super) fn valid_mp4(bytes: &[u8]) -> bool {
    Movie { remaining: 4096 }.validate(bytes).unwrap_or(false)
}

// Bound work even for a response full of tiny atoms. Typical clips have
// only a few dozen, and media bytes are skipped by their declared length.
struct Movie {
    remaining: usize,
}

impl Movie {
    fn validate(&mut self, mut data: &[u8]) -> Option<bool> {
        let (kind, ftyp) = self.atom(&mut data)?;
        if kind != b"ftyp"
            || ftyp.len() < 8
            || !ftyp.len().is_multiple_of(4)
            || !matches!(
                &ftyp[..4],
                b"isom"
                    | b"iso2"
                    | b"iso4"
                    | b"iso5"
                    | b"iso6"
                    | b"mp41"
                    | b"mp42"
                    | b"avc1"
                    | b"M4V "
            )
        {
            return None;
        }
        let mut video = false;
        let mut payload = false;
        let mut header = false;
        while !data.is_empty() {
            let (kind, body) = self.atom(&mut data)?;
            match kind {
                b"mdat" if !body.is_empty() => payload = true,
                b"free" | b"skip" | b"wide" => (),
                b"moov" if !header => {
                    header = true;
                    let mut children = body;
                    while !children.is_empty() {
                        let (kind, track) = self.atom(&mut children)?;
                        match kind {
                            b"mvhd" | b"udta" => (),
                            b"trak" => video |= self.local_track(track)?,
                            // Reject reference movies (rmra), compressed or hidden metadata.
                            _ => return None,
                        }
                    }
                }
                _ => return None,
            }
        }
        Some(video && payload)
    }

    fn local_track(&mut self, track: &[u8]) -> Option<bool> {
        let mdia = self.child(track, b"mdia")?;
        let handler = self.child(mdia, b"hdlr")?.get(8..12)?;
        if !matches!(handler, b"vide" | b"soun") {
            return None;
        }
        let minf = self.child(mdia, b"minf")?;
        let dinf = self.child(minf, b"dinf")?;
        let dref = self.child(dinf, b"dref")?;
        // Exactly one data reference: url with the self-contained flag and no path.
        const ONE_ENTRY: &[u8] = b"\0\0\0\0\0\0\0\x01";
        let mut references = dref.strip_prefix(ONE_ENTRY)?;
        let (kind, flags) = self.atom(&mut references)?;
        if !references.is_empty() || kind != b"url " || flags != [0, 0, 0, 1] {
            return None;
        }
        let stbl = self.child(minf, b"stbl")?;
        let stsd = self.child(stbl, b"stsd")?;
        let mut entries = stsd.strip_prefix(ONE_ENTRY)?;
        let (codec, sample) = self.atom(&mut entries)?;
        if !entries.is_empty() || sample.get(6..8)? != b"\0\x01" {
            return None;
        }
        match (handler, codec) {
            (b"vide", b"avc1" | b"avc3" | b"hvc1" | b"hev1" | b"av01" | b"vp09" | b"mp4v") => {
                Some(true)
            }
            (b"soun", b"mp4a" | b"ac-3" | b"ec-3" | b"Opus") => Some(false),
            _ => None,
        }
    }

    // Require an unambiguous child and never scan into sample payloads.
    fn child<'a>(&mut self, mut data: &'a [u8], wanted: &[u8; 4]) -> Option<&'a [u8]> {
        let mut found = None;
        while !data.is_empty() {
            let (kind, body) = self.atom(&mut data)?;
            if kind == wanted && found.replace(body).is_some() {
                return None;
            }
        }
        found
    }

    fn atom<'a>(&mut self, data: &mut &'a [u8]) -> Option<(&'a [u8], &'a [u8])> {
        self.remaining = self.remaining.checked_sub(1)?;
        let kind = data.get(4..8)?;
        let (offset, size) = match u32::from_be_bytes(data[..4].try_into().ok()?) {
            0 if kind == b"mdat" => (8, data.len()),
            1 => (
                16,
                usize::try_from(u64::from_be_bytes(data.get(8..16)?.try_into().ok()?)).ok()?,
            ),
            n => (8, n as usize),
        };
        let body = data.get(offset..size)?;
        *data = &data[size..];
        Some((kind, body))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIDEO: &[u8] = include_bytes!("../../demo/preview.mp4");

    #[test]
    fn only_complete_self_contained_mp4() {
        assert!(valid_mp4(VIDEO));
        assert!(!valid_mp4(&VIDEO[..VIDEO.len() - 1]));
        assert!(!valid_mp4(b"\0\0\0\x10ftypisom\0\0\0\0"));
        for (key, offset) in [(b"url ", 7), (b"vide", 0), (b"moov", 0), (b"mdat", 0)] {
            let mut bad = VIDEO.to_vec();
            let at = bad.windows(4).position(|v| v == key).unwrap();
            bad[at + offset] = 0;
            assert!(!valid_mp4(&bad));
        }
    }

    #[test]
    fn bounded_container_parsing() {
        let mut movie = VIDEO.to_vec();
        movie.extend_from_slice(b"\0\0\0\x01free\0\0\0\0\0\0\0\x10");
        assert!(valid_mp4(&movie));
        movie.pop();
        assert!(!valid_mp4(&movie));
        let mut movie = VIDEO.to_vec();
        movie.extend_from_slice(&b"\0\0\0\x08free".repeat(4096));
        assert!(!valid_mp4(&movie));
    }

    #[test]
    fn rejects_before_opening_dialog() {
        assert!(save(VIDEO, "../unsafe.mp4", true).is_err());
        assert!(save(VIDEO, "jpg", false).is_err());
        assert!(save(b"not mp4", "mp4", true).is_err());
        assert!(!local_path(Path::new("../movie.mp4")));
    }

    #[test]
    fn export_never_replaces_existing_file() {
        let path = std::env::temp_dir().join(format!("apikit-test-{}.mp4", std::process::id()));
        write_new(&path, VIDEO).unwrap();
        assert_eq!(
            write_new(&path, b"").unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(&path).unwrap(), VIDEO);
        fs::remove_file(path).unwrap();
    }
}
