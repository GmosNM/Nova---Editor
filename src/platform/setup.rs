use std::{
    env,
    ffi::OsString,
    fs,
    os::windows::ffi::OsStringExt,
    path::{Component, Path, PathBuf},
    process::Command,
    sync::mpsc::{self, Receiver},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use eframe::egui::{self, Color32, RichText};
use serde::{Deserialize, Serialize};

use crate::branding;
use crate::platform::{feedback, fs as platform_fs, shell, windows};

const BG: Color32 = Color32::from_rgb(15, 17, 23);
const PANEL: Color32 = Color32::from_rgb(22, 25, 34);
const BORDER: Color32 = Color32::from_rgb(43, 48, 62);
const TEXT: Color32 = Color32::from_rgb(215, 220, 232);
const MUTED: Color32 = Color32::from_rgb(112, 122, 145);
const ACCENT: Color32 = Color32::from_rgb(120, 190, 255);
const ERROR: Color32 = Color32::from_rgb(255, 120, 120);
const WARNING: Color32 = Color32::from_rgb(245, 190, 100);

const INSTALL_METADATA_KEY: &str = "Software\\NovaInstaller\\Install";
const UNINSTALL_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Nova";
const UNINSTALL_WORKER_FLAG: &str = "--uninstall-worker";

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
struct EnvPair {
    key: String,
    value: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub(crate) struct InstallMetadata {
    install_dir: String,
    data_dir: String,
    workspace_dir: String,
    additional_env: Vec<EnvPair>,
    version: String,
    add_to_path: bool,
    context_menu: bool,
    file_associations: bool,
    start_menu: bool,
    desktop_shortcut: bool,
    auto_update: bool,
}

#[derive(Clone, Debug)]
struct FormState {
    install_dir: String,
    data_dir: String,
    workspace_dir: String,
    additional_env: String,
    add_to_path: bool,
    context_menu: bool,
    file_associations: bool,
    start_menu: bool,
    desktop_shortcut: bool,
    auto_update: bool,
}

impl FormState {
    fn from_metadata(metadata: Option<&InstallMetadata>) -> Self {
        let default_install = default_install_dir();
        let default_data = default_data_dir();
        match metadata {
            Some(metadata) => Self {
                install_dir: if metadata.install_dir.trim().is_empty() {
                    default_install
                } else {
                    metadata.install_dir.clone()
                },
                data_dir: if metadata.data_dir.trim().is_empty() {
                    default_data
                } else {
                    metadata.data_dir.clone()
                },
                workspace_dir: metadata.workspace_dir.clone(),
                additional_env: metadata
                    .additional_env
                    .iter()
                    .map(|pair| format!("{}={}", pair.key, pair.value))
                    .collect::<Vec<_>>()
                    .join("\n"),
                add_to_path: metadata.add_to_path,
                context_menu: metadata.context_menu,
                file_associations: metadata.file_associations,
                start_menu: metadata.start_menu,
                desktop_shortcut: metadata.desktop_shortcut,
                auto_update: metadata.auto_update,
            },
            None => Self {
                install_dir: default_install,
                data_dir: default_data,
                workspace_dir: String::new(),
                additional_env: String::new(),
                add_to_path: true,
                context_menu: true,
                file_associations: true,
                start_menu: true,
                desktop_shortcut: false,
                auto_update: true,
            },
        }
    }
}

#[derive(Clone, Debug)]
struct InstallReport {
    installed_exe: PathBuf,
    data_dir: PathBuf,
    workspace_dir: Option<PathBuf>,
    warnings: Vec<String>,
}

#[cfg(windows)]
fn wide(text: &str) -> Vec<u16> {
    windows::wide(text)
}

#[cfg(windows)]
fn registry_set_string(key: &str, name: &str, value: &str) -> Result<(), String> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, KEY_WRITE, REG_SZ, RegCloseKey, RegCreateKeyExW, RegSetValueExW,
    };
    let key_wide = wide(key);
    let name_wide = wide(name);
    let data = wide(value);
    unsafe {
        let mut handle = null_mut();
        let status = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            key_wide.as_ptr(),
            0,
            null(),
            0,
            KEY_WRITE,
            null(),
            &mut handle,
            null_mut(),
        );
        if status != 0 {
            return Err(format!("could not create registry key {key} (error {status})"));
        }
        let status = RegSetValueExW(
            handle,
            name_wide.as_ptr(),
            0,
            REG_SZ,
            data.as_ptr().cast(),
            (data.len() * 2) as u32,
        );
        RegCloseKey(handle);
        if status != 0 {
            return Err(format!(
                "could not write registry value {key}\\{name} (error {status})"
            ));
        }
    }
    Ok(())
}

#[cfg(windows)]
fn registry_set_dword(key: &str, name: &str, value: u32) -> Result<(), String> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, KEY_WRITE, REG_DWORD, RegCloseKey, RegCreateKeyExW, RegSetValueExW,
    };
    let key_wide = wide(key);
    let name_wide = wide(name);
    let data = value.to_le_bytes();
    unsafe {
        let mut handle = null_mut();
        let status = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            key_wide.as_ptr(),
            0,
            null(),
            0,
            KEY_WRITE,
            null(),
            &mut handle,
            null_mut(),
        );
        if status != 0 {
            return Err(format!("could not create registry key {key} (error {status})"));
        }
        let status = RegSetValueExW(
            handle,
            name_wide.as_ptr(),
            0,
            REG_DWORD,
            data.as_ptr(),
            data.len() as u32,
        );
        RegCloseKey(handle);
        if status != 0 {
            return Err(format!(
                "could not write registry value {key}\\{name} (error {status})"
            ));
        }
    }
    Ok(())
}

#[cfg(windows)]
fn registry_get_string(key: &str, name: &str) -> Option<String> {
    use std::ptr::null_mut;
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, RRF_NOEXPAND, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ, RegGetValueW,
    };
    let key_wide = wide(key);
    let name_wide = wide(name);
    let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND;
    unsafe {
        let mut bytes = 0u32;
        if RegGetValueW(
            HKEY_CURRENT_USER,
            key_wide.as_ptr(),
            name_wide.as_ptr(),
            flags,
            null_mut(),
            null_mut(),
            &mut bytes,
        ) != 0
            || bytes < 2
        {
            return None;
        }
        let mut buffer = vec![0u16; bytes as usize / 2 + 1];
        let mut capacity = (buffer.len() * 2) as u32;
        if RegGetValueW(
            HKEY_CURRENT_USER,
            key_wide.as_ptr(),
            name_wide.as_ptr(),
            flags,
            null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut capacity,
        ) != 0
        {
            return None;
        }
        let units = &buffer[..(capacity as usize / 2).min(buffer.len())];
        let end = units.iter().position(|unit| *unit == 0).unwrap_or(units.len());
        Some(String::from_utf16_lossy(&units[..end]))
    }
}

#[cfg(windows)]
fn registry_delete_tree(key: &str) {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteTreeW};
    let key_wide = wide(key);
    unsafe {
        RegDeleteTreeW(HKEY_CURRENT_USER, key_wide.as_ptr());
    }
}

#[cfg(not(windows))]
fn registry_set_string(_key: &str, _name: &str, _value: &str) -> Result<(), String> {
    Err("Windows registry is unavailable".to_owned())
}

#[cfg(not(windows))]
fn registry_set_dword(_key: &str, _name: &str, _value: u32) -> Result<(), String> {
    Err("Windows registry is unavailable".to_owned())
}

#[cfg(not(windows))]
fn registry_get_string(_key: &str, _name: &str) -> Option<String> {
    None
}

#[cfg(not(windows))]
fn registry_delete_tree(_key: &str) {}

fn load_install_metadata() -> Option<InstallMetadata> {
    let text = registry_get_string(INSTALL_METADATA_KEY, "Metadata")?;
    serde_json::from_str(&text).ok()
}

fn save_install_metadata(metadata: &InstallMetadata) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(metadata).map_err(|error| error.to_string())?;
    registry_set_string(
        INSTALL_METADATA_KEY,
        "Metadata",
        &String::from_utf8_lossy(&bytes),
    )
}

#[cfg(windows)]
fn known_folder(id: &windows_sys::core::GUID) -> Option<PathBuf> {
    use std::ptr::null_mut;
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    unsafe {
        let mut raw: *mut u16 = null_mut();
        if SHGetKnownFolderPath(
            id,
            KF_FLAG_DEFAULT as u32,
            null_mut(),
            &mut raw,
        ) != 0
            || raw.is_null()
        {
            return None;
        }
        let mut length = 0usize;
        while *raw.add(length) != 0 {
            length += 1;
        }
        let path = PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(raw, length)));
        CoTaskMemFree(raw.cast());
        Some(path)
    }
}

#[cfg(not(windows))]
fn known_folder(_id: &()) -> Option<PathBuf> {
    None
}

fn programs_folder() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_Programs)
    }
    #[cfg(not(windows))]
    {
        None
    }
    .or_else(|| {
        env::var_os("APPDATA").map(|value| {
            PathBuf::from(value)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs")
        })
    })
}

fn desktop_folder() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_Desktop)
    }
    #[cfg(not(windows))]
    {
        None
    }
    .or_else(|| env::var_os("USERPROFILE").map(|value| PathBuf::from(value).join("Desktop")))
}

fn local_app_data_folder() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_LocalAppData)
    }
    #[cfg(not(windows))]
    {
        None
    }
    .or_else(|| env::var_os("LOCALAPPDATA").map(PathBuf::from))
}

fn roaming_app_data_folder() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_RoamingAppData)
    }
    #[cfg(not(windows))]
    {
        None
    }
    .or_else(|| env::var_os("APPDATA").map(PathBuf::from))
}

fn default_install_dir() -> String {
    local_app_data_folder()
        .map(|path| path.join("Programs").join("Nova"))
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files\Nova"))
        .to_string_lossy()
        .into_owned()
}

fn default_data_dir() -> String {
    roaming_app_data_folder()
        .map(|path| path.join("Nova"))
        .unwrap_or_else(|| PathBuf::from(r"C:\NovaData"))
        .to_string_lossy()
        .into_owned()
}

fn hidden_command(program: &str) -> Command {
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

fn ps_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

fn base64_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut output = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let first = chunk[0];
        let second = chunk.get(1).copied().unwrap_or(0);
        let third = chunk.get(2).copied().unwrap_or(0);
        output.push(ALPHABET[(first >> 2) as usize] as char);
        output.push(ALPHABET[(((first & 0x03) << 4) | (second >> 4)) as usize] as char);
        output.push(if chunk.len() > 1 {
            ALPHABET[(((second & 0x0f) << 2) | (third >> 6)) as usize] as char
        } else {
            '='
        });
        output.push(if chunk.len() > 2 {
            ALPHABET[(third & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    output
}

fn encode_powershell(script: &str) -> String {
    let mut bytes = Vec::with_capacity(script.len() * 2);
    for unit in script.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    base64_encode(&bytes)
}

fn create_shortcut(link: &Path, exe: &Path) -> Result<(), String> {
    if let Some(parent) = link.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let exe_text = exe.to_string_lossy();
    let work_dir = exe.parent().unwrap_or_else(|| Path::new(""));
    let script = format!(
        "$ErrorActionPreference = 'Stop'; $ws = New-Object -ComObject WScript.Shell; $s = $ws.CreateShortcut({link}); $s.TargetPath = {target}; $s.WorkingDirectory = {dir}; $s.IconLocation = {icon}; $s.Description = 'Nova code editor'; $s.Save()",
        link = ps_quote(&link.to_string_lossy()),
        target = ps_quote(&exe_text),
        dir = ps_quote(&work_dir.to_string_lossy()),
        icon = ps_quote(&format!("{exe_text},0")),
    );
    let encoded = encode_powershell(&script);
    let output = hidden_command("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-EncodedCommand",
            &encoded,
        ])
        .output()
        .map_err(|error| format!("could not start PowerShell: {error}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "could not create {} ({}): {}",
            link.display(),
            output.status,
            stderr.trim()
        ));
    }
    if !link.is_file() {
        return Err(format!("shortcut {} was not created", link.display()));
    }
    Ok(())
}

fn shortcut_paths() -> (Option<PathBuf>, Option<PathBuf>) {
    (
        programs_folder().map(|folder| folder.join("Nova.lnk")),
        desktop_folder().map(|folder| folder.join("Nova.lnk")),
    )
}

fn apply_shortcuts(exe: &Path, start_menu: bool, desktop: bool) -> Result<(), String> {
    let (start_path, desktop_path) = shortcut_paths();
    let mut errors = Vec::new();
    if start_menu {
        match start_path.as_deref() {
            Some(link) => {
                if let Err(error) = create_shortcut(link, exe) {
                    errors.push(error);
                }
            }
            None => errors.push("could not locate the Start menu folder".to_owned()),
        }
    } else if let Some(link) = start_path.as_deref() {
        let _ = fs::remove_file(link);
    }
    if desktop {
        match desktop_path.as_deref() {
            Some(link) => {
                if let Err(error) = create_shortcut(link, exe) {
                    errors.push(error);
                }
            }
            None => errors.push("could not locate the Desktop folder".to_owned()),
        }
    } else if let Some(link) = desktop_path.as_deref() {
        let _ = fs::remove_file(link);
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}

fn write_update_preference(data_dir: &Path, auto_update: bool) -> Result<(), String> {
    fs::create_dir_all(data_dir).map_err(|error| error.to_string())?;
    let path = data_dir.join("config.json");
    let mut root = if path.is_file() {
        let bytes = fs::read(&path).map_err(|error| error.to_string())?;
        match serde_json::from_slice::<serde_json::Value>(&bytes) {
            Ok(value) if value.is_object() => value,
            _ => {
                return Err(format!(
                    "{} is not a JSON object; left unchanged",
                    path.display()
                ));
            }
        }
    } else {
        serde_json::json!({})
    };
    let map = root
        .as_object_mut()
        .ok_or_else(|| "config root is not an object".to_owned())?;
    let updates = map
        .entry("updates")
        .or_insert_with(|| serde_json::json!({}));
    if !updates.is_object() {
        *updates = serde_json::json!({});
    }
    if let Some(updates) = updates.as_object_mut() {
        updates.insert(
            "auto_check".to_owned(),
            serde_json::Value::Bool(auto_update),
        );
    }
    let bytes = serde_json::to_vec_pretty(&root).map_err(|error| error.to_string())?;
    platform_fs::atomic_replace_file(&path, &bytes).map_err(|error| error.to_string())
}

#[cfg(windows)]
fn read_user_env(name: &str) -> Option<(String, u32)> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, KEY_QUERY_VALUE, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
    };
    let key_wide = wide("Environment");
    let name_wide = wide(name);
    unsafe {
        let mut key = null_mut();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            key_wide.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut key,
        ) != 0
            || key.is_null()
        {
            return None;
        }
        let mut kind = 0u32;
        let mut bytes = 0u32;
        let status = RegQueryValueExW(
            key,
            name_wide.as_ptr(),
            null(),
            &mut kind,
            null_mut(),
            &mut bytes,
        );
        if status != 0 || bytes == 0 {
            RegCloseKey(key);
            return None;
        }
        let mut data = vec![0u8; bytes as usize + 2];
        let mut size = data.len() as u32;
        let status = RegQueryValueExW(
            key,
            name_wide.as_ptr(),
            null(),
            &mut kind,
            data.as_mut_ptr(),
            &mut size,
        );
        RegCloseKey(key);
        if status != 0 {
            return None;
        }
        let mut units: Vec<u16> = data[..(size as usize).min(data.len())]
            .chunks_exact(2)
            .map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]]))
            .collect();
        if let Some(end) = units.iter().position(|unit| *unit == 0) {
            units.truncate(end);
        }
        Some((String::from_utf16_lossy(&units), kind))
    }
}

#[cfg(not(windows))]
fn read_user_env(_name: &str) -> Option<(String, u32)> {
    None
}

#[cfg(windows)]
fn write_user_env(name: &str, value: &str, expand: bool) -> Result<(), String> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, KEY_WRITE, REG_EXPAND_SZ, REG_SZ, RegCloseKey, RegCreateKeyExW,
        RegSetValueExW,
    };
    let key_wide = wide("Environment");
    let name_wide = wide(name);
    let data = wide(value);
    let value_type = if expand { REG_EXPAND_SZ } else { REG_SZ };
    unsafe {
        let mut key = null_mut();
        let status = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            key_wide.as_ptr(),
            0,
            null(),
            0,
            KEY_WRITE,
            null(),
            &mut key,
            null_mut(),
        );
        if status != 0 {
            return Err(format!("could not open the user environment key (error {status})"));
        }
        let status = RegSetValueExW(
            key,
            name_wide.as_ptr(),
            0,
            value_type,
            data.as_ptr().cast(),
            (data.len() * 2) as u32,
        );
        RegCloseKey(key);
        if status != 0 {
            return Err(format!(
                "could not write user environment variable {name} (error {status})"
            ));
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn write_user_env(_name: &str, _value: &str, _expand: bool) -> Result<(), String> {
    Err("Windows user environment is unavailable".to_owned())
}

#[cfg(windows)]
fn delete_user_env(name: &str) {
    use std::ptr::null_mut;
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, KEY_SET_VALUE, RegCloseKey, RegDeleteValueW, RegOpenKeyExW,
    };
    let key_wide = wide("Environment");
    let name_wide = wide(name);
    unsafe {
        let mut key = null_mut();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            key_wide.as_ptr(),
            0,
            KEY_SET_VALUE,
            &mut key,
        ) == 0
            && !key.is_null()
        {
            RegDeleteValueW(key, name_wide.as_ptr());
            RegCloseKey(key);
        }
    }
}

#[cfg(not(windows))]
fn delete_user_env(_name: &str) {}

#[cfg(windows)]
fn broadcast_environment_change() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
    };
    let environment = wide("Environment");
    let mut result = 0usize;
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            environment.as_ptr() as isize,
            SMTO_ABORTIFHUNG,
            2000,
            &mut result,
        );
    }
}

#[cfg(not(windows))]
fn broadcast_environment_change() {}

fn path_compare_key(text: &str) -> String {
    text.trim()
        .trim_matches('"')
        .trim_end_matches(['\\', '/'])
        .replace('/', "\\")
        .to_ascii_lowercase()
}

fn path_list_contains(entries: &[String], path: &Path) -> bool {
    let key = path_compare_key(&path.to_string_lossy());
    entries
        .iter()
        .any(|entry| path_compare_key(entry) == key)
}

fn is_same_or_ancestor(ancestor: &Path, path: &Path) -> bool {
    let ancestor_key = path_compare_key(&ancestor.to_string_lossy());
    let path_key = path_compare_key(&path.to_string_lossy());
    if ancestor_key == path_key {
        return true;
    }
    if ancestor_key.is_empty() {
        return false;
    }
    let prefix = if ancestor_key.ends_with('\\') {
        ancestor_key
    } else {
        format!("{ancestor_key}\\")
    };
    path_key.starts_with(&prefix)
}

fn update_user_path(
    install_dir: &Path,
    previous_dir: Option<&Path>,
    add: bool,
) -> Result<(), String> {
    let (current, kind) = read_user_env("Path").unwrap_or_else(|| (String::new(), 1));
    let mut entries: Vec<String> = current
        .split(';')
        .filter(|entry| !entry.trim().is_empty())
        .map(str::to_owned)
        .collect();
    let mut changed = false;
    if let Some(previous) = previous_dir {
        let previous_key = path_compare_key(&previous.to_string_lossy());
        let install_key = path_compare_key(&install_dir.to_string_lossy());
        if previous_key != install_key {
            let before = entries.len();
            entries.retain(|entry| path_compare_key(entry) != previous_key);
            changed |= entries.len() != before;
        }
    }
    if add {
        if !path_list_contains(&entries, install_dir) {
            entries.push(install_dir.to_string_lossy().into_owned());
            changed = true;
        }
    } else {
        let before = entries.len();
        let install_key = path_compare_key(&install_dir.to_string_lossy());
        entries.retain(|entry| path_compare_key(entry) != install_key);
        changed |= entries.len() != before;
    }
    if changed {
        let expand = kind == 2;
        write_user_env("Path", &entries.join(";"), expand)?;
    }
    Ok(())
}

fn apply_install_environment(
    metadata: &InstallMetadata,
    previous: Option<&InstallMetadata>,
) -> Result<(), String> {
    write_user_env("NOVA_HOME", &metadata.install_dir, false)?;
    write_user_env("NOVA_DATA_DIR", &metadata.data_dir, false)?;
    if !metadata.workspace_dir.trim().is_empty() {
        write_user_env("NOVA_WORKSPACE", &metadata.workspace_dir, false)?;
    } else if let Some(previous) = previous
        && !previous.workspace_dir.trim().is_empty()
    {
        delete_user_env("NOVA_WORKSPACE");
    }
    for pair in &metadata.additional_env {
        write_user_env(&pair.key, &pair.value, pair.value.contains('%'))?;
    }
    if let Some(previous) = previous {
        for pair in &previous.additional_env {
            if !metadata
                .additional_env
                .iter()
                .any(|current| current.key.eq_ignore_ascii_case(&pair.key))
            {
                delete_user_env(&pair.key);
            }
        }
    }
    update_user_path(
        Path::new(&metadata.install_dir),
        previous.map(|previous| PathBuf::from(&previous.install_dir)).as_deref(),
        metadata.add_to_path,
    )?;
    broadcast_environment_change();
    Ok(())
}

fn unapply_install_environment(metadata: &InstallMetadata) -> Result<(), String> {
    let unset_if_matches = |name: &str, expected: &str| {
        if expected.trim().is_empty() {
            return;
        }
        if let Some((current, _)) = read_user_env(name)
            && path_compare_key(&current) == path_compare_key(expected)
        {
            delete_user_env(name);
        }
    };
    unset_if_matches("NOVA_HOME", &metadata.install_dir);
    unset_if_matches("NOVA_DATA_DIR", &metadata.data_dir);
    unset_if_matches("NOVA_WORKSPACE", &metadata.workspace_dir);
    for pair in &metadata.additional_env {
        if let Some((current, _)) = read_user_env(&pair.key)
            && current.trim() == pair.value.trim()
        {
            delete_user_env(&pair.key);
        }
    }
    if !metadata.install_dir.trim().is_empty() {
        update_user_path(Path::new(&metadata.install_dir), None, false)?;
    }
    broadcast_environment_change();
    Ok(())
}

fn valid_env_key(key: &str) -> bool {
    let mut chars = key.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

fn parse_env_lines(text: &str) -> Result<Vec<EnvPair>, String> {
    let mut pairs: Vec<EnvPair> = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!(
                "Environment variable on line {} must use KEY=VALUE",
                index + 1
            ));
        };
        let key = key.trim();
        let value = value.trim();
        if !valid_env_key(key) {
            return Err(format!(
                "Invalid environment variable name on line {}: {key}",
                index + 1
            ));
        }
        let upper = key.to_ascii_uppercase();
        if matches!(upper.as_str(), "PATH" | "NOVA_HOME" | "NOVA_DATA_DIR" | "NOVA_WORKSPACE") {
            return Err(format!(
                "{key} is managed by Nova Setup; remove it from additional variables"
            ));
        }
        if pairs.iter().any(|pair| pair.key.eq_ignore_ascii_case(key)) {
            return Err(format!("Duplicate environment variable: {key}"));
        }
        pairs.push(EnvPair {
            key: key.to_owned(),
            value: value.to_owned(),
        });
    }
    Ok(pairs)
}

fn expand_env_vars(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut output = String::with_capacity(text.len());
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '%'
            && let Some(relative) = chars[index + 1..].iter().position(|ch| *ch == '%')
        {
            let end = index + 1 + relative;
            let name: String = chars[index + 1..end].iter().collect();
            if !name.is_empty()
                && let Some(value) = env::var_os(&name)
            {
                output.push_str(&value.to_string_lossy());
                index = end + 1;
                continue;
            }
        }
        output.push(chars[index]);
        index += 1;
    }
    output
}

fn clean_path(path: &Path) -> PathBuf {
    let mut cleaned = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                cleaned.pop();
            }
            other => cleaned.push(other.as_os_str()),
        }
    }
    cleaned
}

fn normalize_user_path(input: &str, label: &str) -> Result<PathBuf, String> {
    let trimmed = input.trim().trim_matches('"');
    if trimmed.is_empty() {
        return Err(format!("{label} cannot be empty"));
    }
    let expanded = expand_env_vars(trimmed);
    let path = PathBuf::from(expanded);
    let absolute = if path.is_absolute() {
        path
    } else {
        env::current_dir()
            .map_err(|error| format!("{label}: could not resolve current folder: {error}"))?
            .join(path)
    };
    let cleaned = clean_path(&absolute);
    if cleaned.parent().is_none() {
        return Err(format!("{label} cannot be a drive root"));
    }
    Ok(cleaned)
}

fn copy_executable(source: &Path, destination: &Path) -> Result<(), String> {
    if let (Ok(source), Ok(destination)) = (fs::canonicalize(source), fs::canonicalize(destination))
        && source == destination
    {
        return Ok(());
    }
    let parent = destination
        .parent()
        .ok_or_else(|| "install path has no parent folder".to_owned())?;
    fs::create_dir_all(parent).map_err(|error| format!("create install folder: {error}"))?;
    let temporary = parent.join(format!(".Nova-setup-{}.tmp", std::process::id()));
    let _ = fs::remove_file(&temporary);
    fs::copy(source, &temporary).map_err(|error| format!("copy Nova executable: {error}"))?;
    if let Err(error) = fs::rename(&temporary, destination) {
        let _ = fs::remove_file(&temporary);
        return Err(format!(
            "Could not replace {} (close any running Nova window and try again): {error}",
            destination.display()
        ));
    }
    Ok(())
}

fn write_uninstall_entry(metadata: &InstallMetadata, exe: &Path) -> Result<(), String> {
    let version = env!("CARGO_PKG_VERSION");
    let exe_text = exe.to_string_lossy();
    registry_set_string(UNINSTALL_KEY, "DisplayName", "Nova")?;
    registry_set_string(UNINSTALL_KEY, "DisplayVersion", version)?;
    registry_set_string(UNINSTALL_KEY, "Publisher", "Gmos")?;
    registry_set_string(UNINSTALL_KEY, "DisplayIcon", &format!("\"{exe_text}\",0"))?;
    registry_set_string(UNINSTALL_KEY, "InstallLocation", &metadata.install_dir)?;
    registry_set_string(
        UNINSTALL_KEY,
        "UninstallString",
        &format!("\"{exe_text}\" --uninstall"),
    )?;
    registry_set_string(
        UNINSTALL_KEY,
        "QuietUninstallString",
        &format!("\"{exe_text}\" --uninstall"),
    )?;
    registry_set_string(
        UNINSTALL_KEY,
        "URLInfoAbout",
        "https://github.com/GmosNM/Nova---Editor",
    )?;
    registry_set_dword(UNINSTALL_KEY, "NoModify", 1)?;
    registry_set_dword(UNINSTALL_KEY, "NoRepair", 1)?;
    if let Ok(file) = fs::metadata(exe) {
        let size_kb = (file.len() / 1024).max(1) as u32;
        registry_set_dword(UNINSTALL_KEY, "EstimatedSize", size_kb)?;
    }
    Ok(())
}

fn remove_uninstall_entries() {
    registry_delete_tree(UNINSTALL_KEY);
    registry_delete_tree("Software\\NovaInstaller");
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InstallStage {
    Validate,
    CopyExecutable,
    PrepareFolders,
    ShellIntegration,
    Shortcuts,
    UpdatePreference,
    Environment,
    RegisterUninstall,
    Finish,
}

impl InstallStage {
    const ALL: [Self; 9] = [
        Self::Validate,
        Self::CopyExecutable,
        Self::PrepareFolders,
        Self::ShellIntegration,
        Self::Shortcuts,
        Self::UpdatePreference,
        Self::Environment,
        Self::RegisterUninstall,
        Self::Finish,
    ];

    fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|stage| *stage == self)
            .unwrap_or(0)
    }

    fn label(self) -> &'static str {
        match self {
            Self::Validate => "Checking installation options",
            Self::CopyExecutable => "Copying Nova executable",
            Self::PrepareFolders => "Preparing data and workspace folders",
            Self::ShellIntegration => "Registering shell integration",
            Self::Shortcuts => "Creating shortcuts",
            Self::UpdatePreference => "Saving update preference",
            Self::Environment => "Applying environment variables",
            Self::RegisterUninstall => "Registering uninstaller",
            Self::Finish => "Finalizing installation",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct InstallProgress {
    stage: InstallStage,
    fraction: f32,
}

impl InstallProgress {
    fn new(stage: InstallStage) -> Self {
        Self {
            stage,
            fraction: (stage.index() as f32) / (InstallStage::ALL.len() as f32),
        }
    }

    fn completed(stage: InstallStage) -> Self {
        Self {
            stage,
            fraction: ((stage.index() + 1) as f32) / (InstallStage::ALL.len() as f32),
        }
    }
}

fn perform_install(
    form: &FormState,
    report_progress: &mut dyn FnMut(InstallProgress),
) -> Result<InstallReport, String> {
    report_progress(InstallProgress::new(InstallStage::Validate));
    let install_dir = normalize_user_path(&form.install_dir, "Install folder")?;
    let data_dir = normalize_user_path(&form.data_dir, "Data folder")?;
    if data_dir == install_dir {
        return Err("Data folder must be different from the install folder".to_owned());
    }
    if is_same_or_ancestor(&data_dir, &install_dir) {
        return Err("Data folder cannot contain the install folder".to_owned());
    }
    let workspace_dir = {
        let trimmed = form.workspace_dir.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(normalize_user_path(trimmed, "Initial workspace folder")?)
        }
    };
    let additional_env = parse_env_lines(&form.additional_env)?;
    report_progress(InstallProgress::completed(InstallStage::Validate));
    let previous = load_install_metadata();
    let source_exe = env::current_exe().map_err(|error| error.to_string())?;
    fs::create_dir_all(&install_dir)
        .map_err(|error| format!("Could not create {}: {error}", install_dir.display()))?;
    let installed_exe = install_dir.join("Nova.exe");
    copy_executable(&source_exe, &installed_exe)?;
    report_progress(InstallProgress::completed(InstallStage::CopyExecutable));
    fs::create_dir_all(&data_dir)
        .map_err(|error| format!("Could not create {}: {error}", data_dir.display()))?;
    if let Some(workspace) = &workspace_dir {
        fs::create_dir_all(workspace)
            .map_err(|error| format!("Could not create {}: {error}", workspace.display()))?;
    }
    report_progress(InstallProgress::completed(InstallStage::PrepareFolders));
    let mut warnings = Vec::new();
    let shell_options = shell::ShellOptions {
        file_associations: form.file_associations,
        context_menu: form.context_menu,
    };
    if shell_options.file_associations || shell_options.context_menu {
        if let Err(error) = shell::register_shell_with_options(&installed_exe, shell_options) {
            warnings.push(format!("Shell integration: {error}"));
        }
    } else if previous.is_some()
        && let Err(error) = shell::unregister_shell()
    {
        warnings.push(format!("Shell integration: {error}"));
    }
    report_progress(InstallProgress::completed(InstallStage::ShellIntegration));
    if let Err(error) = apply_shortcuts(&installed_exe, form.start_menu, form.desktop_shortcut) {
        warnings.push(format!("Shortcuts: {error}"));
    }
    report_progress(InstallProgress::completed(InstallStage::Shortcuts));
    if let Err(error) = write_update_preference(&data_dir, form.auto_update) {
        warnings.push(format!("Automatic update preference: {error}"));
    }
    report_progress(InstallProgress::completed(InstallStage::UpdatePreference));
    let metadata = InstallMetadata {
        install_dir: install_dir.to_string_lossy().into_owned(),
        data_dir: data_dir.to_string_lossy().into_owned(),
        workspace_dir: workspace_dir
            .as_ref()
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default(),
        additional_env,
        version: env!("CARGO_PKG_VERSION").to_owned(),
        add_to_path: form.add_to_path,
        context_menu: form.context_menu,
        file_associations: form.file_associations,
        start_menu: form.start_menu,
        desktop_shortcut: form.desktop_shortcut,
        auto_update: form.auto_update,
    };
    save_install_metadata(&metadata)?;
    apply_install_environment(&metadata, previous.as_ref())?;
    report_progress(InstallProgress::completed(InstallStage::Environment));
    write_uninstall_entry(&metadata, &installed_exe)?;
    report_progress(InstallProgress::completed(InstallStage::RegisterUninstall));
    report_progress(InstallProgress::completed(InstallStage::Finish));
    Ok(InstallReport {
        installed_exe,
        data_dir,
        workspace_dir,
        warnings,
    })
}

fn launch_installed(
    exe: &Path,
    data_dir: &Path,
    workspace: Option<&Path>,
) -> Result<(), String> {
    let mut command = Command::new(exe);
    command.arg("--data-dir").arg(data_dir);
    if let Some(workspace) = workspace {
        command.arg(workspace);
    }
    command
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("Could not launch {}: {error}", exe.display()))
}

enum InstallMessage {
    Progress(InstallProgress),
    Finished(Result<InstallReport, String>),
}

struct InstallerApp {
    form: FormState,
    previous: Option<InstallMetadata>,
    page: SetupPage,
    error: String,
    report: Option<InstallReport>,
    launch_after: bool,
    logo: Option<egui::TextureHandle>,
    progress: InstallProgress,
    job: Option<Receiver<InstallMessage>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SetupPage {
    Form,
    Installing,
    Done,
}

const SUCCESS: Color32 = Color32::from_rgb(121, 214, 160);
const ACCENT_SOFT: Color32 = Color32::from_rgb(30, 47, 68);

fn card_frame() -> egui::Frame {
    egui::Frame::NONE
        .fill(PANEL)
        .stroke(egui::Stroke::new(1.0, BORDER))
        .corner_radius(egui::CornerRadius::same(12))
        .inner_margin(egui::Margin::symmetric(18, 16))
}

impl InstallerApp {
    fn new(previous: Option<InstallMetadata>) -> Self {
        let form = FormState::from_metadata(previous.as_ref());
        Self {
            form,
            previous,
            page: SetupPage::Form,
            error: String::new(),
            report: None,
            launch_after: true,
            logo: None,
            progress: InstallProgress::new(InstallStage::Validate),
            job: None,
        }
    }

    fn ensure_logo(&mut self, ctx: &egui::Context) {
        if self.logo.is_none() {
            self.logo = branding::logo_texture(ctx);
        }
    }

    fn paint_logo(&self, ui: &mut egui::Ui, size: f32) {
        if let Some(texture) = &self.logo {
            let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(size), egui::Sense::hover());
            branding::paint_logo(ui.painter(), Some(texture.id()), rect);
        }
    }

    fn start_install(&mut self) {
        self.error.clear();
        self.progress = InstallProgress::new(InstallStage::Validate);
        self.page = SetupPage::Installing;
        let form = self.form.clone();
        let (sender, receiver) = mpsc::channel();
        self.job = Some(receiver);
        std::thread::spawn(move || {
            let progress_sender = sender.clone();
            let mut report = |progress: InstallProgress| {
                let _ = progress_sender.send(InstallMessage::Progress(progress));
            };
            let result = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                perform_install(&form, &mut report)
            })) {
                Ok(result) => result,
                Err(_) => Err("Installer stopped unexpectedly. Close any running Nova and try again."
                    .to_owned()),
            };
            let _ = sender.send(InstallMessage::Finished(result));
        });
    }

    fn poll_install(&mut self, ctx: &egui::Context) {
        let Some(receiver) = self.job.as_ref() else {
            return;
        };
        let mut finished = None;
        loop {
            match receiver.try_recv() {
                Ok(InstallMessage::Progress(progress)) => {
                    self.progress = progress;
                    ctx.request_repaint();
                }
                Ok(InstallMessage::Finished(result)) => {
                    finished = Some(result);
                    break;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    finished = Some(Err("Installer worker stopped unexpectedly".to_owned()));
                    break;
                }
            }
        }
        if let Some(result) = finished {
            self.job = None;
            match result {
                Ok(report) => {
                    self.previous = load_install_metadata();
                    self.report = Some(report);
                    self.page = SetupPage::Done;
                }
                Err(error) => {
                    self.error = error;
                    self.page = SetupPage::Form;
                }
            }
            ctx.request_repaint();
        }
    }

    fn step_pill(ui: &mut egui::Ui, number: &str, label: &str, active: bool, complete: bool) {
        let (fill, stroke, text) = if complete {
            (Color32::from_rgb(28, 56, 43), SUCCESS, SUCCESS)
        } else if active {
            (ACCENT_SOFT, ACCENT, TEXT)
        } else {
            (PANEL, BORDER, MUTED)
        };
        egui::Frame::NONE
            .fill(fill)
            .stroke(egui::Stroke::new(1.0, stroke))
            .corner_radius(egui::CornerRadius::same(12))
            .inner_margin(egui::Margin::symmetric(12, 5))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(format!("{number}  {label}"))
                        .size(12.0)
                        .strong()
                        .color(text),
                );
            });
    }

    fn path_field(
        &mut self,
        ui: &mut egui::Ui,
        label: &str,
        hint: &str,
        title: &str,
        field: PathField,
    ) {
        ui.label(RichText::new(label).strong().color(TEXT));
        let mut browse = false;
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 104.0).max(200.0);
            let value = match field {
                PathField::Install => &mut self.form.install_dir,
                PathField::Data => &mut self.form.data_dir,
                PathField::Workspace => &mut self.form.workspace_dir,
            };
            ui.add(
                egui::TextEdit::singleline(value)
                    .desired_width(width)
                    .hint_text(hint),
            );
            browse = ui
                .add(egui::Button::new("Browse...").min_size(egui::Vec2::new(88.0, 30.0)))
                .clicked();
        });
        if browse {
            match windows::choose_folder(title) {
                Ok(Some(path)) => {
                    let text = path.to_string_lossy().into_owned();
                    match field {
                        PathField::Install => self.form.install_dir = text,
                        PathField::Data => self.form.data_dir = text,
                        PathField::Workspace => self.form.workspace_dir = text,
                    }
                    self.error.clear();
                }
                Ok(None) => {}
                Err(error) => self.error = error,
            }
        }
        ui.label(RichText::new(hint).small().color(MUTED));
        ui.add_space(6.0);
    }

    fn option_row(ui: &mut egui::Ui, checked: &mut bool, title: &str, detail: &str) {
        egui::Frame::NONE
            .fill(Color32::from_rgb(18, 21, 29))
            .stroke(egui::Stroke::new(1.0, Color32::from_rgb(35, 40, 53)))
            .corner_radius(egui::CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.checkbox(checked, RichText::new(title).strong().color(TEXT));
                ui.label(RichText::new(detail).small().color(MUTED));
            });
    }

    fn show_form(&mut self, ui: &mut egui::Ui) {
        let upgrade = self.previous.is_some();
        ui.add_space(4.0);
        ui.label(
            RichText::new(if upgrade {
                "Update or repair your Nova installation"
            } else {
                "Install Nova with everything configured for your first launch"
            })
            .size(16.0)
            .color(MUTED),
        );
        ui.add_space(12.0);
        card_frame().show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("01").strong().size(12.0).color(ACCENT));
                ui.label(RichText::new("Locations").strong().size(15.0).color(TEXT));
            });
            ui.label(
                RichText::new("Choose where Nova lives and where your settings and projects are stored.")
                    .small()
                    .color(MUTED),
            );
            ui.add_space(8.0);
            self.path_field(
                ui,
                "Install folder",
                r"C:\Users\You\AppData\Local\Programs\Nova",
                "Choose the Nova install folder",
                PathField::Install,
            );
            self.path_field(
                ui,
                "Data folder",
                r"C:\Users\You\AppData\Roaming\Nova",
                "Choose where settings, history, extensions, and updates live (NOVA_DATA_DIR)",
                PathField::Data,
            );
            self.path_field(
                ui,
                "Initial workspace folder (optional)",
                r"C:\Users\You\Projects",
                "Choose the folder Nova should open on first launch (NOVA_WORKSPACE)",
                PathField::Workspace,
            );
        });
        ui.add_space(12.0);
        card_frame().show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("02").strong().size(12.0).color(ACCENT));
                ui.label(RichText::new("Environment variables").strong().size(15.0).color(TEXT));
            });
            ui.label(
                RichText::new("Written to your Windows user environment so Nova, its integrated terminal, and tasks inherit them.")
                    .small()
                    .color(MUTED),
            );
            ui.add_space(6.0);
            ui.add(
                egui::TextEdit::multiline(&mut self.form.additional_env)
                    .desired_rows(3)
                    .desired_width(f32::INFINITY)
                    .hint_text("KEY=VALUE\n# one per line, optional"),
            );
        });
        ui.add_space(12.0);
        card_frame().show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("03").strong().size(12.0).color(ACCENT));
                ui.label(RichText::new("Integration and startup").strong().size(15.0).color(TEXT));
            });
            ui.label(
                RichText::new("Nova sets NOVA_HOME, NOVA_DATA_DIR, and (when chosen) NOVA_WORKSPACE for your user account.")
                    .small()
                    .color(MUTED),
            );
            ui.add_space(6.0);
            Self::option_row(
                ui,
                &mut self.form.context_menu,
                "Open with Nova context menu",
                "Add \"Open with Nova\" to the right-click menu for all files and folders",
            );
            ui.add_space(4.0);
            Self::option_row(
                ui,
                &mut self.form.file_associations,
                "File associations",
                "Associate Nova with common source and config file types (Open with list)",
            );
            ui.add_space(4.0);
            Self::option_row(
                ui,
                &mut self.form.add_to_path,
                "Add to user PATH",
                "Run `nova` from a terminal using the install folder",
            );
            ui.add_space(4.0);
            ui.columns(2, |columns| {
                Self::option_row(
                    &mut columns[0],
                    &mut self.form.start_menu,
                    "Start menu shortcut",
                    "Pin Nova to your Start menu",
                );
                Self::option_row(
                    &mut columns[1],
                    &mut self.form.desktop_shortcut,
                    "Desktop shortcut",
                    "Place a Nova shortcut on the desktop",
                );
            });
            ui.add_space(4.0);
            Self::option_row(
                ui,
                &mut self.form.auto_update,
                "Automatic updates",
                "Check GitHub Releases, verify checksums, and install verified updates on restart",
            );
        });
        if !self.error.trim().is_empty() {
            ui.add_space(10.0);
            egui::Frame::NONE
                .fill(Color32::from_rgb(54, 25, 28))
                .stroke(egui::Stroke::new(1.0, ERROR))
                .corner_radius(egui::CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(12, 9))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(RichText::new(&self.error).color(ERROR));
                });
        }
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            let label = if upgrade { "Update Nova" } else { "Install Nova" };
            let button = egui::Button::new(RichText::new(label).strong().size(14.0).color(Color32::BLACK))
                .fill(ACCENT)
                .stroke(egui::Stroke::NONE)
                .corner_radius(egui::CornerRadius::same(8))
                .min_size(egui::Vec2::new(156.0, 38.0));
            if ui.add(button).clicked() {
                self.start_install();
            }
            let cancel = egui::Button::new(RichText::new("Cancel").color(TEXT))
                .fill(Color32::from_rgb(28, 32, 43))
                .min_size(egui::Vec2::new(96.0, 38.0));
            if ui.add(cancel).clicked() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
    }

    fn show_installing(&mut self, ui: &mut egui::Ui) {
        ui.add_space(18.0);
        card_frame().show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(
                RichText::new("Installing Nova")
                    .strong()
                    .size(20.0)
                    .color(TEXT),
            );
            ui.label(
                RichText::new(self.progress.stage.label())
                    .size(14.0)
                    .color(ACCENT),
            );
            ui.add_space(10.0);
            ui.add(
                egui::ProgressBar::new(self.progress.fraction.clamp(0.0, 1.0))
                    .desired_width(ui.available_width())
                    .desired_height(12.0)
                    .fill(ACCENT)
                    .corner_radius(egui::CornerRadius::same(6))
                    .show_percentage()
                    .animate(true),
            );
            ui.add_space(14.0);
            ui.label(
                RichText::new("Keep this window open while Nova is being configured.")
                    .small()
                    .color(MUTED),
            );
            ui.add_space(10.0);
            let current = self.progress.stage.index();
            for (index, stage) in InstallStage::ALL.iter().enumerate() {
                let done = index < current
                    || (index == current && self.progress.fraction >= 1.0);
                let active = index == current && !done;
                let (marker, color) = if done {
                    ("DONE", SUCCESS)
                } else if active {
                    ("NOW", ACCENT)
                } else {
                    ("WAIT", MUTED)
                };
                egui::Frame::NONE
                    .fill(if active {
                        ACCENT_SOFT
                    } else {
                        Color32::TRANSPARENT
                    })
                    .corner_radius(egui::CornerRadius::same(6))
                    .inner_margin(egui::Margin::symmetric(8, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(marker)
                                    .monospace()
                                    .size(11.0)
                                    .strong()
                                    .color(color),
                            );
                            ui.label(
                                RichText::new(stage.label())
                                    .size(13.0)
                                    .color(if done || active { TEXT } else { MUTED }),
                            );
                        });
                    });
            }
        });
    }

    fn show_done(&mut self, ui: &mut egui::Ui) {
        let Some(report) = self.report.clone() else {
            return;
        };
        ui.add_space(6.0);
        card_frame().show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(
                RichText::new("Nova is ready")
                    .strong()
                    .size(22.0)
                    .color(SUCCESS),
            );
            ui.add_space(8.0);
            let mut row = |label: &str, value: String| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(label).strong().color(MUTED));
                    ui.label(RichText::new(value).color(TEXT));
                });
            };
            row("Executable", report.installed_exe.display().to_string());
            row("Data folder", report.data_dir.display().to_string());
            if let Some(workspace) = &report.workspace_dir {
                row("Initial workspace", workspace.display().to_string());
            }
            ui.add_space(8.0);
            ui.label(
                RichText::new(
                    "NOVA_HOME, NOVA_DATA_DIR, NOVA_WORKSPACE, PATH, right-click \"Open with Nova\", shortcuts, and automatic GitHub Releases updates are configured.",
                )
                .small()
                .color(MUTED),
            );
            if !report.warnings.is_empty() {
                ui.add_space(10.0);
                ui.label(RichText::new("Warnings").strong().color(WARNING));
                for warning in &report.warnings {
                    ui.label(RichText::new(warning).color(WARNING));
                }
            }
        });
        if !self.error.trim().is_empty() {
            ui.add_space(8.0);
            ui.label(RichText::new(&self.error).color(ERROR));
        }
        ui.add_space(12.0);
        card_frame().show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.checkbox(&mut self.launch_after, "Launch Nova now");
        });
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            let button = egui::Button::new(RichText::new("Finish").strong().size(14.0).color(Color32::BLACK))
                .fill(ACCENT)
                .stroke(egui::Stroke::NONE)
                .corner_radius(egui::CornerRadius::same(8))
                .min_size(egui::Vec2::new(140.0, 38.0));
            if ui.add(button).clicked() {
                if self.launch_after {
                    if let Err(error) = launch_installed(
                        &report.installed_exe,
                        &report.data_dir,
                        report.workspace_dir.as_deref(),
                    ) {
                        self.error = error;
                        return;
                    }
                }
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
            if ui
                .add(
                    egui::Button::new(RichText::new("Open data folder").color(TEXT))
                        .fill(Color32::from_rgb(28, 32, 43))
                        .min_size(egui::Vec2::new(150.0, 38.0)),
                )
                .clicked()
            {
                let _ = Command::new("explorer").arg(&report.data_dir).spawn();
            }
        });
    }
}

#[derive(Clone, Copy)]
enum PathField {
    Install,
    Data,
    Workspace,
}

impl eframe::App for InstallerApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll_install(&ctx);
        self.ensure_logo(&ctx);
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(BG).inner_margin(egui::Margin::symmetric(28, 24)))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    egui::Frame::NONE
                        .fill(PANEL)
                        .stroke(egui::Stroke::new(1.0, BORDER))
                        .corner_radius(egui::CornerRadius::same(14))
                        .inner_margin(egui::Margin::symmetric(20, 16))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                self.paint_logo(ui, 56.0);
                                ui.add_space(4.0);
                                ui.vertical(|ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("Nova Setup")
                                                .strong()
                                                .size(26.0)
                                                .color(TEXT),
                                        );
                                        egui::Frame::NONE
                                            .fill(ACCENT_SOFT)
                                            .corner_radius(egui::CornerRadius::same(12))
                                            .inner_margin(egui::Margin::symmetric(8, 2))
                                            .show(ui, |ui| {
                                                ui.label(
                                                    RichText::new(format!(
                                                        "v{}",
                                                        env!("CARGO_PKG_VERSION")
                                                    ))
                                                    .size(11.0)
                                                    .strong()
                                                    .color(ACCENT),
                                                );
                                            });
                                    });
                                    ui.label(
                                        RichText::new(
                                            "Windows x64  ·  Fast, local-first code editor  ·  Unsigned build unless code-signed separately",
                                        )
                                        .size(12.0)
                                        .color(MUTED),
                                    );
                                });
                            });
                            ui.add_space(12.0);
                            ui.horizontal(|ui| {
                                Self::step_pill(
                                    ui,
                                    "1",
                                    "Configure",
                                    matches!(self.page, SetupPage::Form),
                                    matches!(self.page, SetupPage::Installing | SetupPage::Done),
                                );
                                Self::step_pill(
                                    ui,
                                    "2",
                                    "Install",
                                    matches!(self.page, SetupPage::Installing),
                                    matches!(self.page, SetupPage::Done),
                                );
                                Self::step_pill(
                                    ui,
                                    "3",
                                    "Finish",
                                    matches!(self.page, SetupPage::Done),
                                    false,
                                );
                            });
                        });
                    ui.add_space(14.0);
                    match self.page {
                        SetupPage::Form => self.show_form(ui),
                        SetupPage::Installing => self.show_installing(ui),
                        SetupPage::Done => self.show_done(ui),
                    }
                    ui.add_space(16.0);
                });
            });
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UninstallReason {
    MissingFeature,
    SlowOrUnstable,
    HardToUse,
    SwitchedEditor,
    NoLongerNeeded,
    Other,
}

impl UninstallReason {
    const ALL: [Self; 6] = [
        Self::MissingFeature,
        Self::SlowOrUnstable,
        Self::HardToUse,
        Self::SwitchedEditor,
        Self::NoLongerNeeded,
        Self::Other,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::MissingFeature => "Missing a feature I need",
            Self::SlowOrUnstable => "Too slow or unstable",
            Self::HardToUse => "Hard to use",
            Self::SwitchedEditor => "Switching to another editor",
            Self::NoLongerNeeded => "Just testing / no longer needed",
            Self::Other => "Other",
        }
    }
}

#[derive(Clone)]
struct UninstallOutcome {
    feedback: Option<Result<String, String>>,
    warnings: Vec<String>,
    fatal: Option<String>,
}

#[derive(Clone)]
enum UninstallPhase {
    Form,
    Working,
    Done(UninstallOutcome),
    Failed(String),
}

struct UninstallerApp {
    metadata: Option<InstallMetadata>,
    reason: UninstallReason,
    details: String,
    remove_data: bool,
    phase: UninstallPhase,
    receiver: Option<Receiver<UninstallOutcome>>,
    feedback_attempted: bool,
    feedback: Option<Result<String, String>>,
    logo: Option<egui::TextureHandle>,
    temp_worker: bool,
}

impl UninstallerApp {
    fn new(metadata: Option<InstallMetadata>) -> Self {
        let temp_worker = env::current_exe()
            .ok()
            .and_then(|path| path.file_name().map(|name| name.to_string_lossy().into_owned()))
            .is_some_and(|name| name.to_ascii_lowercase().starts_with("novauninstall-"));
        Self {
            metadata,
            reason: UninstallReason::MissingFeature,
            details: String::new(),
            remove_data: false,
            phase: UninstallPhase::Form,
            receiver: None,
            feedback_attempted: false,
            feedback: None,
            logo: None,
            temp_worker,
        }
    }

    fn ensure_logo(&mut self, ctx: &egui::Context) {
        if self.logo.is_none() {
            self.logo = branding::logo_texture(ctx);
        }
    }

    fn start_uninstall(&mut self, ctx: &egui::Context) {
        let Some(metadata) = self.metadata.clone() else {
            return;
        };
        let reason = self.reason.label().to_owned();
        let details = self.details.clone();
        let remove_data = self.remove_data;
        let send_feedback = !self.feedback_attempted;
        self.feedback_attempted = true;
        let (sender, receiver) = mpsc::channel();
        let repaint = ctx.clone();
        std::thread::spawn(move || {
            let outcome =
                perform_uninstall(&metadata, &reason, &details, remove_data, send_feedback);
            let _ = sender.send(outcome);
            repaint.request_repaint();
        });
        self.receiver = Some(receiver);
        self.phase = UninstallPhase::Working;
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let Some(receiver) = self.receiver.as_ref() else {
            return;
        };
        match receiver.try_recv() {
            Ok(outcome) => {
                self.receiver = None;
                if outcome.feedback.is_some() {
                    self.feedback = outcome.feedback.clone();
                }
                self.phase = match &outcome.fatal {
                    Some(error) => UninstallPhase::Failed(error.clone()),
                    None => UninstallPhase::Done(outcome),
                };
                ctx.request_repaint();
            }
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.receiver = None;
                self.phase = UninstallPhase::Failed("The uninstaller stopped unexpectedly".to_owned());
                ctx.request_repaint();
            }
        }
    }

    fn show_form(&mut self, ui: &mut egui::Ui) {
        let Some(metadata) = self.metadata.clone() else {
            ui.label(RichText::new("Nova installation information was not found.").color(ERROR));
            ui.label("If Nova is still listed in Apps & features, reinstall Nova over it and uninstall again.");
            ui.add_space(12.0);
            if ui.button("Close").clicked() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
            return;
        };
        ui.label(format!("Installed in: {}", metadata.install_dir));
        ui.label(format!("Data folder: {}", metadata.data_dir));
        ui.add_space(8.0);
        if feedback::configured_endpoint().is_none() {
            ui.label(
                RichText::new(
                    "Uninstall feedback service is not configured in this build; your reason will still be shown only on this screen.",
                )
                .color(WARNING),
            );
            ui.add_space(6.0);
        }
        ui.label(
            RichText::new("Why are you uninstalling Nova?")
                .strong()
                .color(TEXT),
        );
        ui.label(
            RichText::new("Your reason and details are submitted automatically to the Nova GitHub issue tracker so we can fix it.")
                .small()
                .color(MUTED),
        );
        for reason in UninstallReason::ALL {
            ui.radio_value(&mut self.reason, reason, reason.label());
        }
        ui.add_space(6.0);
        ui.label(RichText::new("Details (optional)").strong().color(TEXT));
        ui.add(
            egui::TextEdit::multiline(&mut self.details)
                .desired_rows(5)
                .desired_width(f32::INFINITY)
                .hint_text("What went wrong or what should we fix?"),
        );
        ui.add_space(6.0);
        ui.checkbox(
            &mut self.remove_data,
            format!(
                "Also delete Nova settings, history, and cached data ({})",
                metadata.data_dir
            ),
        );
        if !self.remove_data {
            ui.label(
                RichText::new("Your settings and data folder will be kept so a reinstall keeps your setup.")
                    .small()
                    .color(MUTED),
            );
        }
        ui.add_space(12.0);
        ui.separator();
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let button = egui::Button::new(
                RichText::new("Uninstall Nova")
                    .strong()
                    .color(Color32::WHITE),
            )
            .fill(Color32::from_rgb(170, 48, 48))
            .min_size(egui::Vec2::new(140.0, 34.0));
            if ui.add(button).clicked() {
                self.start_uninstall(ui.ctx());
            }
            if ui.button("Cancel").clicked() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
    }

    fn show_feedback(&self, ui: &mut egui::Ui) {
        if let Some(feedback) = &self.feedback {
            match feedback {
                Ok(message) => {
                    ui.label(RichText::new(message).color(ACCENT));
                }
                Err(error) => {
                    ui.label(
                        RichText::new(format!("Feedback could not be submitted automatically: {error}"))
                            .color(WARNING),
                    );
                }
            }
        }
    }

    fn show_done(&mut self, ui: &mut egui::Ui, outcome: &UninstallOutcome) {
        ui.label(
            RichText::new("Nova has been uninstalled")
                .strong()
                .size(22.0)
                .color(TEXT),
        );
        ui.add_space(8.0);
        ui.label("Shortcuts, file associations, \"Open with Nova\" menu entries, PATH/environment entries, and Nova.exe were removed.");
        ui.add_space(6.0);
        self.show_feedback(ui);
        for warning in &outcome.warnings {
            ui.label(RichText::new(warning).color(WARNING));
        }
        ui.add_space(14.0);
        let button = egui::Button::new(RichText::new("Close").strong().color(Color32::BLACK))
            .fill(ACCENT)
            .min_size(egui::Vec2::new(120.0, 34.0));
        if ui.add(button).clicked() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn show_failed(&mut self, ui: &mut egui::Ui, error: &str) {
        ui.label(RichText::new("Uninstall needs attention").strong().size(20.0).color(ERROR));
        ui.add_space(8.0);
        ui.label(RichText::new(error).color(ERROR));
        self.show_feedback(ui);
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            let button = egui::Button::new(RichText::new("Retry").strong().color(Color32::BLACK))
                .fill(ACCENT)
                .min_size(egui::Vec2::new(120.0, 34.0));
            if ui.add(button).clicked() {
                self.start_uninstall(ui.ctx());
            }
            if ui.button("Close").clicked() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
    }
}

impl eframe::App for UninstallerApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.ensure_logo(&ctx);
        self.poll(&ctx);
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(BG).inner_margin(24))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if let Some(texture) = &self.logo {
                            let (rect, _) =
                                ui.allocate_exact_size(egui::Vec2::splat(56.0), egui::Sense::hover());
                            branding::paint_logo(ui.painter(), Some(texture.id()), rect);
                        }
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new("Uninstall Nova")
                                    .strong()
                                    .size(24.0)
                                    .color(TEXT),
                            );
                            ui.label(
                                RichText::new(format!("Version {}", env!("CARGO_PKG_VERSION")))
                                    .color(MUTED),
                            );
                        });
                    });
                    ui.add_space(12.0);
                    ui.separator();
                    ui.add_space(10.0);
                    match self.phase.clone() {
                        UninstallPhase::Form => self.show_form(ui),
                        UninstallPhase::Working => {
                            ui.spinner();
                            ui.label("Submitting feedback and removing Nova...");
                        }
                        UninstallPhase::Done(outcome) => {
                            self.show_done(ui, &outcome);
                        }
                        UninstallPhase::Failed(error) => {
                            self.show_failed(ui, &error);
                        }
                    }
                });
            });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.temp_worker
            && let Ok(exe) = env::current_exe()
        {
            let script = format!(
                "ping -n 2 127.0.0.1 > nul & del /f /q \"{}\"",
                exe.display()
            );
            let _ = hidden_command("cmd").args(["/C", &script]).spawn();
        }
    }
}

fn perform_uninstall(
    metadata: &InstallMetadata,
    reason: &str,
    details: &str,
    remove_data: bool,
    send_feedback: bool,
) -> UninstallOutcome {
    let feedback_result = if send_feedback {
        Some(feedback::submit(&feedback::UninstallFeedback::new(
            reason,
            details,
            &metadata.version,
        )))
    } else {
        None
    };
    let mut warnings = Vec::new();
    let (start_link, desktop_link) = shortcut_paths();
    for link in [start_link, desktop_link].into_iter().flatten() {
        if link.exists()
            && let Err(error) = fs::remove_file(&link)
        {
            warnings.push(format!("Could not remove {}: {error}", link.display()));
        }
    }
    if let Err(error) = shell::unregister_shell() {
        warnings.push(format!("Shell integration: {error}"));
    }
    if let Err(error) = unapply_install_environment(metadata) {
        warnings.push(format!("Environment variables: {error}"));
    }
    if remove_data {
        let data_dir = PathBuf::from(metadata.data_dir.trim());
        let install_dir = PathBuf::from(metadata.install_dir.trim());
        if !metadata.data_dir.trim().is_empty() {
            if is_same_or_ancestor(&data_dir, &install_dir) {
                warnings.push(
                    "Data folder matches or contains the install folder; it was left in place"
                        .to_owned(),
                );
            } else if data_dir.exists()
                && let Err(error) = fs::remove_dir_all(&data_dir)
            {
                warnings.push(format!(
                    "Could not delete data folder {}: {error}",
                    data_dir.display()
                ));
            }
        }
    }
    let mut fatal = None;
    if !metadata.install_dir.trim().is_empty() {
        let install_dir = PathBuf::from(metadata.install_dir.trim());
        let path = install_dir.join("Nova.exe");
        if path.exists()
            && let Err(error) = fs::remove_file(&path)
        {
            fatal = Some(format!(
                "Could not remove {} (close any running Nova window and click Retry): {error}",
                path.display()
            ));
        }
        if fatal.is_none() {
            let _ = fs::remove_dir(&install_dir);
        }
    }
    if fatal.is_none() {
        remove_uninstall_entries();
    }
    UninstallOutcome {
        feedback: feedback_result,
        warnings,
        fatal,
    }
}

fn configure_style(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG;
    visuals.window_fill = PANEL;
    visuals.extreme_bg_color = PANEL;
    visuals.widgets.noninteractive.bg_fill = PANEL;
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, BORDER);
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(28, 32, 43);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(38, 44, 58);
    visuals.widgets.active.bg_fill = Color32::from_rgb(48, 55, 72);
    visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(28, 32, 43);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(38, 44, 58);
    visuals.widgets.active.weak_bg_fill = Color32::from_rgb(48, 55, 72);
    visuals.selection.bg_fill = Color32::from_rgb(45, 78, 115);
    visuals.selection.stroke = egui::Stroke::new(1.0, TEXT);
    for widget in [
        &mut visuals.widgets.noninteractive,
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.corner_radius = egui::CornerRadius::same(6);
        widget.bg_stroke = egui::Stroke::new(1.0, BORDER);
    }
    ctx.set_visuals(visuals);
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::Vec2::new(8.0, 6.0);
        style.spacing.button_padding = egui::Vec2::new(10.0, 6.0);
        style.spacing.interact_size.y = 28.0;
    });
}

pub(crate) fn run_setup() -> eframe::Result {
    let previous = load_install_metadata();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Nova Setup")
        .with_inner_size([920.0, 820.0])
        .with_min_inner_size([720.0, 560.0]);
    if let Some(icon) = branding::app_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "Nova Setup",
        options,
        Box::new(move |creation_context| {
            configure_style(&creation_context.egui_ctx);
            Ok(Box::new(InstallerApp::new(previous)))
        }),
    )
}

pub(crate) fn run_uninstall() -> eframe::Result {
    let metadata = load_install_metadata();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Uninstall Nova")
        .with_inner_size([680.0, 660.0])
        .with_min_inner_size([560.0, 520.0]);
    if let Some(icon) = branding::app_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "Uninstall Nova",
        options,
        Box::new(move |creation_context| {
            configure_style(&creation_context.egui_ctx);
            Ok(Box::new(UninstallerApp::new(metadata)))
        }),
    )
}

pub(crate) fn relaunch_uninstall_worker() -> Result<(), String> {
    let exe = env::current_exe().map_err(|error| error.to_string())?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let worker = env::temp_dir().join(format!("NovaUninstall-{}-{stamp}.exe", std::process::id()));
    fs::copy(&exe, &worker).map_err(|error| {
        format!(
            "Could not prepare the uninstaller in {}: {error}",
            worker.display()
        )
    })?;
    hidden_command(worker.to_string_lossy().as_ref())
        .arg(UNINSTALL_WORKER_FLAG)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("Could not start the uninstaller: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_lines_parse_validate_and_reject_reserved_names() {
        let parsed = parse_env_lines("# comment\nFOO=bar\nEMPTY=\nQUOTED=a=b c\n").unwrap();
        assert_eq!(
            parsed,
            vec![
                EnvPair {
                    key: "FOO".to_owned(),
                    value: "bar".to_owned(),
                },
                EnvPair {
                    key: "EMPTY".to_owned(),
                    value: String::new(),
                },
                EnvPair {
                    key: "QUOTED".to_owned(),
                    value: "a=b c".to_owned(),
                },
            ]
        );
        assert!(parse_env_lines("NO_KEY").is_err());
        assert!(parse_env_lines("1BAD=value").is_err());
        assert!(parse_env_lines("path=C:\\bin").is_err());
        assert!(parse_env_lines("NOVA_DATA_DIR=C:\\data").is_err());
        assert!(parse_env_lines("FOO=1\nfoo=2").is_err());
    }

    #[test]
    fn user_paths_expand_environment_and_clean_components() {
        let expanded = expand_env_vars(r"%USERPROFILE%\Projects\..\Work");
        assert!(!expanded.contains("%USERPROFILE%"));
        let path = normalize_user_path(r"C:\Tools\Nova\..\NovaData", "Data folder").unwrap();
        assert_eq!(path, PathBuf::from(r"C:\Tools\NovaData"));
        assert!(normalize_user_path("   ", "Data folder").is_err());
        assert!(is_same_or_ancestor(
            Path::new(r"C:\Tools"),
            Path::new(r"C:\Tools\Nova")
        ));
        assert!(!is_same_or_ancestor(
            Path::new(r"C:\Tools\Nova"),
            Path::new(r"C:\Other\NovaData")
        ));
    }

    #[test]
    fn base64_encoding_matches_powershell_padding_expectations() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
        let encoded = encode_powershell("echo 'ok'");
        assert!(!encoded.is_empty());
        assert!(encoded.chars().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '/' | '=')));
    }

    #[test]
    fn update_preference_preserves_existing_config_fields() {
        let dir = env::temp_dir().join(format!(
            "nova-setup-config-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        fs::write(&path, r#"{"font_size":18.0,"updates":{"channel":"beta"}}"#).unwrap();
        write_update_preference(&dir, true).unwrap();
        let value: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(value["font_size"], 18.0);
        assert_eq!(value["updates"]["channel"], "beta");
        assert_eq!(value["updates"]["auto_check"], true);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn install_progress_stages_are_ordered_and_monotonic() {
        let mut previous = 0.0f32;
        for (index, stage) in InstallStage::ALL.iter().enumerate() {
            assert_eq!(stage.index(), index);
            assert!(!stage.label().is_empty());
            let start = InstallProgress::new(*stage);
            let end = InstallProgress::completed(*stage);
            assert!(start.fraction >= previous);
            assert!(end.fraction > start.fraction);
            assert!(end.fraction <= 1.0);
            previous = end.fraction;
        }
        assert_eq!(InstallProgress::completed(InstallStage::Finish).fraction, 1.0);
        let app = InstallerApp::new(None);
        assert_eq!(app.page, SetupPage::Form);
        assert!(app.job.is_none());
    }

    #[test]
    fn metadata_round_trips_through_json() {
        let metadata = InstallMetadata {
            install_dir: r"C:\Tools\Nova".to_owned(),
            data_dir: r"C:\Users\demo\AppData\Roaming\Nova".to_owned(),
            workspace_dir: r"C:\Work".to_owned(),
            additional_env: vec![EnvPair {
                key: "MY_KEY".to_owned(),
                value: "value".to_owned(),
            }],
            version: "1.0.0-rc.1".to_owned(),
            add_to_path: true,
            context_menu: true,
            file_associations: true,
            start_menu: true,
            desktop_shortcut: false,
            auto_update: true,
        };
        let text = serde_json::to_string(&metadata).unwrap();
        let decoded: InstallMetadata = serde_json::from_str(&text).unwrap();
        assert_eq!(decoded, metadata);
    }
}
