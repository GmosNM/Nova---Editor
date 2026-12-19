use std::{env, ffi::OsString, os::windows::ffi::OsStringExt, ptr};

use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ, RegGetValueW,
};

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn registry_path(root: HKEY, subkey: &str) -> Option<String> {
    let subkey = wide(subkey);
    let value = wide("Path");
    let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ;
    let mut bytes = 0_u32;
    // SAFETY: all pointers are valid for the duration of the calls.
    unsafe {
        if RegGetValueW(
            root,
            subkey.as_ptr(),
            value.as_ptr(),
            flags,
            ptr::null_mut(),
            ptr::null_mut(),
            &mut bytes,
        ) != 0
            || bytes < 2
        {
            return None;
        }
        let mut buffer = vec![0_u16; bytes as usize / 2 + 1];
        let mut capacity = (buffer.len() * 2) as u32;
        if RegGetValueW(
            root,
            subkey.as_ptr(),
            value.as_ptr(),
            flags,
            ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut capacity,
        ) != 0
        {
            return None;
        }
        let length = buffer
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(buffer.len());
        Some(
            OsString::from_wide(&buffer[..length])
                .to_string_lossy()
                .into_owned(),
        )
    }
}

/// Appends machine and user PATH entries missing from this process, so tools
/// installed after the editor's parent shell started are still discoverable.
pub fn refresh_from_registry() {
    let current = env::var("PATH").unwrap_or_default();
    let mut entries: Vec<String> = current
        .split(';')
        .filter(|entry| !entry.is_empty())
        .map(str::to_owned)
        .collect();
    let sources = [
        registry_path(
            HKEY_LOCAL_MACHINE,
            r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
        ),
        registry_path(HKEY_CURRENT_USER, "Environment"),
    ];
    let mut changed = false;
    for source in sources.into_iter().flatten() {
        for entry in source.split(';').filter(|entry| !entry.is_empty()) {
            if !entries
                .iter()
                .any(|known| known.eq_ignore_ascii_case(entry))
            {
                entries.push(entry.to_owned());
                changed = true;
            }
        }
    }
    if changed {
        // SAFETY: called at the start of main before any other thread exists.
        unsafe { env::set_var("PATH", entries.join(";")) };
    }
}
