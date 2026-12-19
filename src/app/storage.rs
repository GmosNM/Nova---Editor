use super::*;

pub(super) use crate::platform::fs::atomic_replace_file;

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
