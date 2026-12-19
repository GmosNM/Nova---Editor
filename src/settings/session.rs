use super::*;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct SessionState {
    pub workspace: Option<PathBuf>,
    #[serde(default)]
    pub workspaces: Vec<PathBuf>,
    pub active_index: usize,
    pub documents: Vec<SessionDocument>,
    #[serde(default)]
    pub recent_files: Vec<PathBuf>,
    #[serde(default)]
    pub recent_workspaces: Vec<PathBuf>,
    #[serde(default)]
    pub chat_history: Vec<AiChatMessage>,
    #[serde(default)]
    pub split: Option<SessionSplit>,
    #[serde(default)]
    pub terminal_open: bool,
    #[serde(default)]
    pub terminal_cwd: Option<PathBuf>,
    #[serde(default)]
    pub terminal_shell: Option<TerminalShell>,
    #[serde(default)]
    pub terminal_height: Option<f32>,
    #[serde(default)]
    pub terminal_split: bool,
    #[serde(default)]
    pub terminal_split_ratio: Option<f32>,
    #[serde(default)]
    pub terminal_active_tab: usize,
    #[serde(default)]
    pub terminal_tabs: Vec<SessionTerminalTab>,
    #[serde(default)]
    pub workspace_file: Option<PathBuf>,
    #[serde(default)]
    pub workspace_tabs: Vec<Vec<PathBuf>>,
    #[serde(default)]
    pub active_workspace_tab: usize,
    #[serde(default)]
    pub pinned_workspaces: Vec<PathBuf>,
    #[serde(default)]
    pub trusted_workspaces: Vec<PathBuf>,
    #[serde(default)]
    pub bookmarks: Vec<SessionBookmark>,
    #[serde(default)]
    pub search_queries: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct SessionTerminalTab {
    #[serde(default)]
    pub profile_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub cwd: Option<PathBuf>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct SessionBookmark {
    #[serde(default)]
    pub path: Option<PathBuf>,
    pub row: usize,
    pub col: usize,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub temporary: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct SessionSplit {
    #[serde(default)]
    pub left_document: Option<usize>,
    #[serde(default)]
    pub right_document: Option<usize>,
    #[serde(default)]
    pub active_left: bool,
    #[serde(default)]
    pub vertical: bool,
    #[serde(default)]
    pub minimized: Option<bool>,
    #[serde(default)]
    pub maximized: Option<bool>,
    #[serde(default)]
    pub minimized_left: Option<bool>,
    #[serde(default)]
    pub minimized_right: Option<bool>,
    #[serde(default)]
    pub maximized_left: Option<bool>,
    #[serde(default)]
    pub maximized_right: Option<bool>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SessionDocument {
    pub path: Option<PathBuf>,
    pub scratch: Option<PathBuf>,
    pub row: usize,
    pub col: usize,
    pub scroll_row: usize,
    pub scroll_col: usize,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub preview: bool,
    #[serde(default)]
    pub group: u8,
}
