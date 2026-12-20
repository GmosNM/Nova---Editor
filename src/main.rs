#![windows_subsystem = "windows"]

mod ai;
mod app;
mod branding;
mod debug;
mod extensions;
mod git;
mod language;
mod lsp;
mod platform;
mod markdown;
mod search;
mod settings;
mod syntax;
mod tabs;
mod tasks;
mod terminal;
mod testing;
mod workspace;

pub(crate) use app::{Palette, highlight_color};

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("extension") {
        #[cfg(windows)]
        unsafe {
            let _ = windows_sys::Win32::System::Console::AttachConsole(
                windows_sys::Win32::System::Console::ATTACH_PARENT_PROCESS,
            );
        }
        let code = extensions::run_cli(&args).unwrap_or(2);
        std::process::exit(code);
    }
    platform::env_path::refresh_from_registry();
    app::run()
}
