use std::{
    ffi::OsStr,
    io,
    path::{Path, PathBuf},
    sync::OnceLock,
};

#[derive(Clone, Debug, Default)]
struct DataLocation {
    custom: Option<PathBuf>,
    portable: bool,
}

static LOCATION: OnceLock<DataLocation> = OnceLock::new();
static RESOLVED: OnceLock<Result<PathBuf, String>> = OnceLock::new();

pub(crate) const PORTABLE_MARKER: &str = "Nova.portable";
const PORTABLE_DIRECTORY: &str = "NovaData";

pub(crate) fn configure(portable: bool, custom: Option<&Path>) -> Result<(), String> {
    let location = DataLocation {
        custom: custom.map(Path::to_path_buf),
        portable,
    };
    LOCATION
        .set(location)
        .map_err(|_| "data directory location was already configured".to_owned())?;
    let resolved = resolve_with(
        custom,
        portable,
        std::env::var_os("NOVA_DATA_DIR").as_deref(),
        std::env::var_os("NOVA_PORTABLE").as_deref(),
        current_executable_dir().as_deref(),
        std::env::var_os("APPDATA").as_deref(),
        std::env::var_os("LOCALAPPDATA").as_deref(),
    )
    .map_err(|error| error.to_string())?;
    let _ = RESOLVED.set(Ok(resolved));
    Ok(())
}

pub(crate) fn data_dir() -> io::Result<PathBuf> {
    if let Some(resolved) = RESOLVED.get() {
        return resolved
            .clone()
            .map_err(|error| io::Error::new(io::ErrorKind::NotFound, error));
    }
    let location = LOCATION.get().cloned().unwrap_or_default();
    resolve_with(
        location.custom.as_deref(),
        location.portable,
        std::env::var_os("NOVA_DATA_DIR").as_deref(),
        std::env::var_os("NOVA_PORTABLE").as_deref(),
        current_executable_dir().as_deref(),
        std::env::var_os("APPDATA").as_deref(),
        std::env::var_os("LOCALAPPDATA").as_deref(),
    )
}

pub(crate) fn portable() -> bool {
    LOCATION
        .get()
        .map(|location| location.portable)
        .unwrap_or(false)
        || std::env::var_os("NOVA_PORTABLE").is_some_and(|value| env_flag(&value))
        || current_executable_dir()
            .map(|dir| dir.join(PORTABLE_MARKER).is_file())
            .unwrap_or(false)
}

#[cfg(test)]
pub(crate) fn is_portable_flag(value: &OsStr) -> bool {
    env_flag(value)
}

pub(crate) fn resolve_with(
    custom: Option<&Path>,
    portable_flag: bool,
    data_dir_env: Option<&OsStr>,
    portable_env: Option<&OsStr>,
    executable_dir: Option<&Path>,
    appdata: Option<&OsStr>,
    local_appdata: Option<&OsStr>,
) -> io::Result<PathBuf> {
    if let Some(custom) = custom.filter(|path| !path.as_os_str().is_empty()) {
        return Ok(custom.to_path_buf());
    }
    if let Some(value) = data_dir_env.filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(value));
    }
    let portable = portable_flag
        || portable_env.is_some_and(env_flag)
        || executable_dir.is_some_and(|dir| dir.join(PORTABLE_MARKER).is_file());
    if portable {
        let Some(dir) = executable_dir else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "executable directory is unavailable for portable mode",
            ));
        };
        return Ok(dir.join(PORTABLE_DIRECTORY));
    }
    appdata
        .or(local_appdata)
        .map(PathBuf::from)
        .map(|path| path.join("Nova"))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "APPDATA and LOCALAPPDATA are not configured",
            )
        })
}

fn env_flag(value: &OsStr) -> bool {
    let text = value.to_string_lossy();
    let trimmed = text.trim();
    !trimmed.is_empty() && !matches!(trimmed.to_ascii_lowercase().as_str(), "0" | "false" | "no" | "off")
}

fn current_executable_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_standard_portable_custom_and_env_locations() {
        let exe = Path::new(r"C:\Portable\Nova");
        let appdata = OsStr::new(r"C:\Users\demo\AppData\Roaming");
        let standard = resolve_with(None, false, None, None, Some(exe), Some(appdata), None).unwrap();
        assert_eq!(standard, PathBuf::from(r"C:\Users\demo\AppData\Roaming\Nova"));

        let portable = resolve_with(None, true, None, None, Some(exe), Some(appdata), None).unwrap();
        assert_eq!(portable, PathBuf::from(r"C:\Portable\Nova\NovaData"));

        let portable_env = resolve_with(
            None,
            false,
            None,
            Some(OsStr::new("1")),
            Some(exe),
            Some(appdata),
            None,
        )
        .unwrap();
        assert_eq!(portable_env, PathBuf::from(r"C:\Portable\Nova\NovaData"));
        assert!(is_portable_flag(OsStr::new("true")));
        assert!(!is_portable_flag(OsStr::new("0")));

        let custom = Path::new(r"D:\NovaProfile");
        let custom_dir = resolve_with(
            Some(custom),
            true,
            None,
            None,
            Some(exe),
            Some(appdata),
            None,
        )
        .unwrap();
        assert_eq!(custom_dir, custom);

        let env_dir = resolve_with(
            Some(custom),
            false,
            Some(OsStr::new(r"E:\NovaEnv")),
            None,
            Some(exe),
            Some(appdata),
            None,
        )
        .unwrap();
        assert_eq!(env_dir, custom);
        let env_only = resolve_with(
            None,
            false,
            Some(OsStr::new(r"E:\NovaEnv")),
            None,
            Some(exe),
            Some(appdata),
            None,
        )
        .unwrap();
        assert_eq!(env_only, PathBuf::from(r"E:\NovaEnv"));
    }

    #[test]
    fn portable_marker_next_to_executable_switches_data_directory() {
        let root = std::env::temp_dir().join(format!(
            "nova-portable-paths-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join(PORTABLE_MARKER), b"portable").unwrap();
        let resolved = resolve_with(
            None,
            false,
            None,
            None,
            Some(&root),
            Some(OsStr::new(r"C:\Users\demo\AppData\Roaming")),
            None,
        )
        .unwrap();
        assert_eq!(resolved, root.join(PORTABLE_DIRECTORY));
        let _ = std::fs::remove_dir_all(&root);
    }
}
