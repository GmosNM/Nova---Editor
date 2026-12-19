use super::*;
use crate::search::TextMatch;
use std::{
    collections::HashMap,
    sync::atomic::{AtomicBool, Ordering},
};

const REPLACE_PREVIEW_LIMIT: usize = 5_000;

#[derive(Default)]
pub(super) struct ReplaceFilesState {
    pub replacement: String,
    pub preview: Option<ReplacePreview>,
}

pub(super) struct ReplacePreview {
    roots: Vec<PathBuf>,
    query: String,
    replacement: String,
    files: Vec<ReplaceFile>,
    skipped_binary: usize,
}

struct ReplaceFile {
    path: PathBuf,
    original: String,
    disk: String,
    matches: Vec<ReplaceOccurrence>,
}

struct ReplaceOccurrence {
    range: TextMatch,
    before: String,
    after: String,
    selected: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn directory() -> PathBuf {
        let path = env::temp_dir().join(format!(
            "nova-replace-{}-{}",
            std::process::id(),
            NEXT_ATOMIC_SAVE_ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        path
    }

    #[test]
    fn preview_uses_unsaved_buffers_and_applies_only_selected_changes_with_undo() {
        let root = directory();
        let first = root.join("first.txt");
        let second = root.join("second.txt");
        fs::write(&first, "old\r\nold\r\n").unwrap();
        fs::write(&second, "old two\n").unwrap();
        let mut editor = EditorApp::new(None, String::new(), String::new());
        editor.workspace.open(&root).unwrap();
        editor.tabs.open_path(first.clone()).unwrap();
        editor.lines[0] = "unsaved OLD".into();
        editor.modified = true;
        editor.find_files_query = "old".into();
        editor.replace_files.replacement = "new".into();
        editor.preview_workspace_replacements().unwrap();
        let preview = editor.replace_files.preview.as_mut().unwrap();
        let first_file = preview
            .files
            .iter_mut()
            .find(|file| file.path.ends_with("first.txt"))
            .unwrap();
        assert_eq!(first_file.matches.len(), 2);
        first_file.matches[1].selected = false;
        assert_eq!(editor.apply_workspace_replacements().unwrap(), 2);
        assert_eq!(editor.tabs.active().to_text(), "unsaved new\r\nold\r\n");
        assert_eq!(fs::read_to_string(&first).unwrap(), "old\r\nold\r\n");
        assert_eq!(fs::read_to_string(&second).unwrap(), "old two\n");
        editor.undo();
        assert_eq!(editor.tabs.active().to_text(), "unsaved OLD\r\nold\r\n");
        assert!(editor.tabs.iter().any(|(_, doc)| {
            doc.file
                .as_ref()
                .is_some_and(|path| path.ends_with("second.txt"))
                && doc.to_text() == "new two\n"
                && doc.modified
        }));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn stale_preview_does_not_apply_any_file() {
        let root = directory();
        fs::write(root.join("a.txt"), "old").unwrap();
        let changed = root.join("b.txt");
        fs::write(&changed, "old").unwrap();
        let mut editor = EditorApp::new(None, String::new(), String::new());
        editor.workspace.open(&root).unwrap();
        editor.find_files_query = "old".into();
        editor.replace_files.replacement = "new".into();
        editor.preview_workspace_replacements().unwrap();
        fs::write(changed, "externally changed").unwrap();
        assert!(
            editor
                .apply_workspace_replacements()
                .unwrap_err()
                .contains("changed since preview")
        );
        assert_eq!(editor.tabs.len(), 1);
        assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), "old");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn preview_rejects_external_changes_to_open_buffers() {
        let root = directory();
        let path = root.join("open.txt");
        fs::write(&path, "old").unwrap();
        let mut editor = EditorApp::new(None, String::new(), String::new());
        editor.workspace.open(&root).unwrap();
        editor.tabs.open_path(path.clone()).unwrap();
        editor.find_files_query = "old".into();
        editor.replace_files.replacement = "new".into();
        editor.preview_workspace_replacements().unwrap();
        fs::write(&path, "changed externally").unwrap();
        assert!(
            editor
                .apply_workspace_replacements()
                .unwrap_err()
                .contains("changed since preview")
        );
        assert_eq!(editor.tabs.active().to_text(), "old");
        fs::remove_dir_all(root).unwrap();
    }
}

impl EditorApp {
    #[cfg(test)]
    pub(super) fn preview_workspace_replacements(&mut self) -> Result<(), String> {
        let roots = self.workspace.roots().to_vec();
        if roots.is_empty() {
            return Err("Open a workspace folder first".into());
        }
        let open = self.replacement_open_buffers();
        self.replace_files.preview = Some(build_replace_preview(
            roots,
            self.find_files_query.clone(),
            self.replace_files.replacement.clone(),
            open,
            None,
        )?);
        Ok(())
    }

    pub(super) fn replacement_open_buffers(&self) -> HashMap<PathBuf, String> {
        self.tabs
            .iter()
            .filter_map(|(_, document)| {
                document
                    .file
                    .as_ref()
                    .map(|path| (path.clone(), document.to_text()))
            })
            .collect()
    }
}

pub(super) fn build_replace_preview(
    roots: Vec<PathBuf>,
    query: String,
    replacement: String,
    open_buffers: HashMap<PathBuf, String>,
    cancel: Option<&AtomicBool>,
) -> Result<ReplacePreview, String> {
    if query.is_empty() || query.contains(['\n', '\r']) {
        return Err("Enter a non-empty, single-line search term".into());
    }

    if replacement.contains(['\n', '\r']) {
        return Err("Replace in Files currently supports single-line replacements".into());
    }
    let mut workspace = Workspace::default();
    workspace
        .restore_roots(&roots)
        .map_err(|error| error.to_string())?;
    let mut files = Vec::new();
    let mut count = 0;
    let mut skipped_binary = 0;
    for path in workspace
        .files_cancellable(cancel)
        .map_err(|error| error.to_string())?
    {
        if cancel.is_some_and(|cancel| cancel.load(Ordering::Relaxed)) {
            return Err("Search cancelled".into());
        }
        let path = fs::canonicalize(&path)
            .map_err(|error| format!("Cannot resolve {}: {error}", path.display()))?;
        if !roots.iter().any(|root| path.starts_with(root)) {
            return Err(format!("File is outside the workspace: {}", path.display()));
        }
        let open = open_buffers.get(&path);
        let disk = match fs::read_to_string(&path) {
            Ok(text) if !text.contains('\0') => text,
            Ok(_) => {
                skipped_binary += 1;
                continue;
            }
            Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                skipped_binary += 1;
                continue;
            }
            Err(error) => return Err(format!("Cannot read {}: {error}", path.display())),
        };
        let original = open.cloned().unwrap_or_else(|| disk.clone());
        let document = Document::new(None, original.clone(), String::new());
        let mut found = search::find_text_matches(&document.lines, &query);
        if !found.is_empty() && document.to_text() != original {
            return Err(format!(
                "{} has mixed or unsupported line endings; replacement was not previewed",
                path.display()
            ));
        }
        let mut end = None;
        found.retain(|item| {
            if end.is_some_and(|previous| item.start < previous) {
                return false;
            }
            end = Some(item.end);
            true
        });
        count += found.len();
        if count > REPLACE_PREVIEW_LIMIT {
            return Err(format!(
                "More than {REPLACE_PREVIEW_LIMIT} matches; narrow the search"
            ));
        }
        if found.is_empty() {
            continue;
        }
        let matches = found
            .into_iter()
            .map(|range| {
                let before = document.lines[range.start.row].clone();
                let start = before
                    .char_indices()
                    .nth(range.start.col)
                    .map_or(before.len(), |(byte, _)| byte);
                let end = before
                    .char_indices()
                    .nth(range.end.col)
                    .map_or(before.len(), |(byte, _)| byte);
                let after = format!("{}{}{}", &before[..start], replacement, &before[end..]);
                ReplaceOccurrence {
                    range,
                    before,
                    after,
                    selected: true,
                }
            })
            .collect();
        files.push(ReplaceFile {
            path,
            original,
            disk,
            matches,
        });
    }
    Ok(ReplacePreview {
        roots,
        query,
        replacement,
        files,
        skipped_binary,
    })
}

impl EditorApp {
    pub(super) fn apply_workspace_replacements(&mut self) -> Result<usize, String> {
        let preview = self
            .replace_files
            .preview
            .as_ref()
            .ok_or("Preview the replacements first")?;
        if self.workspace.roots() != preview.roots.as_slice()
            || self.find_files_query != preview.query
            || self.replace_files.replacement != preview.replacement
        {
            return Err("Workspace or search changed; create a new preview".into());
        }
        let mut prepared = Vec::new();
        let mut total = 0;
        for file in &preview.files {
            let selected: Vec<_> = file
                .matches
                .iter()
                .filter(|item| item.selected)
                .map(|item| item.range)
                .collect();
            if selected.is_empty() {
                continue;
            }
            let canonical = fs::canonicalize(&file.path)
                .map_err(|error| format!("Cannot resolve {}: {error}", file.path.display()))?;
            if canonical != file.path
                || !preview
                    .roots
                    .iter()
                    .any(|root| canonical.starts_with(root))
            {
                return Err(format!("File location changed: {}", file.path.display()));
            }
            let disk = fs::read_to_string(&file.path)
                .map_err(|error| format!("Cannot read {}: {error}", file.path.display()))?;
            if disk != file.disk {
                return Err(format!(
                    "{} changed since preview; preview again",
                    file.path.display()
                ));
            }
            let open = self
                .tabs
                .iter()
                .find(|(_, document)| document.file.as_ref() == Some(&file.path));
            let current = match open {
                Some((_, document)) => document.to_text(),
                None => disk,
            };
            if current != file.original {
                return Err(format!(
                    "{} changed since preview; preview again",
                    file.path.display()
                ));
            }
            let mut lines = Document::new(None, current.clone(), String::new()).lines;
            for range in selected.iter().rev() {
                let line = &mut lines[range.start.row];
                let start = line
                    .char_indices()
                    .nth(range.start.col)
                    .map_or(line.len(), |(byte, _)| byte);
                let end = line
                    .char_indices()
                    .nth(range.end.col)
                    .map_or(line.len(), |(byte, _)| byte);
                line.replace_range(start..end, &preview.replacement);
            }
            total += selected.len();
            prepared.push((
                file.path.clone(),
                current,
                open.map(|(index, _)| index),
                lines,
            ));
        }
        if total == 0 {
            return Err("Select at least one replacement".into());
        }
        let original = self.tabs.active_index();
        for (path, content, index, lines) in prepared {
            if let Some(index) = index {
                self.switch_active_tab(index);
            } else {
                self.store_active_syntax_state();
                self.tabs.new_tab();
                self.load_active_syntax_state();
                *self.tabs.active_mut() = Document::new(Some(path), content, String::new());
            }
            self.reset_search_for_active_document();
            self.undo_group_active = false;
            self.record_undo();
            self.lines = lines;
            self.clamp_cursor();
            self.changed();
        }
        self.switch_active_tab(original);
        self.reset_search_for_active_document();
        self.replace_files.preview = None;
        Ok(total)
    }

    pub(super) fn show_replace_preview(&mut self, ui: &mut egui::Ui) {
        let Some(preview) = self.replace_files.preview.as_mut() else {
            return;
        };
        let total: usize = preview.files.iter().map(|file| file.matches.len()).sum();
        ui.label(format!("{total} matches in {} files; {} binary files skipped. Changes open as unsaved tabs; autosave may save them.", preview.files.len(), preview.skipped_binary));
        ui.horizontal(|ui| {
            if ui.button("Select all").clicked() {
                for file in &mut preview.files {
                    for item in &mut file.matches {
                        item.selected = true;
                    }
                }
            }
            if ui.button("Select none").clicked() {
                for file in &mut preview.files {
                    for item in &mut file.matches {
                        item.selected = false;
                    }
                }
            }
        });
        egui::ScrollArea::vertical()
            .max_height(280.0)
            .show(ui, |ui| {
                for file in &mut preview.files {
                    let label = preview
                        .roots
                        .iter()
                        .find_map(|root| file.path.strip_prefix(root).ok())
                        .unwrap_or(&file.path);
                    ui.strong(label.display().to_string());
                    for item in &mut file.matches {
                        ui.horizontal(|ui| {
                            ui.checkbox(
                                &mut item.selected,
                                format!("Line {}", item.range.start.row + 1),
                            );
                            ui.vertical(|ui| {
                                ui.label(format!("- {}", item.before));
                                ui.label(format!("+ {}", item.after));
                            });
                        });
                    }
                }
            });
        if ui.button("Apply selected to editor tabs").clicked() {
            self.status = match self.apply_workspace_replacements() {
                Ok(count) => format!("Replaced {count} match(es) in tabs; save to keep changes"),
                Err(error) => format!("Replace in Files: {error}"),
            };
        }
    }
}
