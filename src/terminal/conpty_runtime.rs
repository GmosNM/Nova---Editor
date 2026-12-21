use std::{
    fs, io,
    os::windows::ffi::OsStrExt,
    path::Path,
    ptr::null_mut,
    sync::OnceLock,
};

use windows_sys::{
    Win32::{
        Foundation::{FreeLibrary, HANDLE, HMODULE},
        System::{
            Console::{COORD, HPCON},
            LibraryLoader::{
                GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
                LoadLibraryExW,
            },
        },
    },
    core::HRESULT,
};

const RUNTIME_VERSION: &str = "1.25.261218001";
const CONPTY_DLL: &[u8] = include_bytes!("../../packaging/conpty/conpty.dll");
const OPEN_CONSOLE_EXE: &[u8] = include_bytes!("../../packaging/conpty/OpenConsole.exe");

type RawSymbol = unsafe extern "system" fn() -> isize;

type CreatePseudoConsoleFn =
    unsafe extern "system" fn(COORD, HANDLE, HANDLE, u32, *mut HPCON) -> HRESULT;
type ResizePseudoConsoleFn = unsafe extern "system" fn(HPCON, COORD) -> HRESULT;
type ClosePseudoConsoleFn = unsafe extern "system" fn(HPCON);

pub(super) struct ConptyApi {
    pub(super) create: CreatePseudoConsoleFn,
    pub(super) resize: ResizePseudoConsoleFn,
    pub(super) close: ClosePseudoConsoleFn,
}

static API: OnceLock<Result<ConptyApi, String>> = OnceLock::new();

pub(super) fn api() -> Result<&'static ConptyApi, String> {
    API.get_or_init(load).as_ref().map_err(Clone::clone)
}

fn load() -> Result<ConptyApi, String> {
    let data_dir = crate::platform::paths::data_dir().map_err(|error| {
        format!("Could not locate the Nova data directory for the bundled terminal runtime: {error}")
    })?;
    let runtime_dir = data_dir
        .join("runtime")
        .join(format!("conpty-{RUNTIME_VERSION}"));
    ensure_runtime_files(&runtime_dir)?;

    let dll_path = runtime_dir.join("conpty.dll");
    let wide_path: Vec<u16> = dll_path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let module = unsafe {
        LoadLibraryExW(
            wide_path.as_ptr(),
            null_mut(),
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    };
    if module.is_null() {
        return Err(format!(
            "Could not load the bundled ConPTY runtime from {}: {}",
            dll_path.display(),
            io::Error::last_os_error()
        ));
    }

    let result = resolve_api(module, &dll_path);
    if result.is_err() {
        unsafe { FreeLibrary(module) };
    }
    result
}

fn resolve_api(module: HMODULE, dll_path: &Path) -> Result<ConptyApi, String> {
    let create = resolve_symbol(module, b"ConptyCreatePseudoConsole\0", dll_path)?;
    let resize = resolve_symbol(module, b"ConptyResizePseudoConsole\0", dll_path)?;
    let close = resolve_symbol(module, b"ConptyClosePseudoConsole\0", dll_path)?;
    Ok(ConptyApi {
        create: unsafe { std::mem::transmute::<RawSymbol, CreatePseudoConsoleFn>(create) },
        resize: unsafe { std::mem::transmute::<RawSymbol, ResizePseudoConsoleFn>(resize) },
        close: unsafe { std::mem::transmute::<RawSymbol, ClosePseudoConsoleFn>(close) },
    })
}

fn resolve_symbol(
    module: HMODULE,
    name: &'static [u8],
    dll_path: &Path,
) -> Result<RawSymbol, String> {
    let symbol = unsafe { GetProcAddress(module, name.as_ptr()) };
    symbol.ok_or_else(|| {
        format!(
            "The bundled ConPTY runtime at {} is missing export {}",
            dll_path.display(),
            String::from_utf8_lossy(&name[..name.len().saturating_sub(1)])
        )
    })
}

fn ensure_runtime_files(runtime_dir: &Path) -> Result<(), String> {
    fs::create_dir_all(runtime_dir).map_err(|error| {
        format!(
            "Could not create the terminal runtime directory {}: {error}",
            runtime_dir.display()
        )
    })?;
    ensure_runtime_file(&runtime_dir.join("OpenConsole.exe"), OPEN_CONSOLE_EXE)?;
    ensure_runtime_file(&runtime_dir.join("conpty.dll"), CONPTY_DLL)?;
    Ok(())
}

fn ensure_runtime_file(path: &Path, expected: &[u8]) -> Result<(), String> {
    if matches_runtime_file(path, expected) {
        return Ok(());
    }
    match crate::platform::fs::atomic_replace_file(path, expected) {
        Ok(()) => Ok(()),
        Err(error) => {
            if matches_runtime_file(path, expected) {
                Ok(())
            } else {
                Err(format!(
                    "Could not install the bundled terminal runtime file {}: {error}",
                    path.display()
                ))
            }
        }
    }
}

fn matches_runtime_file(path: &Path, expected: &[u8]) -> bool {
    fs::read(path).is_ok_and(|existing| existing == expected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_directory(tag: &str) -> PathBuf {
        let directory = std::env::temp_dir().join(format!(
            "nova-conpty-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&directory).unwrap();
        directory
    }

    #[test]
    fn bundled_runtime_files_extract_and_repair_corruption() {
        let directory = temp_directory("extract");
        let dll = directory.join("conpty.dll");
        let console = directory.join("OpenConsole.exe");

        ensure_runtime_files(&directory).unwrap();
        assert_eq!(fs::read(&dll).unwrap(), CONPTY_DLL);
        assert_eq!(fs::read(&console).unwrap(), OPEN_CONSOLE_EXE);
        assert!(dll.metadata().unwrap().len() > 0);
        assert!(console.metadata().unwrap().len() > 0);
        assert_eq!(&CONPTY_DLL[..2], b"MZ");
        assert_eq!(&OPEN_CONSOLE_EXE[..2], b"MZ");

        fs::write(&dll, b"corrupt").unwrap();
        ensure_runtime_files(&directory).unwrap();
        assert_eq!(fs::read(&dll).unwrap(), CONPTY_DLL);

        let _ = fs::remove_dir_all(&directory);
    }
}
