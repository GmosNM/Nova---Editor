use super::*;

pub(super) fn atomic_replace_file(path: &Path, content: &[u8]) -> io::Result<()> {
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
        let source: Vec<u16> = temporary_path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let destination: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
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

pub(super) fn app_data_directory() -> io::Result<PathBuf> {
    env::var_os("APPDATA")
        .or_else(|| env::var_os("LOCALAPPDATA"))
        .map(PathBuf::from)
        .map(|path| path.join("Nova"))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "APPDATA and LOCALAPPDATA are not configured",
            )
        })
}

pub(super) fn load_editor_config(directory: &Path) -> io::Result<EditorConfig> {
    fs::create_dir_all(directory)?;
    let path = directory.join("config.json");
    match fs::read(&path) {
        Ok(contents) => {
            let mut config: EditorConfig = serde_json::from_slice(&contents)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
            if config.migrate() {
                let _ = save_editor_config(directory, &config);
            }
            Ok(config)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let config = EditorConfig::default();
            save_editor_config(directory, &config)?;
            Ok(config)
        }
        Err(error) => Err(error),
    }
}

pub(super) fn save_editor_config(directory: &Path, config: &EditorConfig) -> io::Result<()> {
    fs::create_dir_all(directory)?;
    let contents = serde_json::to_vec_pretty(config)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    atomic_replace_file(&directory.join("config.json"), &contents)
}
