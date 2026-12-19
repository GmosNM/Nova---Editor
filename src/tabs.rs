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
    Cr,
}

impl LineEnding {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lf => "\n",
            Self::CrLf => "\r\n",
            Self::Cr => "\r",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Lf => "LF",
            Self::CrLf => "CRLF",
            Self::Cr => "CR",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextEncoding {
    #[default]
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    Latin1,
}

impl TextEncoding {
    pub fn label(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Utf8Bom => "UTF-8 BOM",
            Self::Utf16Le => "UTF-16 LE",
            Self::Utf16Be => "UTF-16 BE",
            Self::Latin1 => "ISO-8859-1",
        }
    }

    pub const ALL: [Self; 5] = [
        Self::Utf8,
        Self::Utf8Bom,
        Self::Utf16Le,
        Self::Utf16Be,
        Self::Latin1,
    ];
}

pub fn decode_bytes(bytes: &[u8]) -> (String, TextEncoding) {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        let text = String::from_utf8_lossy(&bytes[3..]).into_owned();
        return (text, TextEncoding::Utf8Bom);
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        return (decode_utf16(&bytes[2..], true), TextEncoding::Utf16Le);
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        return (decode_utf16(&bytes[2..], false), TextEncoding::Utf16Be);
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return (text.to_owned(), TextEncoding::Utf8);
    }
    let text: String = bytes.iter().map(|byte| char::from(*byte)).collect();
    (text, TextEncoding::Latin1)
}

fn decode_utf16(bytes: &[u8], little_endian: bool) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|pair| {
            if little_endian {
                u16::from_le_bytes([pair[0], pair[1]])
            } else {
                u16::from_be_bytes([pair[0], pair[1]])
            }
        })
        .collect();
    String::from_utf16_lossy(&units)
}

pub fn encode_text(text: &str, encoding: TextEncoding) -> Vec<u8> {
    match encoding {
        TextEncoding::Utf8 => text.as_bytes().to_vec(),
        TextEncoding::Utf8Bom => {
            let mut bytes = vec![0xEF, 0xBB, 0xBF];
            bytes.extend_from_slice(text.as_bytes());
            bytes
        }
        TextEncoding::Utf16Le => {
            let mut bytes = vec![0xFF, 0xFE];
            for unit in text.encode_utf16() {
                bytes.extend_from_slice(&unit.to_le_bytes());
            }
            bytes
        }
        TextEncoding::Utf16Be => {
            let mut bytes = vec![0xFE, 0xFF];
            for unit in text.encode_utf16() {
                bytes.extend_from_slice(&unit.to_be_bytes());
            }
            bytes
        }
        TextEncoding::Latin1 => {
            let mut bytes = Vec::with_capacity(text.len());
            for ch in text.chars() {
                let code = ch as u32;
                bytes.push(if code <= 0xFF { code as u8 } else { b'?' });
            }
            bytes
        }
    }
}

pub fn latin1_is_lossy(text: &str) -> bool {
    text.chars().any(|ch| (ch as u32) > 0xFF)
}

pub fn detect_line_ending(content: &str) -> (LineEnding, bool) {
    let bytes = content.as_bytes();
    let mut first: Option<LineEnding> = None;
    let mut mixed = false;
    let mut index = 0;
    let mut seen_lf = false;
    let mut seen_crlf = false;
    let mut seen_cr = false;
    while index < bytes.len() {
        match bytes[index] {
            b'\r' => {
                let crlf = bytes.get(index + 1) == Some(&b'\n');
                let ending = if crlf {
                    seen_crlf = true;
                    LineEnding::CrLf
                } else {
                    seen_cr = true;
                    LineEnding::Cr
                };
                if let Some(first_ending) = first {
                    if first_ending != ending {
                        mixed = true;
                    }
                } else {
                    first = Some(ending);
                }
                if crlf {
                    index += 2;
                } else {
                    index += 1;
                }
            }
            b'\n' => {
                seen_lf = true;
                if let Some(first_ending) = first {
                    if first_ending != LineEnding::Lf {
                        mixed = true;
                    }
                } else {
                    first = Some(LineEnding::Lf);
                }
                index += 1;
            }
            _ => index += 1,
        }
    }
    if [seen_lf, seen_crlf, seen_cr]
        .into_iter()
        .filter(|seen| *seen)
        .count()
        > 1
    {
        mixed = true;
    }
    (first.unwrap_or(LineEnding::Lf), mixed)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiskStamp {
    pub modified: Option<SystemTime>,
    pub len: u64,
    pub readonly: bool,
}

impl DiskStamp {
    pub fn from_metadata(metadata: &fs::Metadata) -> Self {
        Self {
            modified: metadata.modified().ok(),
            len: metadata.len(),
            readonly: metadata.permissions().readonly(),
        }
    }

    pub fn of_path(path: &std::path::Path) -> Option<Self> {
        fs::metadata(path).ok().map(|metadata| Self::from_metadata(&metadata))
    }
}

#[derive(Clone)]
pub struct Snapshot {
    pub lines: Arc<[String]>,
    pub row: usize,
    pub col: usize,
    pub selection_anchor: Option<CursorPosition>,
    pub extra_cursors: Vec<CursorPosition>,
    pub extra_selections: Vec<(CursorPosition, CursorPosition)>,
    pub box_selection: Option<BoxSelection>,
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
    pub encoding: TextEncoding,
    pub mixed_line_endings: bool,
    pub read_only: bool,
    pub externally_deleted: bool,
    pub disk_stamp: Option<DiskStamp>,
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
    pub pinned: bool,
    pub preview: bool,
    pub group: u8,
}

impl Document {
    pub fn new(file: Option<PathBuf>, content: String, status: String) -> Self {
        let disk_content = file.as_ref().map(|_| content.clone());
        let (line_ending, mixed_line_endings) = detect_line_ending(&content);
        let disk_stamp = file.as_deref().and_then(DiskStamp::of_path);
        let read_only = disk_stamp.as_ref().is_some_and(|stamp| stamp.readonly);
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
            encoding: TextEncoding::Utf8,
            mixed_line_endings,
            read_only,
            externally_deleted: false,
            disk_stamp,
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
            pinned: false,
            preview: false,
            group: 0,
        }
    }

    pub fn to_text(&self) -> String {
        self.lines.join(self.line_ending.as_str())
    }

    pub fn encoded_bytes(&self) -> Vec<u8> {
        encode_text(&self.to_text(), self.encoding)
    }

    pub fn refresh_disk_stamp(&mut self) {
        match self.file.as_deref() {
            Some(path) => {
                self.disk_stamp = DiskStamp::of_path(path);
                self.read_only = self.disk_stamp.as_ref().is_some_and(|stamp| stamp.readonly);
                self.externally_deleted = self.disk_stamp.is_none();
            }
            None => {
                self.disk_stamp = None;
                self.read_only = false;
                self.externally_deleted = false;
            }
        }
    }

    pub fn disk_changed_since_stamp(&self) -> Option<bool> {
        let path = self.file.as_deref()?;
        let current = DiskStamp::of_path(path);
        Some(current != self.disk_stamp)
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
        self.open_path_with_preview(path, false)
    }

    pub fn open_path_with_preview(
        &mut self,
        path: PathBuf,
        preview: bool,
    ) -> io::Result<usize> {
        let path = fs::canonicalize(path)?;
        if let Some((index, _)) = self
            .documents
            .iter()
            .enumerate()
            .find(|(_, document)| document.file.as_ref() == Some(&path))
        {
            self.active = index;
            if !preview && self.documents[index].preview {
                self.documents[index].preview = false;
            }
            return Ok(index);
        }

        let bytes = fs::read(&path)?;
        let (content, encoding) = decode_bytes(&bytes);
        let mut document = Document::new(
            Some(path.clone()),
            content,
            format!("Opened {}", path.display()),
        );
        document.encoding = encoding;
        document.preview = preview;
        document.refresh_disk_stamp();
        if self.active().is_pristine_untitled() {
            if preview {
                document.group = self.documents[self.active].group;
            }
            self.documents[self.active] = document;
        } else if preview
            && let Some((index, active)) = self
                .documents
                .iter()
                .enumerate()
                .find(|(_, document)| {
                    document.preview
                        && !document.pinned
                        && !document.modified
                        && document.file.is_some()
                })
        {
            document.group = active.group;
            self.documents[index] = document;
            self.active = index;
        } else {
            self.documents.push(document);
            self.active = self.documents.len() - 1;
        }
        Ok(self.active)
    }

    pub fn set_pinned(&mut self, index: usize, pinned: bool) -> bool {
        let Some(document) = self.documents.get_mut(index) else {
            return false;
        };
        document.pinned = pinned;
        if pinned {
            document.preview = false;
        }
        true
    }

    pub fn set_preview(&mut self, index: usize, preview: bool) -> bool {
        let Some(document) = self.documents.get_mut(index) else {
            return false;
        };
        if document.pinned && preview {
            return false;
        }
        document.preview = preview;
        true
    }

    pub fn promote_preview(&mut self, index: usize) {
        if let Some(document) = self.documents.get_mut(index) {
            document.preview = false;
        }
    }

    pub fn set_group(&mut self, index: usize, group: u8) -> bool {
        let Some(document) = self.documents.get_mut(index) else {
            return false;
        };
        document.group = group;
        true
    }

    pub fn reorder(&mut self, from: usize, to: usize) -> bool {
        if from >= self.documents.len() || to >= self.documents.len() || from == to {
            return false;
        }
        let active_id = self.documents[self.active].recovery_name.clone();
        let document = self.documents.remove(from);
        self.documents.insert(to, document);
        if let Some(index) = self
            .documents
            .iter()
            .position(|document| document.recovery_name == active_id)
        {
            self.active = index;
        }
        true
    }

    /// Closes the given indexes; returns the removed documents paired with their old indexes.
    pub fn close_indices(&mut self, mut indices: Vec<usize>) -> Vec<(usize, Document)> {
        indices.sort_unstable();
        indices.dedup();
        indices.retain(|index| *index < self.documents.len());
        if indices.is_empty() {
            return Vec::new();
        }
        if indices.len() == self.documents.len() {
            let mut removed: Vec<(usize, Document)> = indices
                .into_iter()
                .map(|index| {
                    (
                        index,
                        std::mem::replace(
                            &mut self.documents[index],
                            Document::new(None, String::new(), "New buffer".to_owned()),
                        ),
                    )
                })
                .collect();
            removed.sort_by_key(|(index, _)| *index);
            self.documents.clear();
            self.documents
                .push(Document::new(None, String::new(), "New buffer".to_owned()));
            self.active = 0;
            return removed;
        }
        let active_id = self.documents[self.active].recovery_name.clone();
        let mut removed = Vec::new();
        for index in indices.into_iter().rev() {
            let old_index = index;
            let document = self.documents.remove(index);
            removed.push((old_index, document));
        }
        removed.reverse();
        if let Some(index) = self
            .documents
            .iter()
            .position(|document| document.recovery_name == active_id)
        {
            self.active = index;
        } else {
            self.active = self.active.min(self.documents.len().saturating_sub(1));
        }
        removed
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
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                lines.push(std::mem::take(&mut current));
            }
            '\n' => lines.push(std::mem::take(&mut current)),
            _ => current.push(ch),
        }
    }
    lines.push(current);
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
