#![windows_subsystem = "windows"]

mod ai;
mod app;
mod debug;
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
    platform::env_path::refresh_from_registry();
    app::run()
}
