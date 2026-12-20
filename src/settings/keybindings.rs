use super::*;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct Keybindings {
    pub command_palette: String,
    pub project_run: String,
    pub project_test: String,
    pub quick_open: String,
    pub find_in_files: String,
    pub search: String,
    pub save: String,
    pub save_as: String,
    pub markdown_preview: String,
    pub split_editor: String,
    pub open_file: String,
    pub new_tab: String,
    pub close_tab: String,
    pub next_tab: String,
    pub open_workspace: String,
    pub terminal: String,
    pub undo: String,
    pub redo: String,
    pub completion: String,
    pub hover: String,
    pub definition: String,
    pub signature_help: String,
    pub rename_symbol: String,
    pub find_references: String,
    pub goto_line: String,
    pub format_document: String,
    pub quick_fix: String,
    pub toggle_wrap: String,
    pub toggle_comment: String,
    #[serde(default)]
    pub custom: BTreeMap<String, String>,
    #[serde(default)]
    pub scopes: BTreeMap<String, CommandScope>,
}

impl Keybindings {
    fn legacy_binding_mut(&mut self, id: &str) -> Option<&mut String> {
        Some(match id {
            "command_palette" => &mut self.command_palette,
            "project_run" => &mut self.project_run,
            "project_test" => &mut self.project_test,
            "quick_open" => &mut self.quick_open,
            "find_in_files" => &mut self.find_in_files,
            "search" => &mut self.search,
            "save" => &mut self.save,
            "save_as" => &mut self.save_as,
            "markdown_preview" => &mut self.markdown_preview,
            "split_editor" => &mut self.split_editor,
            "open_file" => &mut self.open_file,
            "new_tab" => &mut self.new_tab,
            "close_tab" => &mut self.close_tab,
            "next_tab" => &mut self.next_tab,
            "open_workspace" => &mut self.open_workspace,
            "terminal" => &mut self.terminal,
            "undo" => &mut self.undo,
            "redo" => &mut self.redo,
            "completion" => &mut self.completion,
            "hover" => &mut self.hover,
            "definition" => &mut self.definition,
            "signature_help" => &mut self.signature_help,
            "rename_symbol" => &mut self.rename_symbol,
            "find_references" => &mut self.find_references,
            "goto_line" => &mut self.goto_line,
            "format_document" => &mut self.format_document,
            "quick_fix" => &mut self.quick_fix,
            "toggle_wrap" => &mut self.toggle_wrap,
            "toggle_comment" => &mut self.toggle_comment,
            _ => return None,
        })
    }

    pub fn migrate(&mut self) -> bool {
        const LEGACY_IDS: [&str; 29] = [
            "command_palette",
            "project_run",
            "project_test",
            "quick_open",
            "find_in_files",
            "search",
            "save",
            "save_as",
            "markdown_preview",
            "split_editor",
            "open_file",
            "new_tab",
            "close_tab",
            "next_tab",
            "open_workspace",
            "terminal",
            "undo",
            "redo",
            "completion",
            "hover",
            "definition",
            "signature_help",
            "rename_symbol",
            "find_references",
            "goto_line",
            "format_document",
            "quick_fix",
            "toggle_wrap",
            "toggle_comment",
        ];
        let mut changed = false;
        for id in LEGACY_IDS {
            if let Some(binding) = self.custom.remove(id) {
                let binding = binding.trim().to_owned();
                if let Some(legacy) = self.legacy_binding_mut(id)
                    && *legacy != binding
                {
                    *legacy = binding;
                }
                changed = true;
            }
            if let Some(legacy) = self.legacy_binding_mut(id) {
                let trimmed = legacy.trim().to_owned();
                if *legacy != trimmed {
                    *legacy = trimmed;
                    changed = true;
                }
            }
        }
        let custom = std::mem::take(&mut self.custom);
        for (id, binding) in custom {
            let trimmed_id = id.trim();
            if trimmed_id.is_empty() {
                changed = true;
                continue;
            }
            let trimmed_binding = binding.trim();
            if trimmed_id != id || trimmed_binding != binding {
                changed = true;
            }
            self.custom
                .entry(trimmed_id.to_owned())
                .or_insert_with(|| trimmed_binding.to_owned());
        }
        let scopes = std::mem::take(&mut self.scopes);
        for (id, scope) in scopes {
            let trimmed_id = id.trim();
            if trimmed_id.is_empty() {
                changed = true;
                continue;
            }
            if trimmed_id != id {
                changed = true;
            }
            self.scopes.entry(trimmed_id.to_owned()).or_insert(scope);
        }
        changed
    }

    pub fn binding_for(&self, id: &str) -> Option<String> {
        if let Some(binding) = self.custom.get(id) {
            return Some(binding.clone());
        }
        let mut copy = self.clone();
        copy.legacy_binding_mut(id).map(|binding| binding.clone())
    }

    pub fn set_binding(&mut self, id: &str, binding: &str) {
        let binding = binding.trim();
        if let Some(legacy) = self.legacy_binding_mut(id) {
            *legacy = binding.to_owned();
            self.custom.remove(id);
        } else {
            self.custom.insert(id.to_owned(), binding.to_owned());
        }
    }

    pub fn reset_binding(&mut self, id: &str) {
        self.custom.remove(id);
        let defaults = Self::default();
        if let Some(legacy) = self.legacy_binding_mut(id) {
            if let Some(default_value) = defaults.binding_for(id) {
                *legacy = default_value;
            }
        }
    }

    pub fn reset_all(&mut self) {
        *self = Self::default();
    }

    pub fn conflicts(&self, ids: &[(&str, &str)]) -> Vec<(String, Vec<String>)> {
        let mut by_binding: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (id, fallback) in ids {
            let binding = self
                .binding_for(id)
                .unwrap_or_else(|| (*fallback).to_owned());
            if binding.trim().is_empty() {
                continue;
            }
            by_binding
                .entry(normalize_binding(&binding))
                .or_default()
                .push((*id).to_owned());
        }
        by_binding
            .into_iter()
            .filter(|(_, commands)| commands.len() > 1)
            .map(|(binding, commands)| (binding, commands))
            .collect()
    }
}

pub fn normalize_binding(binding: &str) -> String {
    binding
        .split_whitespace()
        .filter_map(|step| {
            let parts: Vec<String> = step
                .split('+')
                .map(|part| part.trim().to_ascii_lowercase())
                .filter(|part| !part.is_empty())
                .collect();
            if parts.is_empty() {
                return None;
            }
            let (key, modifiers) = parts.split_last().expect("non-empty binding");
            let mut canonical: Vec<&str> = Vec::new();
            for modifier in modifiers {
                let canonical_modifier = match modifier.as_str() {
                    "ctrl" | "control" => "ctrl",
                    "shift" => "shift",
                    "alt" => "alt",
                    "cmd" | "command" | "super" => "cmd",
                    other => other,
                };
                if !canonical.contains(&canonical_modifier) {
                    canonical.push(canonical_modifier);
                }
            }
            canonical.sort_unstable();
            canonical.push(key);
            Some(canonical.join("+"))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

impl Default for Keybindings {
    fn default() -> Self {
        Self {
            command_palette: "Ctrl+Shift+P".to_owned(),
            project_run: "Ctrl+Shift+R".to_owned(),
            project_test: "Ctrl+Shift+T".to_owned(),
            quick_open: "Ctrl+P".to_owned(),
            find_in_files: "Ctrl+Shift+F".to_owned(),
            search: "Ctrl+F".to_owned(),
            save: "Ctrl+S".to_owned(),
            save_as: "Ctrl+Shift+S".to_owned(),
            markdown_preview: "Ctrl+Shift+V".to_owned(),
            split_editor: "Ctrl+\\".to_owned(),
            open_file: "Ctrl+O".to_owned(),
            new_tab: "Ctrl+N".to_owned(),
            close_tab: "Ctrl+W".to_owned(),
            next_tab: "Ctrl+Tab".to_owned(),
            open_workspace: "Ctrl+Shift+O".to_owned(),
            terminal: "Ctrl+`".to_owned(),
            undo: "Ctrl+Z".to_owned(),
            redo: "Ctrl+Y".to_owned(),
            completion: "Ctrl+Space".to_owned(),
            hover: "Ctrl+K".to_owned(),
            definition: "F12".to_owned(),
            signature_help: "Ctrl+Shift+Space".to_owned(),
            rename_symbol: "F2".to_owned(),
            find_references: "Shift+F12".to_owned(),
            goto_line: "Ctrl+G".to_owned(),
            format_document: "Alt+Shift+F".to_owned(),
            quick_fix: "Ctrl+.".to_owned(),
            toggle_wrap: "Alt+Z".to_owned(),
            toggle_comment: "Ctrl+/".to_owned(),
            custom: BTreeMap::new(),
            scopes: BTreeMap::new(),
        }
    }
}
