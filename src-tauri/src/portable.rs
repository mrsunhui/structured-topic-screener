//! Data-directory resolution for portable (USB / portable-disk) use.

use std::path::{Path, PathBuf};

pub const PORTABLE_MARKER: &str = "portable.mode";
const MAX_MARKER_DEPTH: usize = 6;

/// Locate the portable folder by walking up from an executable (or AppImage)
/// path until a `portable.mode` marker is found.
pub fn portable_root_from(anchor: &Path) -> Option<PathBuf> {
    let start = if anchor.is_dir() {
        anchor
    } else {
        anchor.parent()?
    };
    for directory in start.ancestors().take(MAX_MARKER_DEPTH) {
        if directory.join(PORTABLE_MARKER).exists() {
            return Some(directory.to_path_buf());
        }
    }
    None
}

/// Resolve the data directory:
/// 1. an explicit `SCREENER_DATA_DIR` override;
/// 2. `<portable folder>/data` when a `portable.mode` marker is found;
/// 3. the normal Tauri app-data directory.
pub fn resolve_data_dir(
    env_override: Option<&Path>,
    executable: Option<&Path>,
    appimage: Option<&Path>,
    app_data: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(path) = env_override {
        if !path.as_os_str().is_empty() {
            return Some(path.to_path_buf());
        }
    }
    if let Some(anchor) = appimage.or(executable) {
        if let Some(root) = portable_root_from(anchor) {
            return Some(root.join("data"));
        }
    }
    app_data.map(Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn fresh_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system time")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "structured-topic-screener-{tag}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("temp dir");
        path
    }

    #[test]
    fn env_override_wins_over_portable_marker() {
        let root = fresh_dir("env-wins");
        fs::write(root.join(PORTABLE_MARKER), "").unwrap();
        let custom = root.join("custom-data");
        let exe = root.join("01-macOS/App.app/Contents/MacOS/app");
        let app_data = root.join("app-data");
        let got = resolve_data_dir(Some(&custom), Some(&exe), None, Some(&app_data));
        assert_eq!(got, Some(custom));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn finds_portable_root_from_a_macos_app_bundle() {
        let root = fresh_dir("macos-app");
        fs::write(root.join(PORTABLE_MARKER), "").unwrap();
        let exe = root.join("01-macOS/结构化选题成熟度筛查.app/Contents/MacOS/app");
        let app_data = root.join("app-data");
        let got = resolve_data_dir(None, Some(&exe), None, Some(&app_data));
        assert_eq!(got, Some(root.join("data")));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn linux_appimage_uses_its_real_file_path_before_current_exe() {
        let root = fresh_dir("linux-appimage");
        fs::write(root.join(PORTABLE_MARKER), "").unwrap();
        let image = root.join("03-Linux/结构化选题成熟度筛查.AppImage");
        // current_exe inside an AppImage points at a temporary mount, not at the USB.
        let mounted_exe = Path::new("/tmp/.mount_screener/usr/bin/app");
        let got = resolve_data_dir(None, Some(mounted_exe), Some(&image), None);
        assert_eq!(got, Some(root.join("data")));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn falls_back_to_app_data_without_marker() {
        let root = fresh_dir("fallback");
        let exe = root.join("somewhere/app");
        let app_data = root.join("app-data");
        let got = resolve_data_dir(None, Some(&exe), None, Some(&app_data));
        assert_eq!(got, Some(app_data));
        fs::remove_dir_all(root).unwrap();
    }
}
