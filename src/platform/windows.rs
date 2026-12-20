use std::{
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    ptr::null_mut,
};

use windows_sys::Win32::UI::{
    Controls::Dialogs::{
        CommDlgExtendedError, GetOpenFileNameW, GetSaveFileNameW, OFN_FILEMUSTEXIST,
        OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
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
    let mut filename = vec![0u16; 32_768];
    if let Some(path) = current {
        let encoded: Vec<u16> = path.as_os_str().encode_wide().collect();
        let count = encoded.len().min(filename.len() - 1);
        filename[..count].copy_from_slice(&encoded[..count]);
    }

    let filter = wide("Text Files\0*.txt\0All Files\0*.*\0");
    let title = wide(if save { "Save As" } else { "Open" });
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: null_mut(),
        lpstrFilter: filter.as_ptr(),
        lpstrFile: filename.as_mut_ptr(),
        nMaxFile: filename.len() as u32,
        lpstrTitle: title.as_ptr(),
        Flags: OFN_PATHMUSTEXIST
            | if save {
                OFN_OVERWRITEPROMPT
            } else {
                OFN_FILEMUSTEXIST
            },
        ..Default::default()
    };

    let selected = unsafe {
        if save {
            GetSaveFileNameW(&mut dialog)
        } else {
            GetOpenFileNameW(&mut dialog)
        }
    };
    if selected == 0 {
        let error = unsafe { CommDlgExtendedError() };
        return if error == 0 {
            Ok(None)
        } else {
            Err(format!("File dialog failed (error {error:#x})"))
        };
    }

    let length = filename
        .iter()
        .position(|ch| *ch == 0)
        .unwrap_or(filename.len());
    Ok(Some(PathBuf::from(std::ffi::OsString::from_wide(
        &filename[..length],
    ))))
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
