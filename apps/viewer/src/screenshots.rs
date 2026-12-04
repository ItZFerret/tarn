//! Screenshots taken while flying around (F12, or the panel's button):
//! PNGs saved to a folder in the user's Pictures (or `app.screenshot.folder`).
//!
//! A screenshot is not the frame on screen but a frame of its own, rendered
//! at 4K (see [`size_for`]) without the panel: the renderer is switched to
//! that size for [`SETTLE_FRAMES`] frames of the same view, so that FSR and
//! the denoiser gather a full history at the new size, the last of them is
//! read back, and the renderer goes back to the window's size. The window
//! stands still meanwhile, for a second or so. With frame generation on, the
//! frame on screen is saved instead (rendering frames it does not see is
//! untried).
//!
//! Encoding and writing happen on a thread of their own.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};

use tracing::{info, warn};

/// The size screenshots are rendered at, for a 16:9 window.
pub(crate) const SIZE: (u32, u32) = (3840, 2160);

/// Frames rendered at the screenshot's size before the one that is saved:
/// the renderer's histories (FSR's, the denoiser's, the clouds') start over
/// at a new size and need this many to settle.
pub(crate) const SETTLE_FRAMES: u32 = 32;

/// The size to render a screenshot of a `window`-sized view at: as large as
/// fits in [`SIZE`] with the window's shape, never smaller than the window.
pub(crate) fn size_for(window: (u32, u32)) -> (u32, u32) {
    let (width, height) = (window.0.max(1) as f32, window.1.max(1) as f32);
    let scale = (SIZE.0 as f32 / width).min(SIZE.1 as f32 / height).max(1.0);
    let even = |value: f32| (((value * 0.5).round() as u32) * 2).max(2);
    (even(width * scale), even(height * scale))
}

/// A frame read back from the GPU: 8-bit sRGB RGBA pixels.
pub(crate) struct Captured {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixels: Vec<u8>,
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
    /// 4K frames in memory).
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

/// Writes the PNG and returns what to report.
fn write(stem: &Path, captured: Captured) -> Result<String, Box<dyn Error>> {
    let path = stem.with_extension("png");
    let Captured { width, height, pixels } = captured;
    crate::save_png(&path, width, height, pixels)?;
    let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    Ok(format!("{name} ({width} x {height})"))
}

/// `folder`/`name`, or `folder`/`name`-2 and so on if that is taken by any
/// screenshot (two in the same second).
fn unused_stem(folder: &Path, name: &str) -> PathBuf {
    let taken = |stem: &Path| stem.with_extension("png").exists();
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
    fn screenshots_are_4k_in_the_window_shape() {
        assert_eq!(size_for((1600, 900)), (3840, 2160));
        assert_eq!(size_for((1920, 1080)), (3840, 2160));
        assert_eq!(size_for((2560, 1440)), (3840, 2160));
        // Wider than 16:9 is limited by the width, taller by the height.
        assert_eq!(size_for((3440, 1440)), (3840, 1608));
        assert_eq!(size_for((1600, 1200)), (2880, 2160));
        // Never smaller than the window.
        assert_eq!(size_for((5120, 2880)), (5120, 2880));
    }

    #[test]
    fn names_are_never_reused() {
        let folder = std::env::temp_dir().join(format!("tarn-shots-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let first = unused_stem(&folder, "shot");
        assert_eq!(first, folder.join("shot"));
        std::fs::write(first.with_extension("png"), b"").unwrap();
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
