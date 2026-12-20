use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    os::windows::ffi::OsStrExt,
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

use windows_sys::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};

static NEXT_ATOMIC_SAVE_ID: AtomicU64 = AtomicU64::new(0);

fn wide_api_path(path: &Path) -> Vec<u16> {
    let raw: Vec<u16> = path.as_os_str().encode_wide().collect();
    let prefixed = raw.starts_with(&[b'\\' as u16, b'\\' as u16, b'?' as u16, b'\\' as u16])
        || raw.starts_with(&[b'\\' as u16, b'.' as u16, b'\\' as u16]);
    let absolute = raw.len() >= 3 && (raw[0] as u8).is_ascii_alphabetic() && raw[1] == b':' as u16 && raw[2] == b'\\' as u16;
    let unc = raw.len() >= 2 && raw[0] == b'\\' as u16 && raw[1] == b'\\' as u16;
    if prefixed || (!absolute && !unc) {
        return raw.into_iter().chain(std::iter::once(0)).collect();
    }
    let extended: Vec<u16> = if unc {
        [b'\\', b'\\', b'?', b'\\', b'U', b'N', b'C', b'\\']
            .into_iter()
            .map(|byte| byte as u16)
            .chain(raw.into_iter().skip(2))
            .collect()
    } else {
        [b'\\', b'\\', b'?', b'\\']
            .into_iter()
            .map(|byte| byte as u16)
            .chain(raw)
            .collect()
    };
    extended.into_iter().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::fs::OpenOptionsExt;

    fn temp_dir(label: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "nova-fs-{label}-{}-{}",
            std::process::id(),
            NEXT_ATOMIC_SAVE_ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn atomic_replace_supports_long_extended_paths() {
        let root = temp_dir("long");
        let mut directory = fs::canonicalize(&root).unwrap();
        for index in 0..10 {
            directory.push(format!("long-segment-{index:02}-abcdefghijklmnopqrstuvwxyz"));
        }
        fs::create_dir_all(&directory).unwrap();
        let file = directory.join("document.txt");
        assert!(file.as_os_str().len() > 260);
        atomic_replace_file(&file, b"first").unwrap();
        atomic_replace_file(&file, b"second version").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"second version");
        let wide = wide_api_path(&file);
        assert!(wide.starts_with(&[b'\\' as u16, b'\\' as u16, b'?' as u16, b'\\' as u16]));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn wide_api_path_prefixes_absolute_and_unc_paths_only() {
        fn wide_to_string(wide: &[u16]) -> String {
            assert_eq!(wide.last(), Some(&0));
            std::ffi::OsString::from_wide(&wide[..wide.len().saturating_sub(1)])
                .to_string_lossy()
                .into_owned()
        }
        assert_eq!(wide_to_string(&wide_api_path(Path::new(r"C:\work\a.txt"))), r"\\?\C:\work\a.txt");
        assert_eq!(wide_to_string(&wide_api_path(Path::new(r"\\server\share\a.txt"))), r"\\?\UNC\server\share\a.txt");
        assert_eq!(wide_to_string(&wide_api_path(Path::new(r"relative\a.txt"))), r"relative\a.txt");
        assert_eq!(wide_to_string(&wide_api_path(Path::new(r"\\?\C:\already\a.txt"))), r"\\?\C:\already\a.txt");
    }

    #[test]
    fn locked_destination_keeps_original_and_cleans_temp_file() {
        let root = temp_dir("locked");
        let file = root.join("target.txt");
        fs::write(&file, b"original").unwrap();
        let guard = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&file)
            .unwrap();
        assert!(atomic_replace_file(&file, b"replacement").is_err());
        drop(guard);
        assert_eq!(fs::read(&file).unwrap(), b"original");
        let names: Vec<String> = fs::read_dir(&root)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["target.txt"]);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn atomic_replace_reports_missing_parent_and_case_insensitive_collisions() {
        let root = temp_dir("collision");
        let file = root.join("CaseFile.TXT");
        fs::write(&file, b"case").unwrap();
        let alternate = root.join("casefile.txt");
        assert!(alternate.exists());
        assert_eq!(
            fs::canonicalize(&alternate).unwrap(),
            fs::canonicalize(&file).unwrap()
        );
        let missing = root.join("removed-parent").join("file.txt");
        assert!(atomic_replace_file(&missing, b"data").is_err());
        assert!(!root.join("removed-parent").exists());
        let _ = fs::remove_dir_all(&root);
    }
}

pub(crate) fn atomic_replace_file(path: &Path, content: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if path.file_name().is_none() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "save path has no file name",
        ));
    }

    let mut temporary_path = None;
    let mut temporary_file = None;
    for _ in 0..10 {
        let id = NEXT_ATOMIC_SAVE_ID.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".tt-save-{}-{id}.tmp", std::process::id()));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => {
                temporary_path = Some(candidate);
                temporary_file = Some(file);
                break;
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }

    let temporary_path = temporary_path.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::AlreadyExists,
            "could not allocate a temporary save file",
        )
    })?;
    let mut temporary_file = temporary_file.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::Other,
            "temporary save file was allocated without an open file",
        )
    })?;
    let write_result = temporary_file
        .write_all(content)
        .and_then(|()| temporary_file.sync_all());
    drop(temporary_file);
    let result = write_result.and_then(|()| {
        let source = wide_api_path(&temporary_path);
        let destination = wide_api_path(path);
        let flags = MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH;
        if unsafe { MoveFileExW(source.as_ptr(), destination.as_ptr(), flags) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    });

    if let Err(error) = result {
        if let Err(cleanup_error) = fs::remove_file(&temporary_path) {
            if cleanup_error.kind() != io::ErrorKind::NotFound {
                return Err(io::Error::new(
                    error.kind(),
                    format!(
                        "{error}; additionally failed to remove temporary file: {cleanup_error}"
                    ),
                ));
            }
        }
        return Err(error);
    }
    Ok(())
}
