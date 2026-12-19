#![windows_subsystem = "windows"]

mod app;
mod env_path;
mod language;
mod lsp;
mod markdown;
mod search;
mod settings;
mod syntax;
mod tabs;
mod terminal;
mod workspace;

pub(crate) use app::{Palette, highlight_color};

fn main() -> eframe::Result {
    env_path::refresh_from_registry();
    app::run()
}
