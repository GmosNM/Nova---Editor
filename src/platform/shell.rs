use std::path::Path;
use std::sync::OnceLock;

pub(crate) const APP_USER_MODEL_ID: &str = "Gmos.Nova.Editor";
const PROG_ID: &str = "Nova.File";
const ASSOCIATED_EXTENSIONS: &[&str] = &[
    "rs", "py", "js", "ts", "tsx", "jsx", "json", "jsonc", "md", "txt", "toml", "yaml", "yml",
    "html", "css", "scss", "c", "h", "cpp", "hpp", "go", "java", "sh", "ps1", "xml", "sql",
];

static APP_ID_SET: OnceLock<()> = OnceLock::new();

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RegistryValue {
    pub subkey: String,
    pub name: String,
    pub value: String,
}

pub(crate) fn set_app_user_model_id() {
    if APP_ID_SET.get().is_some() {
        return;
    }
    set_app_user_model_id_now();
    let _ = APP_ID_SET.set(());
}

fn set_app_user_model_id_now() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
        let id = crate::platform::windows::wide(APP_USER_MODEL_ID);
        let _ = SetCurrentProcessExplicitAppUserModelID(id.as_ptr());
    }
}

pub(crate) fn add_to_recent_docs(path: &Path) {
    if path.as_os_str().is_empty() {
        return;
    }
    set_app_user_model_id();
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::Shell::{SHAddToRecentDocs, SHARD_PATHW};
        let wide = crate::platform::windows::wide(&path.to_string_lossy());
        SHAddToRecentDocs(SHARD_PATHW as u32, wide.as_ptr().cast());
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ShellOptions {
    pub file_associations: bool,
    pub context_menu: bool,
}

impl Default for ShellOptions {
    fn default() -> Self {
        Self {
            file_associations: true,
            context_menu: true,
        }
    }
}

pub(crate) fn shell_open_command(exe: &Path) -> String {
    format!("\"{}\" \"%1\"", exe.display())
}

#[cfg(test)]
pub(crate) fn registration_entries(exe: &Path) -> Vec<RegistryValue> {
    registration_entries_with_options(exe, ShellOptions::default())
}

pub(crate) fn registration_entries_with_options(
    exe: &Path,
    options: ShellOptions,
) -> Vec<RegistryValue> {
    let command = shell_open_command(exe);
    let icon = format!("\"{}\",0", exe.display());
    let mut entries = Vec::new();
    if options.context_menu {
        entries.extend([
            value(
                "Software\\Classes\\*\\shell\\OpenWithNova",
                "",
                "Open with Nova",
            ),
            value(
                "Software\\Classes\\*\\shell\\OpenWithNova",
                "Icon",
                &icon,
            ),
            value(
                "Software\\Classes\\*\\shell\\OpenWithNova\\command",
                "",
                &command,
            ),
            value(
                "Software\\Classes\\Directory\\shell\\OpenWithNova",
                "",
                "Open with Nova",
            ),
            value(
                "Software\\Classes\\Directory\\shell\\OpenWithNova",
                "Icon",
                &icon,
            ),
            value(
                "Software\\Classes\\Directory\\shell\\OpenWithNova\\command",
                "",
                &command,
            ),
            value(
                "Software\\Classes\\Directory\\Background\\shell\\OpenWithNova",
                "",
                "Open with Nova",
            ),
            value(
                "Software\\Classes\\Directory\\Background\\shell\\OpenWithNova",
                "Icon",
                &icon,
            ),
            value(
                "Software\\Classes\\Directory\\Background\\shell\\OpenWithNova\\command",
                "",
                &format!("\"{}\" \"%V\"", exe.display()),
            ),
        ]);
    }
    if !options.file_associations {
        return entries;
    }
    entries.extend([
        value("Software\\Classes\\Nova.File", "", "Nova source file"),
        value("Software\\Classes\\Nova.File\\DefaultIcon", "", &icon),
        value("Software\\Classes\\Nova.File\\shell\\open\\command", "", &command),
        value(
            "Software\\Classes\\Applications\\Nova.exe\\FriendlyAppName",
            "",
            "Nova",
        ),
        value(
            "Software\\Classes\\Applications\\Nova.exe\\DefaultIcon",
            "",
            &icon,
        ),
        value(
            "Software\\Classes\\Applications\\Nova.exe\\shell\\open\\command",
            "",
            &command,
        ),
        value(
            "Software\\Nova\\Capabilities",
            "ApplicationName",
            "Nova",
        ),
        value(
            "Software\\Nova\\Capabilities",
            "ApplicationDescription",
            "Nova code editor",
        ),
        value(
            "Software\\Nova\\Capabilities",
            "ApplicationIcon",
            &icon,
        ),
        value(
            "Software\\RegisteredApplications",
            "Nova",
            "Software\\Nova\\Capabilities",
        ),
    ]);
    for extension in ASSOCIATED_EXTENSIONS {
        entries.push(value(
            &format!("Software\\Classes\\.{extension}\\OpenWithProgids"),
            PROG_ID,
            "",
        ));
        entries.push(value(
            "Software\\Classes\\Applications\\Nova.exe\\SupportedTypes",
            &format!(".{extension}"),
            "",
        ));
        entries.push(value(
            "Software\\Nova\\Capabilities\\FileAssociations",
            &format!(".{extension}"),
            PROG_ID,
        ));
    }
    entries
}

fn value(subkey: &str, name: &str, value: &str) -> RegistryValue {
    RegistryValue {
        subkey: subkey.to_owned(),
        name: name.to_owned(),
        value: value.to_owned(),
    }
}

pub(crate) fn unregistration_tree_roots() -> Vec<String> {
    vec![
        "Software\\Classes\\Nova.File".to_owned(),
        "Software\\Classes\\Applications\\Nova.exe".to_owned(),
        "Software\\Classes\\*\\shell\\OpenWithNova".to_owned(),
        "Software\\Classes\\Directory\\shell\\OpenWithNova".to_owned(),
        "Software\\Classes\\Directory\\Background\\shell\\OpenWithNova".to_owned(),
        "Software\\Nova".to_owned(),
    ]
}

pub(crate) fn register_shell(exe: &Path) -> Result<(), String> {
    register_shell_with_options(exe, ShellOptions::default())
}

pub(crate) fn register_shell_with_options(
    exe: &Path,
    options: ShellOptions,
) -> Result<(), String> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, KEY_WRITE, REG_SZ, RegCloseKey, RegCreateKeyExW, RegSetValueExW};
        use windows_sys::Win32::UI::Shell::{
            SHCNE_ASSOCCHANGED, SHCNF_FLUSH, SHCNF_IDLIST, SHChangeNotify,
        };
        for entry in registration_entries_with_options(exe, options) {
            let subkey = crate::platform::windows::wide(&entry.subkey);
            let mut key = std::ptr::null_mut();
            let status = unsafe {
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    subkey.as_ptr(),
                    0,
                    std::ptr::null(),
                    0,
                    KEY_WRITE,
                    std::ptr::null(),
                    &mut key,
                    std::ptr::null_mut(),
                )
            };
            if status != 0 {
                return Err(format!(
                    "could not create registry key {} (error {status})",
                    entry.subkey
                ));
            }
            let name_wide = if entry.name.is_empty() {
                None
            } else {
                Some(crate::platform::windows::wide(&entry.name))
            };
            let data = crate::platform::windows::wide(&entry.value);
            let name_ptr = name_wide
                .as_ref()
                .map_or(std::ptr::null(), |name| name.as_ptr());
            let status = unsafe {
                RegSetValueExW(
                    key,
                    name_ptr,
                    0,
                    REG_SZ,
                    data.as_ptr().cast(),
                    (data.len() * 2) as u32,
                )
            };
            unsafe {
                RegCloseKey(key);
            }
            if status != 0 {
                return Err(format!(
                    "could not write registry value {} (error {status})",
                    entry.subkey
                ));
            }
        }
        unsafe {
            SHChangeNotify(
                SHCNE_ASSOCCHANGED as i32,
                SHCNF_IDLIST | SHCNF_FLUSH,
                std::ptr::null(),
                std::ptr::null(),
            );
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = exe;
        Err("shell registration is only supported on Windows".to_owned())
    }
}

pub(crate) fn unregister_shell() -> Result<(), String> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Registry::{
            HKEY_CURRENT_USER, KEY_SET_VALUE, RegCloseKey, RegDeleteTreeW, RegDeleteValueW,
            RegOpenKeyExW,
        };
        use windows_sys::Win32::UI::Shell::{
            SHCNE_ASSOCCHANGED, SHCNF_FLUSH, SHCNF_IDLIST, SHChangeNotify,
        };
        unsafe {
            for root in unregistration_tree_roots() {
                let wide = crate::platform::windows::wide(&root);
                RegDeleteTreeW(HKEY_CURRENT_USER, wide.as_ptr());
            }
            for extension in ASSOCIATED_EXTENSIONS {
                let subkey = crate::platform::windows::wide(&format!(
                    "Software\\Classes\\.{extension}\\OpenWithProgids"
                ));
                let mut key = std::ptr::null_mut();
                let status = RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    subkey.as_ptr(),
                    0,
                    KEY_SET_VALUE,
                    &mut key,
                );
                if status == 0 && !key.is_null() {
                    let value_name = crate::platform::windows::wide(PROG_ID);
                    RegDeleteValueW(key, value_name.as_ptr());
                    RegCloseKey(key);
                }
            }
            let registered = crate::platform::windows::wide("Software\\RegisteredApplications");
            let mut key = std::ptr::null_mut();
            let status = RegOpenKeyExW(
                HKEY_CURRENT_USER,
                registered.as_ptr(),
                0,
                KEY_SET_VALUE,
                &mut key,
            );
            if status == 0 && !key.is_null() {
                let value_name = crate::platform::windows::wide("Nova");
                RegDeleteValueW(key, value_name.as_ptr());
                RegCloseKey(key);
            }
            SHChangeNotify(
                SHCNE_ASSOCCHANGED as i32,
                SHCNF_IDLIST | SHCNF_FLUSH,
                std::ptr::null(),
                std::ptr::null(),
            );
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        Err("shell registration is only supported on Windows".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_open_with_and_capability_registration_entries() {
        let exe = Path::new(r"C:\Program Files\Nova\Nova.exe");
        let entries = registration_entries(exe);
        assert!(entries.iter().any(|entry| {
            entry.subkey == "Software\\Classes\\.rs\\OpenWithProgids"
                && entry.name == "Nova.File"
                && entry.value.is_empty()
        }));
        assert!(entries.iter().any(|entry| {
            entry.subkey == "Software\\Classes\\Nova.File\\shell\\open\\command"
                && entry.name.is_empty()
                && entry.value.contains(r#""C:\Program Files\Nova\Nova.exe" "%1""#)
        }));
        assert!(entries.iter().any(|entry| {
            entry.subkey == "Software\\Nova\\Capabilities\\FileAssociations"
                && entry.name == ".py"
                && entry.value == "Nova.File"
        }));
        assert!(entries.iter().any(|entry| {
            entry.subkey == "Software\\RegisteredApplications" && entry.name == "Nova"
        }));
        assert!(entries.iter().any(|entry| {
            entry.subkey == "Software\\Classes\\*\\shell\\OpenWithNova"
                && entry.name.is_empty()
                && entry.value == "Open with Nova"
        }));
        assert!(entries.iter().any(|entry| {
            entry.subkey == "Software\\Classes\\*\\shell\\OpenWithNova\\command"
                && entry.value.contains(r#""C:\Program Files\Nova\Nova.exe" "%1""#)
        }));
        assert!(entries.iter().any(|entry| {
            entry.subkey == "Software\\Classes\\Directory\\shell\\OpenWithNova\\command"
                && entry.value.contains(r#""C:\Program Files\Nova\Nova.exe" "%1""#)
        }));
        assert!(entries.iter().any(|entry| {
            entry.subkey == "Software\\Classes\\Directory\\Background\\shell\\OpenWithNova\\command"
                && entry.value.contains(r#""C:\Program Files\Nova\Nova.exe" "%V""#)
        }));
    }

    #[test]
    fn context_menu_only_registration_skips_file_associations() {
        let exe = Path::new(r"C:\Program Files\Nova\Nova.exe");
        let entries = registration_entries_with_options(
            exe,
            ShellOptions {
                file_associations: false,
                context_menu: true,
            },
        );
        assert!(entries.iter().any(|entry| {
            entry.subkey == "Software\\Classes\\*\\shell\\OpenWithNova\\command"
        }));
        assert!(!entries.iter().any(|entry| entry.subkey == "Software\\Classes\\Nova.File"));
        assert!(!entries.iter().any(|entry| entry.subkey.contains("OpenWithProgids")));
    }

    #[test]
    fn unregistration_covers_progid_application_and_capabilities() {
        let roots = unregistration_tree_roots();
        assert!(roots.contains(&"Software\\Classes\\Nova.File".to_owned()));
        assert!(roots.contains(&"Software\\Classes\\Applications\\Nova.exe".to_owned()));
        assert!(roots.contains(&"Software\\Classes\\*\\shell\\OpenWithNova".to_owned()));
        assert!(roots.contains(&"Software\\Classes\\Directory\\shell\\OpenWithNova".to_owned()));
        assert!(roots.contains(&"Software\\Classes\\Directory\\Background\\shell\\OpenWithNova".to_owned()));
        assert!(roots.contains(&"Software\\Nova".to_owned()));
    }
}
