use std::{
    collections::HashSet,
    fs, io,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

static NEXT_RECOVERY_ID: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Insert,
    Command,
    VisualLine,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Pending {
    Delete,
    Yank,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CursorPosition {
    pub row: usize,
    pub col: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoxSelection {
    pub anchor: CursorPosition,
    pub cursor: CursorPosition,
    pub anchor_visual: usize,
    pub cursor_visual: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineEnding {
    Lf,
    CrLf,
}

impl LineEnding {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lf => "\n",
            Self::CrLf => "\r\n",
        }
    }
}

#[derive(Clone)]
pub struct Snapshot {
    pub lines: Arc<[String]>,
    pub row: usize,
    pub col: usize,
    pub memory_bytes: usize,
}

pub struct Document {
    pub lines: Vec<String>,
    pub folded_functions: HashSet<usize>,
    pub row: usize,
    pub col: usize,
    pub selection_anchor: Option<CursorPosition>,
    pub extra_cursors: Vec<CursorPosition>,
    pub extra_selections: Vec<(CursorPosition, CursorPosition)>,
    pub box_selection: Option<BoxSelection>,
    pub file: Option<PathBuf>,
    pub line_ending: LineEnding,
    pub modified: bool,
    pub disk_content: Option<String>,
    pub recovery_name: String,
    hide_while_pristine: bool,
    pub mode: Mode,
    pub pending: Option<Pending>,
    pub command: String,
    pub yank: String,
    pub status: String,
    pub scroll_row: usize,
    pub display_scroll_row: f32,
    pub wheel_scroll_remainder: f32,
    pub scroll_col: usize,
    pub undo: Vec<Snapshot>,
    pub redo: Vec<Snapshot>,
    pub history_bytes: usize,
    pub undo_group_active: bool,
}

impl Document {
    pub fn new(file: Option<PathBuf>, content: String, status: String) -> Self {
        let disk_content = file.as_ref().map(|_| content.clone());
        let line_ending = content
            .find('\n')
            .is_some_and(|index| index > 0 && content.as_bytes()[index - 1] == b'\r')
            .then_some(LineEnding::CrLf)
            .unwrap_or(LineEnding::Lf);
        Self {
            lines: split_lines(&content),
            folded_functions: HashSet::new(),
            row: 0,
            col: 0,
            selection_anchor: None,
            extra_cursors: Vec::new(),
            extra_selections: Vec::new(),
            box_selection: None,
            file,
            line_ending,
            modified: false,
            disk_content,
            recovery_name: format!(
                "draft-{}-{}-{}.txt",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos(),
                NEXT_RECOVERY_ID.fetch_add(1, Ordering::Relaxed)
            ),
            hide_while_pristine: false,
            mode: Mode::Normal,
            pending: None,
            command: String::new(),
            yank: String::new(),
            status,
            scroll_row: 0,
            display_scroll_row: 0.0,
            wheel_scroll_remainder: 0.0,
            scroll_col: 0,
            undo: Vec::new(),
            redo: Vec::new(),
            history_bytes: 0,
            undo_group_active: false,
        }
    }

    pub fn to_text(&self) -> String {
        self.lines.join(self.line_ending.as_str())
    }

    pub fn title(&self) -> String {
        let name = self
            .file
            .as_ref()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled".to_owned());
        format!("{}{}", name, if self.modified { " •" } else { "" })
    }

    fn is_pristine_untitled(&self) -> bool {
        self.file.is_none() && !self.modified && self.lines == [""]
    }

    fn is_visible_in_tab_bar(&self) -> bool {
        !(self.hide_while_pristine && self.is_pristine_untitled())
    }
}

pub struct TabManager {
    documents: Vec<Document>,
    active: usize,
}

impl TabManager {
    pub fn new(initial: Document) -> Self {
        Self {
            documents: vec![initial],
            active: 0,
        }
    }

    pub fn active(&self) -> &Document {
        &self.documents[self.active]
    }

    pub fn active_mut(&mut self) -> &mut Document {
        &mut self.documents[self.active]
    }

    pub fn active_index(&self) -> usize {
        self.active
    }

    pub fn len(&self) -> usize {
        self.documents.len()
    }

    pub fn iter(&self) -> impl Iterator<Item = (usize, &Document)> {
        self.documents.iter().enumerate()
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (usize, &mut Document)> {
        self.documents.iter_mut().enumerate()
    }

    pub fn is_tab_visible(&self, index: usize) -> bool {
        self.documents
            .get(index)
            .is_some_and(Document::is_visible_in_tab_bar)
    }

    pub fn hide_active_pristine_untitled(&mut self) {
        let document = self.active_mut();
        if document.is_pristine_untitled() {
            document.hide_while_pristine = true;
        }
    }

    pub fn switch(&mut self, index: usize) -> bool {
        if index >= self.documents.len() {
            return false;
        }
        self.active = index;
        let document = &mut self.documents[self.active];
        document.row = document.row.min(document.lines.len().saturating_sub(1));
        let line_len = document.lines[document.row].chars().count();
        document.col = document.col.min(line_len);
        if document.mode == Mode::Normal && line_len > 0 {
            document.col = document.col.min(line_len.saturating_sub(1));
        }
        document.extra_cursors.retain_mut(|cursor| {
            cursor.row = cursor.row.min(document.lines.len().saturating_sub(1));
            cursor.col = cursor.col.min(document.lines[cursor.row].chars().count());
            *cursor != CursorPosition {
                row: document.row,
                col: document.col,
            }
        });
        if let Some(anchor) = document.selection_anchor {
            let anchor_row = anchor.row.min(document.lines.len().saturating_sub(1));
            let anchor_col = anchor.col.min(document.lines[anchor_row].chars().count());
            document.selection_anchor = Some(CursorPosition {
                row: anchor_row,
                col: anchor_col,
            });
        }
        let line_count = document.lines.len();
        document.extra_selections.retain_mut(|(start, end)| {
            for position in [&mut *start, &mut *end] {
                position.row = position.row.min(line_count.saturating_sub(1));
                position.col = position.col.min(document.lines[position.row].chars().count());
            }
            if start > end {
                std::mem::swap(start, end);
            }
            start != end
        });
        true
    }

    pub fn switch_relative(&mut self, offset: isize) {
        let len = self.documents.len();
        let offset = offset.rem_euclid(len as isize) as usize;
        self.switch((self.active + offset) % len);
    }

    pub fn new_tab(&mut self) -> usize {
        self.documents
            .push(Document::new(None, String::new(), "New buffer".to_owned()));
        self.active = self.documents.len() - 1;
        self.active
    }

    pub fn open_path(&mut self, path: PathBuf) -> io::Result<usize> {
        let path = fs::canonicalize(path)?;
        if let Some((index, _)) = self
            .documents
            .iter()
            .enumerate()
            .find(|(_, document)| document.file.as_ref() == Some(&path))
        {
            self.active = index;
            return Ok(index);
        }

        let content = fs::read_to_string(&path)?;
        let document = Document::new(
            Some(path.clone()),
            content,
            format!("Opened {}", path.display()),
        );
        if self.active().is_pristine_untitled() {
            self.documents[self.active] = document;
        } else {
            self.documents.push(document);
            self.active = self.documents.len() - 1;
        }
        Ok(self.active)
    }

    pub fn close(&mut self, index: usize) -> Option<Document> {
        if index >= self.documents.len() {
            return None;
        }
        if self.documents.len() == 1 {
            let replacement = Document::new(None, String::new(), "New buffer".to_owned());
            return Some(std::mem::replace(&mut self.documents[0], replacement));
        }

        let removed = self.documents.remove(index);
        if index < self.active || (index == self.active && self.active == self.documents.len()) {
            self.active -= 1;
        }
        Some(removed)
    }
}

fn split_lines(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = text
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line).to_owned())
        .collect();
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::atomic::{AtomicU64, Ordering},
        time::{SystemTime, UNIX_EPOCH},
    };

    static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

    fn temp_dir() -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock should be after UNIX epoch")
            .as_nanos();
        std::env::temp_dir().join(format!(
            "nova-tabs-{}-{stamp}-{}",
            std::process::id(),
            NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed)
        ))
    }

    #[test]
    fn switching_tabs_clamps_stale_cursor_to_the_new_document() {
        let mut tabs = TabManager::new(Document::new(None, "one".to_owned(), String::new()));
        tabs.active_mut().row = 16;
        tabs.active_mut().col = 32;

        let second = tabs.new_tab();
        tabs.active_mut().lines = vec!["short".to_owned()];
        tabs.active_mut().row = 16;
        tabs.active_mut().col = 32;

        assert!(tabs.switch(second));
        assert_eq!(tabs.active().row, 0);
        assert_eq!(tabs.active().col, 4);
    }

    #[test]
    fn new_tab_and_switch_preserve_each_document_state() {
        let mut tabs = TabManager::new(Document::new(None, "one".to_owned(), String::new()));
        tabs.active_mut().row = 0;
        tabs.active_mut().col = 2;

        let second = tabs.new_tab();
        tabs.active_mut().lines[0].push_str("two");
        assert_eq!(tabs.len(), 2);

        assert!(tabs.switch(0));
        assert_eq!(tabs.active().lines, ["one"]);
        assert_eq!(tabs.active().col, 2);

        assert!(tabs.switch(second));
        assert_eq!(tabs.active().lines, ["two"]);
    }

    #[test]
    fn document_serialization_preserves_lf_and_crlf_endings() {
        let lf = Document::new(None, "first\nsecond\n".to_owned(), String::new());
        assert_eq!(lf.to_text(), "first\nsecond\n");

        let crlf = Document::new(None, "first\r\nsecond\r\n".to_owned(), String::new());
        assert_eq!(crlf.to_text(), "first\r\nsecond\r\n");

        let no_final_newline = Document::new(None, "first\r\nsecond".to_owned(), String::new());
        assert_eq!(no_final_newline.to_text(), "first\r\nsecond");
    }

    #[test]
    fn opening_the_same_file_reuses_its_tab() {
        let dir = temp_dir();
        fs::create_dir_all(&dir).expect("create test directory");
        let path = dir.join("sample.txt");
        fs::write(&path, "sample").expect("write test file");
        let mut tabs = TabManager::new(Document::new(None, String::new(), String::new()));

        let first = tabs.open_path(path.clone()).expect("open file");
        let duplicate = tabs.open_path(path).expect("open file again");

        assert_eq!(first, duplicate);
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs.active().lines, ["sample"]);
        fs::remove_dir_all(dir).expect("remove test directory");
    }

    #[test]
    fn opening_a_file_reuses_the_pristine_untitled_tab() {
        let dir = temp_dir();
        fs::create_dir_all(&dir).expect("create test directory");
        let path = dir.join("sample.txt");
        fs::write(&path, "sample").expect("write test file");
        let mut tabs = TabManager::new(Document::new(None, String::new(), "New buffer".to_owned()));

        tabs.open_path(path).expect("open file");

        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs.active().title(), "sample.txt");
        assert_eq!(tabs.active().lines, ["sample"]);
        fs::remove_dir_all(dir).expect("remove test directory");
    }

    #[test]
    fn workspace_hides_only_the_pristine_untitled_tab() {
        let mut tabs = TabManager::new(Document::new(None, String::new(), String::new()));

        tabs.hide_active_pristine_untitled();

        assert!(!tabs.is_tab_visible(0));
        tabs.active_mut().modified = true;
        assert!(tabs.is_tab_visible(0));
        let new_tab = tabs.new_tab();
        assert!(tabs.is_tab_visible(new_tab));
    }

    #[test]
    fn opening_a_file_preserves_a_nonempty_untitled_draft() {
        let dir = temp_dir();
        fs::create_dir_all(&dir).expect("create test directory");
        let path = dir.join("sample.txt");
        fs::write(&path, "sample").expect("write test file");
        let mut tabs = TabManager::new(Document::new(
            None,
            "unsaved draft".to_owned(),
            "New buffer".to_owned(),
        ));
        tabs.active_mut().modified = true;

        tabs.open_path(path).expect("open file");

        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs.active().lines, ["sample"]);
        assert!(tabs.switch(0));
        assert_eq!(tabs.active().lines, ["unsaved draft"]);
        fs::remove_dir_all(dir).expect("remove test directory");
    }

    #[test]
    fn closing_a_tab_keeps_a_valid_active_tab() {
        let mut tabs = TabManager::new(Document::new(None, "first".to_owned(), String::new()));
        tabs.new_tab();
        tabs.active_mut().lines[0] = "second".to_owned();

        tabs.close(1).expect("close active tab");
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs.active().lines, ["first"]);

        tabs.close(0).expect("close last tab");
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs.active().lines, [""]);
        assert!(tabs.active().file.is_none());
    }

    #[test]
    fn closing_a_tab_before_the_active_one_preserves_the_active_document() {
        let mut tabs = TabManager::new(Document::new(None, "first".to_owned(), String::new()));
        tabs.new_tab();
        tabs.active_mut().lines[0] = "second".to_owned();
        tabs.new_tab();
        tabs.active_mut().lines[0] = "third".to_owned();

        tabs.close(0).expect("close first tab");

        assert_eq!(tabs.active_index(), 1);
        assert_eq!(tabs.active().lines, ["third"]);
        assert_eq!(tabs.len(), 2);
    }

    #[test]
    fn switching_tabs_wraps_in_both_directions() {
        let mut tabs = TabManager::new(Document::new(None, String::new(), String::new()));
        tabs.new_tab();
        tabs.new_tab();

        tabs.switch_relative(1);
        assert_eq!(tabs.active_index(), 0);
        tabs.switch_relative(-1);
        assert_eq!(tabs.active_index(), 2);
    }

    #[test]
    fn switching_tabs_relative_clamps_stale_cursor() {
        let mut tabs = TabManager::new(Document::new(None, String::new(), String::new()));
        tabs.new_tab();
        tabs.active_mut().lines = vec!["short".to_owned()];
        tabs.active_mut().row = 12;
        tabs.active_mut().col = 20;

        tabs.switch_relative(-1);
        assert_eq!(tabs.active_index(), 0);
        tabs.switch_relative(1);
        assert_eq!(tabs.active().row, 0);
        assert_eq!(tabs.active().col, 4);
    }
}
