//! Screenshots taken while flying around (F12, or the panel's button): the
//! frame without the panel, saved to a folder in the user's Pictures (or
//! `app.screenshot.folder`) as a PNG of what the screen shows, a raw EXR, or
//! both.
//!
//! The raw image is the frame the tone mapper reads: upscaled, with motion
//! blur and depth of field if they are on, but before bloom and tone mapping;
//! linear Rec. 709 color in nits, as 32-bit floats, for grading or tone
//! mapping elsewhere.
//! The PNG is the finished 8-bit sRGB picture. Encoding and writing happen on
//! a thread of their own so the viewer does not stall for them; only the
//! read back from the GPU holds up a frame.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};

use tracing::{info, warn};

/// What a screenshot saves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Format {
    /// The finished picture, 8-bit sRGB.
    Png,
    /// The raw frame: linear HDR in nits before bloom and tone mapping.
    Exr,
    /// Both, under the same name.
    Both,
}

impl Format {
    /// Every format, in the order the panel lists them.
    pub(crate) const ALL: [Self; 3] = [Self::Both, Self::Png, Self::Exr];

    /// The `app.screenshot.format` value.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Exr => "exr",
            Self::Both => "both",
        }
    }

    /// How the panel lists it.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Png => "PNG (as shown)",
            Self::Exr => "Raw HDR (EXR)",
            Self::Both => "PNG and raw HDR",
        }
    }

    pub(crate) fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|format| format.name() == name)
    }

    pub(crate) fn png(self) -> bool {
        self != Self::Exr
    }

    pub(crate) fn exr(self) -> bool {
        self != Self::Png
    }
}

/// A frame read back from the GPU, ready to be written.
pub(crate) struct Captured {
    /// 8-bit sRGB RGBA pixels.
    pub(crate) png: Option<(u32, u32, Vec<u8>)>,
    /// Half-float RGBA pixels and the scale that turns them into nits.
    pub(crate) exr: Option<(u32, u32, Vec<u8>, f32)>,
}

/// Where screenshots go, and what became of the last ones.
pub(crate) struct Screenshots {
    folder: PathBuf,
    /// Set by F12 or the panel: take one this frame.
    pub(crate) requested: bool,
    /// What the panel shows about the last screenshot.
    pub(crate) status: Option<String>,
    /// Screenshots still being written.
    writing: usize,
    sender: Sender<Result<String, String>>,
    receiver: Receiver<Result<String, String>>,
}

impl Screenshots {
    /// Screenshots saved in `folder`, or in "Tarn" in the user's Pictures
    /// folder when `folder` is empty.
    pub(crate) fn new(folder: &str) -> Self {
        let folder =
            if folder.trim().is_empty() { pictures_folder().join("Tarn") } else { folder.into() };
        let (sender, receiver) = mpsc::channel();
        Self { folder, requested: false, status: None, writing: 0, sender, receiver }
    }

    pub(crate) fn folder(&self) -> &Path {
        &self.folder
    }

    /// Asks for a screenshot of the next frame, unless several are still
    /// being written (a held key or quick clicks would otherwise pile up
    /// frames of a few hundred megabytes in memory).
    pub(crate) fn request(&mut self) {
        if self.writing < 2 {
            self.requested = true;
        } else {
            self.status = Some("Still saving the last ones…".to_owned());
        }
    }

    /// Whether any screenshot is still being written.
    pub(crate) fn busy(&self) -> bool {
        self.writing > 0
    }

    /// Writes `captured` on a thread of its own, named for the current
    /// local time.
    pub(crate) fn save(&mut self, captured: Captured) {
        if captured.png.is_none() && captured.exr.is_none() {
            self.status = Some("Nothing saved: this frame has no HDR image".to_owned());
            return;
        }
        let stem = match std::fs::create_dir_all(&self.folder) {
            Ok(()) => unused_stem(&self.folder, &timestamp()),
            Err(error) => {
                let message = format!("cannot create {}: {error}", self.folder.display());
                warn!("{message}");
                self.status = Some(message);
                return;
            }
        };
        let sender = self.sender.clone();
        self.writing += 1;
        self.status = Some("Saving…".to_owned());
        std::thread::spawn(move || {
            let result = write(&stem, captured).map_err(|error| error.to_string());
            // The viewer may have closed; then nobody is waiting for this.
            let _ = sender.send(result);
        });
    }

    /// Collects what the writing threads finished since the last frame.
    pub(crate) fn update(&mut self) {
        while let Ok(result) = self.receiver.try_recv() {
            self.finished(result);
        }
    }

    /// Waits for screenshots still being written, so that closing the
    /// viewer right after F12 does not lose one.
    pub(crate) fn finish(&mut self) {
        while self.writing > 0 {
            match self.receiver.recv() {
                Ok(result) => self.finished(result),
                Err(_) => break,
            }
        }
    }

    fn finished(&mut self, result: Result<String, String>) {
        self.writing = self.writing.saturating_sub(1);
        self.status = Some(match result {
            Ok(saved) => {
                info!("saved {saved} in {}", self.folder.display());
                format!("Saved {saved}")
            }
            Err(error) => {
                warn!("could not save a screenshot: {error}");
                format!("Not saved: {error}")
            }
        });
    }

    /// Opens the folder in Explorer (creating it if need be).
    pub(crate) fn open_folder(&mut self) {
        let opened = std::fs::create_dir_all(&self.folder)
            .and_then(|()| std::process::Command::new("explorer").arg(&self.folder).spawn());
        if let Err(error) = opened {
            self.status = Some(format!("Cannot open {}: {error}", self.folder.display()));
        }
    }
}

/// Writes the images and returns the names of the files written.
fn write(stem: &Path, captured: Captured) -> Result<String, Box<dyn Error>> {
    let mut written = Vec::new();
    if let Some((width, height, pixels)) = captured.png {
        let path = stem.with_extension("png");
        crate::save_png(&path, width, height, pixels)?;
        written.push(path);
    }
    if let Some((width, height, pixels, to_nits)) = captured.exr {
        let path = stem.with_extension("exr");
        crate::save_exr(&path, width, height, &pixels, to_nits, true)?;
        written.push(path);
    }
    let names: Vec<String> = written
        .iter()
        .filter_map(|path| path.file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .collect();
    Ok(names.join(" and "))
}

/// `folder`/`name`, or `folder`/`name`-2 and so on if that is taken by any
/// screenshot (two in the same second).
fn unused_stem(folder: &Path, name: &str) -> PathBuf {
    let taken = |stem: &Path| ["png", "exr"].iter().any(|ext| stem.with_extension(ext).exists());
    let mut stem = folder.join(name);
    let mut count = 2;
    while taken(&stem) {
        stem = folder.join(format!("{name}-{count}"));
        count += 1;
    }
    stem
}

/// "tarn-2026-12-04-121530": the local date and time, for file names that
/// sort in the order they were taken.
fn timestamp() -> String {
    // SAFETY: a plain query with no arguments.
    let now = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!(
        "tarn-{:04}-{:02}-{:02}-{:02}{:02}{:02}",
        now.wYear, now.wMonth, now.wDay, now.wHour, now.wMinute, now.wSecond
    )
}

/// The user's Pictures folder, wherever it is (OneDrive often moves it),
/// or "Pictures" in their profile if Windows cannot say.
fn pictures_folder() -> PathBuf {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Pictures, KF_FLAG_DEFAULT, SHGetKnownFolderPath};

    // SAFETY: FOLDERID_Pictures is a valid known-folder id; the returned
    // string is read once and then freed with CoTaskMemFree, as the
    // function's contract requires.
    let known = unsafe {
        SHGetKnownFolderPath(&FOLDERID_Pictures, KF_FLAG_DEFAULT, None).ok().and_then(|path| {
            let text = path.to_string().ok();
            CoTaskMemFree(Some(path.0.cast_const().cast()));
            text
        })
    };
    match known {
        Some(path) if !path.is_empty() => PathBuf::from(path),
        _ => {
            let profile = std::env::var_os("USERPROFILE").unwrap_or_default();
            PathBuf::from(profile).join("Pictures")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_round_trip() {
        for format in Format::ALL {
            assert_eq!(Format::parse(format.name()), Some(format));
        }
        assert_eq!(Format::parse("tiff"), None);
        assert!(Format::Both.png() && Format::Both.exr());
        assert!(Format::Png.png() && !Format::Png.exr());
        assert!(!Format::Exr.png() && Format::Exr.exr());
    }

    #[test]
    fn names_are_never_reused() {
        let folder = std::env::temp_dir().join(format!("tarn-shots-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let first = unused_stem(&folder, "shot");
        assert_eq!(first, folder.join("shot"));
        std::fs::write(first.with_extension("exr"), b"").unwrap();
        let second = unused_stem(&folder, "shot");
        assert_eq!(second, folder.join("shot-2"));
        std::fs::write(second.with_extension("png"), b"").unwrap();
        assert_eq!(unused_stem(&folder, "shot"), folder.join("shot-3"));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_pictures_folder_is_found() {
        let folder = pictures_folder();
        eprintln!("pictures folder: {}", folder.display());
        assert!(folder.is_absolute(), "{}", folder.display());
        assert!(timestamp().starts_with("tarn-20"));
    }
}
