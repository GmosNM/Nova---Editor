use super::*;

pub(super) fn install_panic_reporter() {
    let main_thread = std::thread::current().id();
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        previous_hook(info);
        if std::thread::current().id() == main_thread {
            let message = wide(&format!(
                "Nova encountered an unexpected error:\n\n{info}\n\nPress Ctrl+C to copy this message."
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

pub(super) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

pub(super) fn choose_file(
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

pub(super) fn confirm_discard() -> bool {
    let message = wide("Discard unsaved changes?");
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

pub(super) fn confirm_external_overwrite(path: &Path) -> bool {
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
