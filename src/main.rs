#![windows_subsystem = "windows"]

mod ai;
mod app;
mod branding;
mod debug;
mod extensions;
mod git;
mod i18n;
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

fn attach_parent_console() {
    #[cfg(windows)]
    unsafe {
        let _ = windows_sys::Win32::System::Console::AttachConsole(
            windows_sys::Win32::System::Console::ATTACH_PARENT_PROCESS,
        );
    }
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let executable_name = std::env::current_exe()
        .ok()
        .and_then(|path| {
            path.file_stem()
                .map(|stem| stem.to_string_lossy().to_ascii_lowercase())
        })
        .unwrap_or_default();
    if args.first().map(String::as_str) == Some("--uninstall-worker") {
        let _ = platform::setup::run_uninstall();
        return Ok(());
    }
    if args.first().map(String::as_str) == Some("--uninstall")
        || executable_name.starts_with("novauninstall")
    {
        if let Err(error) = platform::setup::relaunch_uninstall_worker() {
            platform::windows::show_error("Uninstall Nova", &error);
        }
        return Ok(());
    }
    if args.first().map(String::as_str) == Some("--setup")
        || executable_name.starts_with("novasetup")
    {
        return platform::setup::run_setup();
    }
    if let Some(mode) = args.first().and_then(|arg| match arg.as_str() {
        "--apply-update" => Some("apply"),
        "--rollback-update" => Some("rollback"),
        _ => None,
    }) {
        let _ = platform::paths::configure(false, None);
        if let Ok(data_dir) = platform::paths::data_dir() {
            platform::logging::init(&data_dir, 2 * 1024 * 1024, 5);
        }
        let result = args
            .get(1)
            .ok_or_else(|| "missing update helper command file".to_owned())
            .and_then(|path| platform::updater::run_helper(mode, std::path::Path::new(path)));
        if let Err(error) = &result {
            platform::logging::error("updater", error);
        }
        std::process::exit(if result.is_ok() { 0 } else { 1 });
    }
    if args.first().map(String::as_str) == Some("extension") {
        attach_parent_console();
        let code = extensions::run_cli(&args).unwrap_or(2);
        std::process::exit(code);
    }
    if args.first().map(String::as_str) == Some("update") {
        attach_parent_console();
        match platform::updater::run_cli(&args[1..]) {
            Ok(message) => println!("{message}"),
            Err(error) => {
                eprintln!("Nova update: {error}");
                std::process::exit(2);
            }
        }
        return Ok(());
    }
    let launch = match platform::cli::parse_args(&args) {
        Ok(launch) => launch,
        Err(error) => {
            attach_parent_console();
            eprintln!("Nova: {error}\n\n{}", platform::cli::USAGE);
            std::process::exit(2);
        }
    };
    if let Err(error) = platform::paths::configure(launch.portable, launch.data_dir.as_deref()) {
        attach_parent_console();
        eprintln!("Nova: {error}");
        std::process::exit(2);
    }
    if let Some(action) = launch.action.clone() {
        attach_parent_console();
        let data_dir = platform::paths::data_dir();
        if let Ok(directory) = &data_dir {
            platform::logging::init(directory, 2 * 1024 * 1024, 5);
        }
        let result = match action {
            platform::cli::CliAction::Help => {
                println!("{}", platform::cli::USAGE);
                Ok(())
            }
            platform::cli::CliAction::Version => {
                println!("Nova {}", env!("CARGO_PKG_VERSION"));
                Ok(())
            }
            platform::cli::CliAction::ExportDiagnostics(output) => {
                let directory = match data_dir {
                    Ok(directory) => directory,
                    Err(error) => {
                        eprintln!("Nova: {error}");
                        std::process::exit(2);
                    }
                };
                let output = if output.as_os_str().is_empty() {
                    None
                } else {
                    Some(output.as_path())
                };
                match platform::diagnostics::export_bundle(&directory, output) {
                    Ok(path) => {
                        println!("Diagnostics bundle written to {}", path.display());
                        Ok(())
                    }
                    Err(error) => Err(error),
                }
            }
            platform::cli::CliAction::RegisterShell => std::env::current_exe()
                .map_err(|error| error.to_string())
                .and_then(|exe| platform::shell::register_shell(&exe))
                .map(|()| println!("Registered Nova file associations and Open with Nova")),
            platform::cli::CliAction::UnregisterShell => platform::shell::unregister_shell()
                .map(|()| println!("Removed Nova per-user shell integration")),
        };
        match result {
            Ok(()) => return Ok(()),
            Err(error) => {
                eprintln!("Nova: {error}");
                std::process::exit(2);
            }
        }
    }
    if let Ok(directory) = platform::paths::data_dir() {
        platform::logging::init(&directory, 2 * 1024 * 1024, 5);
        platform::crash::configure(&directory, true, false, None);
    }
    platform::shell::set_app_user_model_id();
    let mut _instance_guard: Option<platform::instance::PrimaryGuard> = None;
    if !launch.new_instance && !launch.new_window {
        if let Ok(directory) = platform::paths::data_dir() {
            let pipe = platform::instance::pipe_name_for(&directory);
            match platform::instance::claim_or_forward(&pipe, &launch) {
                Ok(platform::instance::InstanceRole::Forwarded) => {
                    platform::logging::info(
                        "instance",
                        "forwarded launch request to an existing Nova window",
                    );
                    return Ok(());
                }
                Ok(platform::instance::InstanceRole::Primary(guard)) => {
                    _instance_guard = Some(guard);
                }
                Err(error) => {
                    platform::logging::warn(
                        "instance",
                        &format!("single-instance setup failed: {error}"),
                    );
                }
            }
        }
    }
    let restart_args = platform::updater::next_restart_args(&args);
    match platform::updater::startup_recover(&restart_args) {
        platform::updater::StartupOutcome::Continue => {}
        platform::updater::StartupOutcome::SpawnedApply
        | platform::updater::StartupOutcome::SpawnedRollback => return Ok(()),
    }
    platform::env_path::refresh_from_registry();
    app::run(launch)
}
