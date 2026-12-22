use std::{
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    ptr::null_mut,
};

use windows_sys::Win32::UI::{
    Controls::Dialogs::{
        CommDlgExtendedError, GetOpenFileNameW, GetSaveFileNameW, OFN_ALLOWMULTISELECT,
        OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
    },
    Shell::{
        BIF_EDITBOX, BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS, BROWSEINFOW, SHBrowseForFolderW,
        SHGetPathFromIDListW,
    },
    WindowsAndMessaging::{MB_ICONERROR, MB_ICONWARNING, MB_OK, MB_YESNO, MessageBoxW},
};

pub(crate) fn install_panic_reporter() {
    let main_thread = std::thread::current().id();
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let report = crate::platform::crash::record_panic(info);
        previous_hook(info);
        if std::thread::current().id() == main_thread {
            let detail = report
                .as_ref()
                .map(|path| format!("\n\nA crash report was saved to:\n{}", path.display()))
                .unwrap_or_default();
            let message = wide(&format!(
                "Nova encountered an unexpected error:\n\n{info}{detail}\n\nPress Ctrl+C to copy this message."
            ));
            let title = wide("Nova error");
            unsafe {
                MessageBoxW(
                    null_mut(),
                    message.as_ptr(),
                    title.as_ptr(),
                    MB_OK | MB_ICONERROR,
                );
            }
        }
    }));
}

pub(crate) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

pub(crate) fn show_error(title: &str, message: &str) {
    let message = wide(message);
    let title = wide(title);
    unsafe {
        MessageBoxW(
            null_mut(),
            message.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

pub(crate) fn choose_file(
    save: bool,
    current: Option<&PathBuf>,
) -> Result<Option<PathBuf>, String> {
    choose_file_with_options(save, current, None, &[])
}

pub(crate) fn choose_file_with_options(
    save: bool,
    current: Option<&PathBuf>,
    title: Option<&str>,
    filters: &[(String, Vec<String>)],
) -> Result<Option<PathBuf>, String> {
    if save {
        return choose_save_file(current, title, filters);
    }
    Ok(choose_files_with_options(current, title, filters, false)?
        .into_iter()
        .next())
}

pub(crate) fn choose_files_with_options(
    current: Option<&PathBuf>,
    title: Option<&str>,
    filters: &[(String, Vec<String>)],
    allow_many: bool,
) -> Result<Vec<PathBuf>, String> {
    let mut filename = vec![0u16; 65_536];
    let mut initial_dir = None;
    if let Some(path) = current {
        if path.is_dir() {
            initial_dir = Some(wide(&path.to_string_lossy()));
        } else {
            let encoded: Vec<u16> = path.as_os_str().encode_wide().collect();
            let count = encoded.len().min(filename.len() - 1);
            filename[..count].copy_from_slice(&encoded[..count]);
        }
    }

    let filter = dialog_filter_wide(filters);
    let title = wide(title
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .unwrap_or("Open"));
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: null_mut(),
        lpstrFilter: filter.as_ptr(),
        lpstrFile: filename.as_mut_ptr(),
        nMaxFile: filename.len() as u32,
        lpstrInitialDir: initial_dir.as_ref().map_or(null_mut(), |dir| dir.as_ptr()),
        lpstrTitle: title.as_ptr(),
        Flags: OFN_PATHMUSTEXIST
            | OFN_FILEMUSTEXIST
            | OFN_EXPLORER
            | if allow_many { OFN_ALLOWMULTISELECT } else { 0 },
        ..Default::default()
    };

    let selected = unsafe { GetOpenFileNameW(&mut dialog) };
    if selected == 0 {
        let error = unsafe { CommDlgExtendedError() };
        return if error == 0 {
            Ok(Vec::new())
        } else {
            Err(format!("File dialog failed (error {error:#x})"))
        };
    }
    if !allow_many {
        return Ok(single_dialog_path(&filename).into_iter().collect());
    }
    let segments = dialog_path_segments(&filename);
    if segments.is_empty() {
        return Err("File dialog returned an empty path".to_string());
    }
    if segments.len() == 1 {
        return Ok(vec![PathBuf::from(&segments[0])]);
    }
    let base = PathBuf::from(&segments[0]);
    Ok(segments[1..]
        .iter()
        .take(512)
        .map(|name| base.join(name))
        .collect())
}

fn choose_save_file(
    current: Option<&PathBuf>,
    title: Option<&str>,
    filters: &[(String, Vec<String>)],
) -> Result<Option<PathBuf>, String> {
    let mut filename = vec![0u16; 32_768];
    let mut initial_dir = None;
    if let Some(path) = current {
        if path.is_dir() {
            initial_dir = Some(wide(&path.to_string_lossy()));
        } else {
            let encoded: Vec<u16> = path.as_os_str().encode_wide().collect();
            let count = encoded.len().min(filename.len() - 1);
            filename[..count].copy_from_slice(&encoded[..count]);
        }
    }

    let filter = dialog_filter_wide(filters);
    let title = wide(title
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .unwrap_or("Save As"));
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: null_mut(),
        lpstrFilter: filter.as_ptr(),
        lpstrFile: filename.as_mut_ptr(),
        nMaxFile: filename.len() as u32,
        lpstrInitialDir: initial_dir.as_ref().map_or(null_mut(), |dir| dir.as_ptr()),
        lpstrTitle: title.as_ptr(),
        Flags: OFN_PATHMUSTEXIST | OFN_OVERWRITEPROMPT | OFN_EXPLORER,
        ..Default::default()
    };

    let selected = unsafe { GetSaveFileNameW(&mut dialog) };
    if selected == 0 {
        let error = unsafe { CommDlgExtendedError() };
        return if error == 0 {
            Ok(None)
        } else {
            Err(format!("File dialog failed (error {error:#x})"))
        };
    }
    Ok(single_dialog_path(&filename))
}

fn single_dialog_path(filename: &[u16]) -> Option<PathBuf> {
    let length = filename
        .iter()
        .position(|ch| *ch == 0)
        .unwrap_or(filename.len());
    if length == 0 {
        return None;
    }
    Some(PathBuf::from(std::ffi::OsString::from_wide(
        &filename[..length],
    )))
}

fn dialog_path_segments(filename: &[u16]) -> Vec<String> {
    let mut segments = Vec::new();
    let mut start = 0usize;
    for index in 0..filename.len() {
        if filename[index] != 0 {
            continue;
        }
        if index == start {
            break;
        }
        if let Ok(text) = String::from_utf16(&filename[start..index])
            && !text.is_empty()
        {
            segments.push(text);
        }
        start = index + 1;
    }
    segments
}

fn dialog_filter_wide(filters: &[(String, Vec<String>)]) -> Vec<u16> {
    let mut out = Vec::new();
    for (name, patterns) in filters {
        let name = name.replace('\0', "");
        let label = if name.trim().is_empty() {
            "Files"
        } else {
            name.trim()
        };
        let patterns = patterns
            .iter()
            .filter_map(|pattern| {
                let pattern = pattern.replace('\0', "");
                let pattern = pattern.trim();
                if pattern.is_empty() {
                    return None;
                }
                if pattern.contains('*') || pattern.contains('?') {
                    Some(pattern.to_string())
                } else if pattern.starts_with('.') {
                    Some(format!("*{pattern}"))
                } else {
                    Some(format!("*.{pattern}"))
                }
            })
            .collect::<Vec<_>>()
            .join(";");
        if patterns.is_empty() {
            continue;
        }
        let entry = format!("{label}\0{patterns}\0");
        out.extend(entry.encode_utf16());
    }
    if out.is_empty() {
        out.extend("Text Files\0*.txt\0".encode_utf16());
    }
    out.extend("All Files\0*.*\0".encode_utf16());
    out.push(0);
    out
}

pub(crate) fn choose_folder(title: &str) -> Result<Option<PathBuf>, String> {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Com::{
            COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree,
        };
        let _ = CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED as u32);
        let title_wide = wide(title);
        let mut display_name = vec![0u16; 260];
        let browse = BROWSEINFOW {
            hwndOwner: null_mut(),
            pidlRoot: null_mut(),
            pszDisplayName: display_name.as_mut_ptr(),
            lpszTitle: title_wide.as_ptr(),
            ulFlags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE | BIF_EDITBOX,
            lpfn: None,
            lParam: 0,
            iImage: 0,
        };
        let pidl = SHBrowseForFolderW(&browse);
        if pidl.is_null() {
            return Ok(None);
        }
        let mut path = vec![0u16; 32_768];
        let selected = SHGetPathFromIDListW(pidl, path.as_mut_ptr());
        CoTaskMemFree(pidl.cast());
        if selected == 0 {
            return Ok(None);
        }
        let length = path.iter().position(|unit| *unit == 0).unwrap_or(path.len());
        Ok(Some(PathBuf::from(std::ffi::OsString::from_wide(
            &path[..length],
        ))))
    }
    #[cfg(not(windows))]
    {
        let _ = title;
        Err("folder picker is only supported on Windows".to_owned())
    }
}

pub(crate) fn confirm_discard() -> bool {    let message = wide("Discard unsaved changes?");
    let title = wide("Unsaved changes");
    unsafe {
        MessageBoxW(
            null_mut(),
            message.as_ptr(),
            title.as_ptr(),
            MB_YESNO | MB_ICONWARNING,
        ) == 6
    }
}

pub(crate) fn confirm_external_overwrite(path: &Path) -> bool {
    let message = wide(&format!(
        "{} has changed or is no longer readable on disk. Overwrite it?",
        path.display()
    ));
    let title = wide("File changed outside the editor");
    unsafe {
        MessageBoxW(
            null_mut(),
            message.as_ptr(),
            title.as_ptr(),
            MB_YESNO | MB_ICONWARNING,
        ) == 6
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialog_path_segments_parse_single_and_multi_select_buffers() {
        let single: Vec<u16> = "C:\\work\\a.txt\0".encode_utf16().collect();
        assert_eq!(dialog_path_segments(&single), vec!["C:\\work\\a.txt"]);
        let multi: Vec<u16> = "C:\\work\0a.txt\0b.md\0\0".encode_utf16().collect();
        assert_eq!(
            dialog_path_segments(&multi),
            vec!["C:\\work", "a.txt", "b.md"]
        );
    }

    #[test]
    fn dialog_filter_builds_wildcards_and_all_files_fallback() {
        let filter = dialog_filter_wide(&[(
            "Markdown".to_string(),
            vec!["md".to_string(), ".markdown".to_string(), "*.txt".to_string()],
        )]);
        let text = String::from_utf16(&filter[..filter.len() - 1]).unwrap();
        assert!(text.contains("Markdown\0*.md;*.markdown;*.txt\0"));
        assert!(text.ends_with("All Files\0*.*\0"));

        let default = dialog_filter_wide(&[]);
        let text = String::from_utf16(&default[..default.len() - 1]).unwrap();
        assert!(text.contains("Text Files\0*.txt\0"));
    }
}
