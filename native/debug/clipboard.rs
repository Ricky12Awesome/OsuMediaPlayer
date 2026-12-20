use anyhow::{Result, bail};
use std::path::Path;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;

pub fn copy_media(path: &Path, original_name: &str) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        use anyhow::Context;
        use std::{
            env,
            fs::File,
            process::{Command, Stdio},
        };

        let mime = mime_for_name(original_name);
        let mut command =
            if env::var_os("WAYLAND_DISPLAY").is_some_and(|display| !display.is_empty()) {
                let mut command = Command::new("wl-copy");
                command.args(["--type", mime]);
                command
            } else if env::var_os("DISPLAY").is_some_and(|display| !display.is_empty()) {
                let mut command = Command::new("xclip");
                command.args(["-selection", "clipboard", "-in", "-target", mime]);
                command
            } else {
                bail!("No Wayland or X11 clipboard session is available");
            };
        let input = File::open(path).with_context(|| format!("Opening {}", path.display()))?;
        let status = command
            .stdin(input)
            .stdout(Stdio::null())
            .status()
            .with_context(|| format!("Starting {}", command.get_program().to_string_lossy()))?;
        if !status.success() {
            bail!(
                "{} exited with {status}",
                command.get_program().to_string_lossy()
            );
        }
        Ok(())
    }
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        use anyhow::Context;

        let bytes = std::fs::read(path).with_context(|| format!("Reading {}", path.display()))?;
        validate_media_bytes(&bytes)?;
        let mime = mime_for_name(original_name);
        #[cfg(target_os = "macos")]
        return macos::copy(&bytes, mime);
        #[cfg(target_os = "windows")]
        return windows::copy(&bytes, mime);
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        let _ = (path, original_name);
        bail!("Copying original media is unsupported on this platform");
    }
}

#[cfg(any(target_os = "macos", target_os = "windows", test))]
fn validate_media_bytes(bytes: &[u8]) -> Result<()> {
    if bytes.is_empty() {
        bail!("Cannot copy an empty media file");
    }
    Ok(())
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows", test))]
fn mime_for_name(name: &str) -> &'static str {
    let extension = Path::new(name)
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default();
    match extension.to_ascii_lowercase().as_str() {
        "mp3" => "audio/mpeg",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "aac" => "audio/aac",
        "m4a" => "audio/mp4",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "ogv" => "video/ogg",
        "mov" => "video/quicktime",
        "avi" => "video/x-msvideo",
        "flv" => "video/x-flv",
        "wmv" => "video/x-ms-wmv",
        "mpg" | "mpeg" => "video/mpeg",
        "mkv" => "video/x-matroska",
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "avif" => "image/avif",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_empty_media_and_accepts_binary_bytes() {
        assert!(validate_media_bytes(&[]).is_err());
        assert!(validate_media_bytes(&[0, 255, 0]).is_ok());
    }

    #[test]
    fn uses_original_extension_for_clipboard_mime() {
        assert_eq!(mime_for_name("set/audio.OGG"), "audio/ogg");
        assert_eq!(mime_for_name("video.mp4"), "video/mp4");
        assert_eq!(mime_for_name("background.png"), "image/png");
        assert_eq!(mime_for_name("unknown"), "application/octet-stream");
    }
}
