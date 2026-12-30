use std::path::Path;

/// Formats the raw Windows command-line argument passed to `explorer.exe` to select
/// a specific file or directory while preserving spaces in paths.
pub fn format_select_raw_arg(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let cleaned = raw.replace('"', "");
    format!("/select,\"{cleaned}\"")
}

/// Returns `true` when `path` is a filesystem root (such as `D:\`) where opening the
/// folder directly is more reliable than passing `/select,`.
pub fn is_root_path(path: &Path) -> bool {
    path.parent().is_none()
}

/// Opens Windows Explorer with `path` selected (or opens the root directly for drive roots).
#[cfg(windows)]
pub fn reveal_in_explorer(path: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    if is_root_path(path) {
        return open_folder(path);
    }

    let raw = format_select_raw_arg(path);
    Command::new("explorer.exe")
        .raw_arg(raw)
        .spawn()
        .map(|_| ())
        .map_err(|err| format!("Failed to reveal in Explorer: {err}"))
}

#[cfg(not(windows))]
pub fn reveal_in_explorer(_path: &Path) -> Result<(), String> {
    Err("Reveal in Explorer is only supported on Windows.".to_owned())
}

/// Opens a directory directly in Windows Explorer.
#[cfg(windows)]
pub fn open_folder(path: &Path) -> Result<(), String> {
    use std::process::Command;

    Command::new("explorer.exe")
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|err| format!("Failed to open folder: {err}"))
}

#[cfg(not(windows))]
pub fn open_folder(_path: &Path) -> Result<(), String> {
    Err("Open Folder is only supported on Windows.".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_select_raw_arg_handles_spaces_and_nested_paths() {
        let path = Path::new(r"D:\My Games\Cool Title\game.exe");
        assert_eq!(
            format_select_raw_arg(path),
            r#"/select,"D:\My Games\Cool Title\game.exe""#
        );
    }

    #[test]
    fn format_select_raw_arg_strips_embedded_quotes() {
        let path = Path::new(r#"D:\Folder"Name\file.txt"#);
        assert_eq!(
            format_select_raw_arg(path),
            r#"/select,"D:\FolderName\file.txt""#
        );
    }

    #[test]
    fn is_root_path_detects_drive_roots() {
        assert!(is_root_path(Path::new(r"D:\")));
        assert!(is_root_path(Path::new(r"C:\")));
        assert!(!is_root_path(Path::new(r"D:\Games")));
        assert!(!is_root_path(Path::new(r"D:\Games\game.exe")));
    }
}
