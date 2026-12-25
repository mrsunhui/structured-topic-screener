//! Best-effort desktop integration for Linux AppImage launches.
//!
//! A portable AppImage does not install the desktop file that is stored inside
//! it. GNOME and KDE therefore fall back to the generic dock/taskbar icon and
//! file managers usually show a generic AppImage file icon. On launch we write
//! a small user-level desktop entry whose file name matches the GTK app_id
//! (`structured-topic-screener`) and point it at this AppImage.

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const DESKTOP_ID: &str = "structured-topic-screener";
const APP_NAME: &str = "结构化选题成熟度筛查";

const ICONS: &[(&str, &[u8])] = &[
    ("32x32", include_bytes!("../icons/32x32.png")),
    ("128x128", include_bytes!("../icons/128x128.png")),
    ("256x256", include_bytes!("../icons/128x128@2x.png")),
];

fn data_home() -> Option<PathBuf> {
    if let Some(value) = env::var_os("XDG_DATA_HOME") {
        let path = PathBuf::from(value);
        if path.is_absolute() {
            return Some(path);
        }
    }
    env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(|home| PathBuf::from(home).join(".local/share"))
}

fn quote_exec(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let mut out = String::with_capacity(raw.len() + 2);
    out.push('"');
    for ch in raw.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '%' => out.push_str("%%"),
            '\n' | '\r' => {}
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

fn file_uri(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let mut out = String::from("file://");
    for byte in raw.bytes() {
        let unreserved =
            byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/');
        if unreserved {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn desktop_entry(appimage: &Path, icon: &Path) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName={APP_NAME}\nComment={APP_NAME}\nExec={}\nIcon={}\nTerminal=false\nCategories=Education;Science;\nStartupWMClass={DESKTOP_ID}\n",
        quote_exec(appimage),
        icon.display()
    )
}

fn write_if_changed(path: &Path, contents: &[u8]) -> io::Result<bool> {
    if fs::read(path).is_ok_and(|old| old == contents) {
        return Ok(false);
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, contents)?;
    Ok(true)
}

fn set_appimage_file_icon(appimage: &Path, icon: &Path) {
    // Only GNOME/Nautilus uses this metadata, and `gio` may not be installed.
    let _ = Command::new("gio")
        .args(["set", "-t", "string"])
        .arg(appimage)
        .arg("metadata::custom-icon")
        .arg(file_uri(icon))
        .status();
}

/// Called only when the AppImage environment variable is present.
pub fn integrate_appimage(appimage: &Path) -> io::Result<()> {
    let Some(data_home) = data_home() else {
        return Ok(());
    };
    let icon_base = data_home.join("icons/hicolor");
    let applications = data_home.join("applications");
    let icon_path = icon_base
        .join("256x256")
        .join("apps")
        .join(format!("{DESKTOP_ID}.png"));
    let desktop_path = applications.join(format!("{DESKTOP_ID}.desktop"));

    let mut changed = write_if_changed(
        &desktop_path,
        desktop_entry(appimage, &icon_path).as_bytes(),
    )?;
    for (size, png) in ICONS {
        let icon_path = icon_base
            .join(size)
            .join("apps")
            .join(format!("{DESKTOP_ID}.png"));
        changed |= write_if_changed(&icon_path, png)?;
    }
    if changed {
        let _ = Command::new("update-desktop-database")
            .arg(&applications)
            .status();
    }
    set_appimage_file_icon(appimage, &icon_path);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_entry_matches_the_gtk_app_id_and_quotes_the_appimage_path() {
        let entry = desktop_entry(
            Path::new("/media/u/My USB/结构化 App/image.appimage"),
            Path::new(
                "/home/u/.local/share/icons/hicolor/256x256/apps/structured-topic-screener.png",
            ),
        );
        assert!(entry.contains("\nStartupWMClass=structured-topic-screener\n"));
        assert!(entry.contains(
            "\nIcon=/home/u/.local/share/icons/hicolor/256x256/apps/structured-topic-screener.png\n"
        ));
        assert!(entry.contains("Exec=\"/media/u/My USB/结构化 App/image.appimage\"\n"));
    }

    #[test]
    fn file_uri_escapes_spaces_and_non_ascii_bytes() {
        assert_eq!(
            file_uri(Path::new("/home/u/a b/图.png")),
            "file:///home/u/a%20b/%E5%9B%BE.png"
        );
    }
}
