use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub(super) fn default_true() -> bool {
    true
}

mod ai;
mod customization;
mod editor;
mod extensions;
mod keybindings;
mod lsp;
mod release;
mod session;
mod tasks;
mod terminal;
mod theme;
mod workspace_settings;
#[cfg(test)]
mod tests;

pub use ai::*;
pub use customization::*;
pub use editor::*;
pub use extensions::*;
pub use keybindings::*;
pub use lsp::*;
pub use release::*;
pub use session::*;
pub use tasks::*;
pub use terminal::*;
pub use theme::*;
pub use workspace_settings::*;
