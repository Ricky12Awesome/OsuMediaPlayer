//! Process setup that only Linux needs.

use anyhow::{Result, ensure};
use std::env;

/// Changes the environment, so call this before starting any threads.
pub fn prepare() -> Result<()> {
    let is_set = |name| env::var_os(name).is_some_and(|value| !value.is_empty());
    // GPUI would keep running with a window that is never shown.
    ensure!(
        is_set("WAYLAND_DISPLAY") || is_set("DISPLAY"),
        "No Wayland or X11 display is available"
    );
    if !is_set("XCURSOR_THEME")
        && let Some(theme) = gtk_settings_cursor_theme()
    {
        // SAFETY: the caller has not started any threads.
        unsafe { env::set_var("XCURSOR_THEME", theme) };
    }
    #[cfg(target_env = "gnu")]
    configure_allocator();
    Ok(())
}

/// GPUI uses the compositor's cursor where possible. Its Xcursor fallback doesn't
/// read GTK settings on desktops that omit `XCURSOR_THEME`.
fn gtk_settings_cursor_theme() -> Option<String> {
    let config = dirs::config_dir()?;
    ["gtk-4.0/settings.ini", "gtk-3.0/settings.ini"]
        .into_iter()
        .find_map(|path| {
            let settings = std::fs::read_to_string(config.join(path)).ok()?;
            cursor_theme(&settings).map(str::to_owned)
        })
}

fn cursor_theme(settings: &str) -> Option<&str> {
    settings.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        let name = value.trim().trim_matches('"');
        (key.trim() == "gtk-cursor-theme-name"
            && !matches!(name, "" | "." | "..")
            && !name.contains(['/', '\0']))
        .then_some(name)
    })
}

#[cfg(target_env = "gnu")]
fn configure_allocator() {
    // Large temporary artwork and video buffers otherwise raise glibc's adaptive
    // mmap threshold. Each worker can then retain several decoded images in its heap.
    let tunables = env::var("GLIBC_TUNABLES").unwrap_or_default();
    for (option, value, variable, tunable) in [
        (
            libc::M_MMAP_THRESHOLD,
            512 * 1024,
            "MALLOC_MMAP_THRESHOLD_",
            "glibc.malloc.mmap_threshold=",
        ),
        (
            libc::M_ARENA_MAX,
            4,
            "MALLOC_ARENA_MAX",
            "glibc.malloc.arena_max=",
        ),
    ] {
        if env::var_os(variable).is_none() && !tunables.split(':').any(|v| v.starts_with(tunable)) {
            // SAFETY: called once before starting any GPUI or playback workers.
            unsafe { libc::mallopt(option, value) };
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::{io, process::Command};

    /// Runs the test called `name` again through `command`, so that it can have its own
    /// environment. Returns whether this already is that second run.
    pub(crate) fn rerun(name: &str, command: &mut Command) -> io::Result<bool> {
        const CHILD: &str = "OMP_TEST_CHILD";
        if env::var_os(CHILD).is_some() {
            return Ok(true);
        }
        let status = command.args(["--exact", name]).env(CHILD, "1").status()?;
        assert!(status.success(), "{name} failed in its own process");
        Ok(false)
    }

    #[test]
    fn startup_needs_a_display() -> Result<()> {
        let mut command = Command::new(env::current_exe()?);
        command.env_remove("WAYLAND_DISPLAY").env("DISPLAY", "");
        if rerun("linux::tests::startup_needs_a_display", &mut command)? {
            assert!(prepare().is_err());
        }
        Ok(())
    }

    #[test]
    fn gtk_pointer_theme_uses_the_cursor_setting() {
        let config = "[Settings]\ngtk-theme-name=Dark\ngtk-cursor-theme-name = \"Breeze Light\"\n";
        assert_eq!(cursor_theme(config), Some("Breeze Light"));
        assert_eq!(cursor_theme("gtk-cursor-theme-size=24"), None);
        assert_eq!(cursor_theme("gtk-cursor-theme-name=../theme"), None);
    }
}
