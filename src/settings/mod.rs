use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub(super) fn default_true() -> bool {
    true
}

mod ai;
mod editor;
mod keybindings;
mod lsp;
mod session;
mod tasks;
mod terminal;
mod theme;
mod workspace_settings;
#[cfg(test)]
mod tests;

pub use ai::*;
pub use editor::*;
pub use keybindings::*;
pub use lsp::*;
pub use session::*;
pub use tasks::*;
pub use terminal::*;
pub use theme::*;
pub use workspace_settings::*;
