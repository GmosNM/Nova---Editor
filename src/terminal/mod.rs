mod ansi;
mod completion;
mod conpty_runtime;
mod diagnostics;
mod emulator;
mod input;
mod links;
mod pty;
mod render;
mod session;
mod shell;
mod state;
#[cfg(test)]
mod tests;
mod view;
mod widgets;
use std::{
    collections::BTreeMap,
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::{Path, PathBuf},
    process::Child,
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
    time::{Duration, Instant},
};

use eframe::egui::{self, Color32, Key, Pos2, Rect, RichText, Stroke, text::LayoutJob};

use crate::Palette;
use crate::settings::{
    TerminalBellBehavior, TerminalConfig, TerminalCursorStyle, TerminalProfile, TerminalRightClick,
    TerminalShell,
};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};

const DEFAULT_PTY_COLS: usize = 120;
const DEFAULT_PTY_ROWS: usize = 30;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalOpenRequest {
    File {
        path: PathBuf,
        line: Option<usize>,
        col: Option<usize>,
    },
    FileRange {
        path: PathBuf,
        start_line: usize,
        start_col: Option<usize>,
        end_line: usize,
    },
    FileAnchor {
        path: PathBuf,
        anchor: String,
    },
    Url(String),
    ConfirmUrl(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TerminalCommandRecord {
    pub command: String,
    pub exit_code: Option<i32>,
    pub duration_ms: Option<u64>,
    pub success: bool,
}

#[derive(Clone, Debug)]
pub struct TerminalTaskSpec {
    pub title: String,
    pub shell_label: String,
    pub directory: PathBuf,
    pub command_line: String,
    pub env: BTreeMap<String, String>,
}

#[derive(Clone, Debug)]
pub struct TerminalShellExecutionEvent {
    pub execution_id: u64,
    pub finished: bool,
    pub command_line: String,
    pub cwd: Option<PathBuf>,
    pub exit_code: Option<i32>,
    pub output: Option<String>,
}

#[derive(Clone, Debug)]
pub struct TerminalExtensionSnapshot {
    pub alive: bool,
    pub exit_code: Option<i32>,
    pub pid: Option<u32>,
    pub working_directory: Option<String>,
    pub shell_events: Vec<TerminalShellExecutionEvent>,
}

#[derive(Clone, Debug, Default)]
pub struct TerminalTaskUpdate {
    pub output: String,
    pub finished: Option<Option<i32>>,
}

#[derive(Clone, Debug)]
pub struct TerminalSessionInfo {
    pub id: u64,
    pub title: String,
    pub profile_name: String,
    pub color: String,
    pub remote: bool,
    pub shell_label: String,
    pub shell_integration: bool,
    pub working_directory: Option<PathBuf>,
    pub alive: bool,
    pub running_command: Option<String>,
    pub last_exit_code: Option<i32>,
    pub commands: Vec<TerminalCommandRecord>,
    pub scrollback_limit: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TerminalPoint {
    row: usize,
    col: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TerminalSelection {
    anchor: TerminalPoint,
    focus: TerminalPoint,
}

impl TerminalSelection {
    fn ordered(self) -> (TerminalPoint, TerminalPoint) {
        if (self.anchor.row, self.anchor.col) <= (self.focus.row, self.focus.col) {
            (self.anchor, self.focus)
        } else {
            (self.focus, self.anchor)
        }
    }
}

pub struct Terminal {
    pub open: bool,
    pub input_focused: bool,
    pty_sessions: Vec<PtySession>,
    active_session: Option<u64>,
    split: bool,
    split_session: Option<u64>,
    split_ratio: f32,
    split_drag_origin: Option<f32>,
    next_session_id: u64,
    working_directory: Option<PathBuf>,
    focus_pending: bool,
    shell_config: TerminalConfig,
    pending_output: String,
    search_open: bool,
    search_query: String,
    search_case_sensitive: bool,
    search_regex: bool,
    search_error: Option<String>,
    search_index: usize,
    search_total: usize,
    search_needs_scroll: bool,
    search_focus_requested: bool,
    pub search_focused: bool,
    search_signature: Option<(String, bool, bool)>,
    preferred_height: f32,
    pending_close: Option<u64>,
    pending_close_panel: bool,
    url_confirmation: Option<String>,
    rename_target: Option<(u64, String)>,
    last_bell_audio: bool,
    pending_announcements: Vec<String>,
    repaint_wake: pty::PtyWake,
}

impl Default for Terminal {
    fn default() -> Self {
        Self::with_config(TerminalConfig::default())
    }
}


use completion::*;
use input::*;
use links::*;
use render::*;
use session::*;
use shell::*;
use widgets::*;

pub use diagnostics::{TerminalDiagnosticLevel, terminal_environment_report};
pub(crate) use diagnostics::resolve_program_in;
pub use links::open_external_url;
pub(crate) use session::create_process_job;
