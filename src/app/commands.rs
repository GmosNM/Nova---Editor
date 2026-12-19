use super::*;
use super::editing_tools::CaseTransform;
use super::snippets::SnippetTemplate;

#[derive(Default)]
pub(super) struct CommandPalette {
    pub open: bool,
    pub(super) query: String,
    index: usize,
    focus: bool,
}

#[derive(Clone, Copy)]
enum Action {
    OpenFile,
    OpenWorkspace,
    AddWorkspaceFolder,
    QuickOpen,
    FindFiles,
    Find,
    Save,
    SaveAs,
    NewTab,
    Goto,
    Recent,
    Diagnostics,
    Git,
    Run,
    Test,
    Settings,
    Terminal,
    Format,
    OrganizeImports,
    AutoImport,
    QuickFix,
    Rename,
    References,
    Definition,
    DocumentSymbols,
    WorkspaceSymbols,
    DuplicateLine,
    MoveLineUp,
    MoveLineDown,
    ToggleComment,
    Welcome,
    MarkdownPreview,
    SplitEditor,
    AiChat,
    ExpandSelection,
    ShrinkSelection,
    AddNextOccurrence,
    SelectAllOccurrences,
    TransformCase(CaseTransform),
    SortLinesAscending,
    SortLinesDescending,
    DeduplicateLines,
    TrimTrailingWhitespace,
    TrimWhitespace,
    JoinLines,
    SplitLines,
    ConvertIndentToSpaces,
    ConvertIndentToTabs,
    LineEndingLf,
    LineEndingCrLf,
    ToggleBlockComment,
    InsertSnippet(SnippetTemplate),
}

const ACTIONS: &[(&str, Action)] = &[
    ("File: Open file", Action::OpenFile),
    ("Workspace: Open folder", Action::OpenWorkspace),
    ("Workspace: Add folder to workspace", Action::AddWorkspaceFolder),
    ("File: Quick open", Action::QuickOpen),
    ("Search: Find and replace in files", Action::FindFiles),
    ("Search: Find and replace in current file", Action::Find),
    ("File: Save", Action::Save),
    ("File: Save As", Action::SaveAs),
    ("File: New tab", Action::NewTab),
    ("Go to line", Action::Goto),
    ("File: Recent files and workspaces", Action::Recent),
    ("View: Problems (Workspace diagnostics)", Action::Diagnostics),
    ("Git: Status, diff and stage", Action::Git),
    ("Project: Run", Action::Run),
    ("Project: Test", Action::Test),
    ("Editor: Settings", Action::Settings),
    ("Terminal: Toggle", Action::Terminal),
    ("Language: Format document", Action::Format),
    ("Language: Organize imports", Action::OrganizeImports),
    ("Language: Auto import (quick fixes)", Action::AutoImport),
    ("Language: Quick fix", Action::QuickFix),
    ("Language: Rename symbol", Action::Rename),
    ("Language: Find references", Action::References),
    ("Language: Go to definition", Action::Definition),
    ("Language: Document symbols", Action::DocumentSymbols),
    ("Language: Workspace symbols", Action::WorkspaceSymbols),
    ("Editor: Duplicate line", Action::DuplicateLine),
    ("Editor: Move line up", Action::MoveLineUp),
    ("Editor: Move line down", Action::MoveLineDown),
    ("Editor: Toggle comment", Action::ToggleComment),
    ("Help: Welcome and shortcuts", Action::Welcome),
    ("Markdown: Toggle preview", Action::MarkdownPreview),
    ("Editor: Toggle split", Action::SplitEditor),
    ("AI: Toggle chat", Action::AiChat),
    ("Selection: Expand selection", Action::ExpandSelection),
    ("Selection: Shrink selection", Action::ShrinkSelection),
    ("Selection: Add next occurrence", Action::AddNextOccurrence),
    ("Selection: Select all occurrences", Action::SelectAllOccurrences),
    ("Lines: Sort ascending", Action::SortLinesAscending),
    ("Lines: Sort descending", Action::SortLinesDescending),
    ("Lines: Remove duplicate lines", Action::DeduplicateLines),
    ("Lines: Trim trailing whitespace", Action::TrimTrailingWhitespace),
    ("Lines: Trim leading and trailing whitespace", Action::TrimWhitespace),
    ("Lines: Join lines", Action::JoinLines),
    ("Lines: Split lines at commas or semicolons", Action::SplitLines),
    ("Indentation: Convert to spaces", Action::ConvertIndentToSpaces),
    ("Indentation: Convert to tabs", Action::ConvertIndentToTabs),
    ("Line endings: Convert to LF", Action::LineEndingLf),
    ("Line endings: Convert to CRLF", Action::LineEndingCrLf),
    ("Editor: Toggle block comment", Action::ToggleBlockComment),
    ("Editor: Toggle block comment", Action::ToggleBlockComment),
];

fn palette_actions() -> Vec<(&'static str, Action)> {
    let mut actions: Vec<_> = ACTIONS.to_vec();
    actions.extend(
        CaseTransform::ALL
            .iter()
            .map(|(label, kind)| (*label, Action::TransformCase(*kind))),
    );
    actions.extend(
        SnippetTemplate::ALL
            .iter()
            .map(|template| (template.label(), Action::InsertSnippet(*template))),
    );
    actions
}

fn project_command(root: &Path, test: bool) -> Result<&'static str, String> {
    if root.join("Cargo.toml").is_file() {
        return Ok(if test { "cargo test" } else { "cargo run" });
    }
    let package = root.join("package.json");
    if package.is_file() {
        let contents = fs::read_to_string(&package)
            .map_err(|error| format!("Cannot read package.json: {error}"))?;
        let package: serde_json::Value = serde_json::from_str(&contents)
            .map_err(|error| format!("Invalid package.json: {error}"))?;
        let script = if test { "test" } else { "start" };
        if package
            .get("scripts")
            .and_then(|scripts| scripts.get(script))
            .and_then(|value| value.as_str())
            .is_some()
        {
            return Ok(if test {
                "npm run test"
            } else {
                "npm run start"
            });
        }
        return Err(format!("package.json has no {script} script"));
    }
    for entry in ["main.py", "app.py", "__main__.py"] {
        if root.join(entry).is_file() {
            return Ok(match (test, entry) {
                (true, _) => "python -m unittest discover",
                (false, "main.py") => "python main.py",
                (false, "app.py") => "python app.py",
                (false, _) => "python __main__.py",
            });
        }
    }
    if test && root.join("pyproject.toml").is_file() {
        return Ok("python -m unittest discover");
    }
    Err("No Cargo.toml, package.json or main.py in the workspace root".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_commands_require_recognized_roots_and_scripts() {
        let root = env::temp_dir().join(format!(
            "nova-project-{}-{}",
            std::process::id(),
            NEXT_ATOMIC_SAVE_ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        assert!(project_command(&root, false).is_err());
        fs::write(
            root.join("package.json"),
            r#"{"scripts":{"test":"echo ok"}}"#,
        )
        .unwrap();
        assert!(
            project_command(&root, false)
                .unwrap_err()
                .contains("no start")
        );
        assert_eq!(project_command(&root, true).unwrap(), "npm run test");
        fs::write(root.join("Cargo.toml"), "").unwrap();
        assert_eq!(project_command(&root, false).unwrap(), "cargo run");
        assert_eq!(project_command(&root, true).unwrap(), "cargo test");
        fs::remove_file(root.join("Cargo.toml")).unwrap();
        fs::remove_file(root.join("package.json")).unwrap();
        fs::write(root.join("main.py"), "").unwrap();
        assert_eq!(project_command(&root, false).unwrap(), "python main.py");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn palette_selects_filtered_command_with_enter() {
        let mut editor = EditorApp::new(None, "text".into(), String::new());
        editor.open_command_palette();
        editor.commands.query = "Workspace diagnostics".into();
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |_| {
            editor.show_command_palette(&ctx);
        });
        output.textures_delta.clear();
        let input = egui::RawInput {
            events: vec![Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::default(),
            }],
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |_| editor.show_command_palette(&ctx));
        output.textures_delta.clear();
        assert!(editor.diagnostics_open);
        assert!(!editor.commands.open);
        assert_eq!(editor.lines, ["text"]);
    }
}

impl EditorApp {
    pub(super) fn open_command_palette(&mut self) {
        self.commands.open = true;
        self.commands.query.clear();
        self.commands.index = 0;
        self.commands.focus = true;
        self.lsp.close_completion();
    }

    pub(super) fn run_project(&mut self, test: bool) {
        let python_file = (!test)
            .then(|| self.file.clone())
            .flatten()
            .filter(|path| path.extension().is_some_and(|ext| ext == "py"));
        if python_file.is_some() && self.modified && !self.save_file() {
            return;
        }
        let result = (|| {
            let root = self
                .workspace
                .root()
                .ok_or("Open a workspace folder first")?
                .to_path_buf();
            let command = match python_file.as_ref().and_then(|file| {
                let root = fs::canonicalize(&root).unwrap_or_else(|_| root.clone());
                file.strip_prefix(&root).ok().map(Path::to_path_buf)
            }) {
                Some(relative) => format!("python \"{}\"", relative.display()),
                None => project_command(&root, test)?.to_owned(),
            };
            self.terminal.run_in_new_session(&root, &command)?;
            Ok::<_, String>(command)
        })();
        self.status = match result {
            Ok(command) => {
                format!("Running {command} in terminal; unsaved editor changes are not included")
            }
            Err(error) => format!("Project command: {error}"),
        };
    }

    pub(super) fn show_command_palette(&mut self, ctx: &egui::Context) {
        let mut candidates: Vec<_> = palette_actions()
            .into_iter()
            .filter_map(|(label, action)| {
                fuzzy_match_score(&self.commands.query, label).map(|score| (score, label, action))
            })
            .collect();
        candidates.sort_by(|left, right| right.0.cmp(&left.0).then(left.1.cmp(right.1)));
        self.commands.index = self.commands.index.min(candidates.len().saturating_sub(1));
        let mut visible = self.commands.open;
        let mut selected = None;
        egui::Window::new("Command palette")
            .open(&mut visible)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.commands.query)
                        .hint_text("Type a command")
                        .desired_width(460.0),
                );
                add_text_edit_context_menu(&response, ctx, &self.commands.query);
                if self.commands.focus {
                    response.request_focus();
                    self.commands.focus = false;
                }
                egui::ScrollArea::vertical()
                    .max_height(320.0)
                    .show(ui, |ui| {
                        for (index, (_, label, action)) in candidates.iter().enumerate() {
                            let shortcut = match action {
                                Action::OpenFile => Some(self.config.keys.open_file.as_str()),
                                Action::OpenWorkspace => Some(self.config.keys.open_workspace.as_str()),
                                Action::QuickOpen => Some(self.config.keys.quick_open.as_str()),
                                Action::FindFiles => Some(self.config.keys.find_in_files.as_str()),
                                Action::Find => Some(self.config.keys.search.as_str()),
                                Action::Save => Some(self.config.keys.save.as_str()),
                                Action::SaveAs => Some(self.config.keys.save_as.as_str()),
                                Action::MarkdownPreview => Some(self.config.keys.markdown_preview.as_str()),
                                Action::SplitEditor => Some(self.config.keys.split_editor.as_str()),
                                Action::NewTab => Some(self.config.keys.new_tab.as_str()),
                                Action::Goto => Some(self.config.keys.goto_line.as_str()),
                                Action::Run => Some(self.config.keys.project_run.as_str()),
                                Action::Test => Some(self.config.keys.project_test.as_str()),
                                Action::Terminal => Some(self.config.keys.terminal.as_str()),
                                Action::Format => Some(self.config.keys.format_document.as_str()),
                                Action::QuickFix => Some(self.config.keys.quick_fix.as_str()),
                                Action::Rename => Some(self.config.keys.rename_symbol.as_str()),
                                Action::References => Some(self.config.keys.find_references.as_str()),
                                Action::Definition => Some(self.config.keys.definition.as_str()),
                                Action::ToggleComment => Some(self.config.keys.toggle_comment.as_str()),
                                Action::ExpandSelection => Some("Shift+Alt+Right"),
                                Action::ShrinkSelection => Some("Shift+Alt+Left"),
                                Action::AddNextOccurrence => Some("Ctrl+D"),
                                Action::SelectAllOccurrences => Some("Ctrl+Shift+L"),
                                Action::ToggleBlockComment => Some("Shift+Alt+A"),
                                _ => None,
                            };
                            let display = shortcut.map_or_else(
                                || (*label).to_owned(),
                                |shortcut| format!("{label}    {shortcut}"),
                            );
                            if ui
                                .selectable_label(index == self.commands.index, display)
                                .clicked()
                            {
                                selected = Some(*action);
                            }
                        }
                    });
            });
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        } else if ctx.input(|input| input.key_pressed(Key::ArrowDown)) && !candidates.is_empty() {
            self.commands.index = (self.commands.index + 1) % candidates.len();
        } else if ctx.input(|input| input.key_pressed(Key::ArrowUp)) && !candidates.is_empty() {
            self.commands.index = (self.commands.index + candidates.len() - 1) % candidates.len();
        } else if ctx.input(|input| input.key_pressed(Key::Enter)) {
            selected = candidates.get(self.commands.index).map(|item| item.2);
        }
        self.commands.open = visible && selected.is_none();
        if let Some(action) = selected {
            match action {
                Action::OpenFile => self.open_file(),
                Action::OpenWorkspace => self.open_workspace(),
                Action::AddWorkspaceFolder => self.add_workspace_folder(),
                Action::QuickOpen => self.open_quick_open(),
                Action::FindFiles => self.open_find_files(),
                Action::Find => self.open_search(),
                Action::Save => {
                    self.save_file();
                }
                Action::SaveAs => {
                    self.save_as();
                }
                Action::NewTab => self.new_tab(),
                Action::Goto => {
                    self.goto_line.clear();
                    self.goto_focus = true;
                    self.goto_open = true;
                }
                Action::Recent => self.recent_open = true,
                Action::Diagnostics => self.diagnostics_open = true,
                Action::Git => self.open_git_panel(ctx),
                Action::Run => self.run_project(false),
                Action::Test => self.run_project(true),
                Action::Settings => {
                    self.settings_draft = self.base_config.clone();
                    self.workspace_settings_draft = self.workspace_settings.clone();
                    self.settings_open = true;
                }
                Action::Terminal => self.toggle_terminal(),
                Action::Format => self.request_editor_action(true),
                Action::OrganizeImports => self.request_organize_imports(),
                Action::AutoImport | Action::QuickFix => self.request_editor_action(false),
                Action::Rename => self.open_rename(),
                Action::References => {
                    if self.lsp.request_references(self.lsp_cursor_position()) {
                        self.status = "Finding references...".into();
                    } else {
                        self.status = "Find references requires an active language server".into();
                    }
                }
                Action::Definition => {
                    if !self.lsp.request_definition(self.lsp_cursor_position()) {
                        self.status = "Go to definition requires an active language server".into();
                    }
                }
                Action::DocumentSymbols => self.open_document_symbols(),
                Action::WorkspaceSymbols => self.open_workspace_symbols(),
                Action::DuplicateLine => self.duplicate_lines(true),
                Action::MoveLineUp => self.move_selected_lines(-1),
                Action::MoveLineDown => self.move_selected_lines(1),
                Action::ToggleComment => self.toggle_comment(),
                Action::Welcome => self.welcome_open = true,
                Action::MarkdownPreview => self.toggle_markdown_preview(),
                Action::SplitEditor => self.toggle_split_editor(),
                Action::AiChat => self.toggle_ai_chat(),
                Action::ExpandSelection => self.expand_selection(),
                Action::ShrinkSelection => self.shrink_selection(),
                Action::AddNextOccurrence => self.add_next_occurrence(),
                Action::SelectAllOccurrences => self.select_all_occurrences(),
                Action::TransformCase(kind) => self.transform_case(kind),
                Action::SortLinesAscending => self.sort_selected_lines(false),
                Action::SortLinesDescending => self.sort_selected_lines(true),
                Action::DeduplicateLines => self.deduplicate_selected_lines(),
                Action::TrimTrailingWhitespace => self.trim_selected_lines(false),
                Action::TrimWhitespace => self.trim_selected_lines(true),
                Action::JoinLines => self.join_selected_lines(),
                Action::SplitLines => self.split_selected_lines(),
                Action::ConvertIndentToSpaces => self.convert_indentation(false),
                Action::ConvertIndentToTabs => self.convert_indentation(true),
                Action::LineEndingLf => self.set_line_ending(LineEnding::Lf),
                Action::LineEndingCrLf => self.set_line_ending(LineEnding::CrLf),
                Action::ToggleBlockComment => self.toggle_block_comment(),
                Action::InsertSnippet(template) => {
                    self.insert_snippet_template(template);
                    self.editor_focus_pending = true;
                }
            }
        }
    }
}
