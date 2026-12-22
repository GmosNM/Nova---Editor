use super::*;
use super::commands::command_definitions;

pub(super) fn validate_settings_draft(
    config: &EditorConfig,
    workspace: &settings::WorkspaceSettings,
) -> Option<&'static str> {
    let valid_binding = |id: &str| {
        config
            .keys
            .binding_for(id)
            .is_none_or(|binding| {
                let trimmed = binding.trim();
                trimmed.is_empty() || valid_shortcut(trimmed)
            })
    };
    let valid = command_definitions()
        .into_iter()
        .all(|definition| valid_binding(definition.id))
        && config.keys.custom.iter().all(|(id, binding)| {
            let trimmed = binding.trim();
            trimmed.is_empty() || valid_shortcut(trimmed) || valid_binding(id)
        });
    let rulers_valid = config.rulers.trim().is_empty()
        || config
            .rulers
            .split(|ch: char| matches!(ch, ',' | ' ' | ';'))
            .filter(|part| !part.trim().is_empty())
            .all(|part| {
                part.trim()
                    .parse::<usize>()
                    .is_ok_and(|column| column > 0 && column <= 2000)
            });
    let overrides = &config.theme_overrides;
    let colors_valid = [
        &overrides.background,
        &overrides.foreground,
        &overrides.accent,
        &overrides.selection,
        &overrides.gutter,
        &overrides.comment,
        &overrides.keyword,
        &overrides.string,
        &overrides.number,
        &overrides.function,
        &overrides.error,
        &overrides.warning,
    ]
    .into_iter()
    .all(|value| {
        value
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .is_none_or(|text| settings::parse_hex_color(text).is_some())
    });
    let font_sizes_valid = config
        .language_font_sizes
        .values()
        .all(|size| (6.0..=96.0).contains(size));
    let server_settings_valid = |text: &str| {
        let trimmed = text.trim();
        trimmed.is_empty()
            || serde_json::from_str::<std::collections::BTreeMap<String, serde_json::Value>>(trimmed)
                .is_ok()
    };
    let workspace_server_valid = workspace
        .lsp_server_settings
        .as_deref()
        .is_none_or(server_settings_valid);
    let language_keys_valid = config.language_settings.keys().all(|key| {
        settings::normalize_language_key(key).as_deref() == Some(key.as_str())
    }) && config
        .language_font_sizes
        .keys()
        .all(|key| settings::normalize_language_key(key).as_deref() == Some(key.as_str()));
    let language_settings_valid = config.language_settings.values().all(|language| {
        if let Some(size) = language.tab_size
            && !(1..=16).contains(&size)
        {
            return false;
        }
        if let Some(rulers) = &language.rulers {
            for part in rulers.split(|ch: char| matches!(ch, ',' | ' ' | ';')) {
                let part = part.trim();
                if part.is_empty() {
                    continue;
                }
                if part
                    .parse::<usize>()
                    .ok()
                    .filter(|column| (1..=2000).contains(column))
                    .is_none()
                {
                    return false;
                }
            }
        }
        if let Some(formatter) = &language.formatter {
            let trimmed = formatter.trim();
            if trimmed.len() > 120
                || trimmed.chars().any(|ch| ch.is_control() || ch.is_whitespace())
            {
                return false;
            }
        }
        true
    });
    if !valid {
        Some("Invalid shortcut in settings")
    } else if !rulers_valid {
        Some("Rulers must be comma-separated column numbers (1-2000)")
    } else if !colors_valid {
        Some("Invalid theme color override (use #RRGGBB)")
    } else if !font_sizes_valid {
        Some("Language font size must be between 6 and 96")
    } else if !language_keys_valid {
        Some("Invalid language key (use extension names like py, rs, * or _)")
    } else if !language_settings_valid {
        Some("Invalid per-language editor settings (check tab size, rulers, and formatter)")
    } else if !server_settings_valid(&config.lsp.server_settings) {
        Some("Invalid language server settings JSON")
    } else if !workspace_server_valid {
        Some("Invalid workspace language server settings JSON")
    } else if config
        .terminal
        .profiles
        .iter()
        .any(|profile| profile.id.trim().is_empty())
    {
        Some("Terminal profiles need an id")
    } else if config.terminal.validate_profiles().is_err() {
        let terminal = &config.terminal;
        let duplicate_id = terminal.profiles.iter().enumerate().any(|(index, profile)| {
            terminal.profiles[..index].iter().any(|existing| {
                existing
                    .id
                    .trim()
                    .eq_ignore_ascii_case(profile.id.trim())
            })
        });
        if duplicate_id {
            Some("Terminal profile ids must be unique")
        } else if terminal
            .profiles
            .iter()
            .any(|profile| profile.name.trim().is_empty())
        {
            Some("Terminal profiles need a name")
        } else if !terminal.scrollback_range_valid() {
            Some("Terminal scrollback must be between 500 and 200000 lines")
        } else if !terminal.font_size_range_valid() {
            Some("Terminal font size must be between 6 and 48")
        } else {
            Some("Default terminal profile not found")
        }
    } else if !config.ui.ui_scale.is_finite() || !(0.75..=2.0).contains(&config.ui.ui_scale) {
        Some("Interface scale must be between 75% and 200%")
    } else if {
        let locale = config.ui.locale.trim();
        locale.is_empty()
            || locale.len() > 32
            || !locale
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_'))
    } {
        Some("Interface language must be a locale code such as en, es, fr, de, pt-BR or ar")
    } else if !(16..=65_536).contains(&config.diagnostics.log_max_kb) {
        Some("Log rotation size must be between 16 and 65536 KB")
    } else if !(1..=50).contains(&config.diagnostics.log_keep_files) {
        Some("Log files kept must be between 1 and 50")
    } else if !config.diagnostics.upload_endpoint.trim().is_empty()
        && crate::platform::updater::validate_https_url(&config.diagnostics.upload_endpoint).is_err()
    {
        Some("Crash upload endpoint must be an https:// URL without whitespace")
    } else if !config.updates.manifest_url.trim().is_empty()
        && crate::platform::updater::validate_https_url(&config.updates.manifest_url).is_err()
    {
        Some("Update manifest URL must be an https:// URL without whitespace")
    } else if config.updates.trusted_public_keys.iter().any(|key| {
        let key = key.trim();
        key.len() != 64 || !key.bytes().all(|byte| byte.is_ascii_hexdigit())
    }) {
        Some("Each trusted update signing key must be 64 hex characters")
    } else {
        None
    }
}

fn diagnostic_bucket(severity: u32) -> usize {
    (severity.clamp(1, 4) - 1) as usize
}

fn diagnostic_severity_label(severity: u32) -> &'static str {
    match severity.clamp(1, 4) {
        1 => "Error",
        2 => "Warning",
        3 => "Info",
        _ => "Hint",
    }
}

fn settings_page_meta(tab: usize) -> (String, String) {
    let (key, subtitle) = match tab {
        0 => ("settings.section.general", "settings.subtitle.general"),
        1 => ("settings.section.appearance", "settings.subtitle.appearance"),
        2 => ("settings.section.typography", "settings.subtitle.typography"),
        3 => ("settings.section.keys", "settings.subtitle.keys"),
        4 => ("settings.section.ai", "settings.subtitle.ai"),
        5 => ("settings.section.language_servers", "settings.subtitle.language_servers"),
        6 => ("settings.section.workspace", "settings.subtitle.workspace"),
        7 => ("settings.section.terminal", "settings.subtitle.terminal"),
        8 => ("settings.section.files_safety", "settings.subtitle.files_safety"),
        9 => ("settings.section.ui_icons", "settings.subtitle.ui_icons"),
        10 => ("settings.section.languages", "settings.subtitle.languages"),
        11 => ("settings.accessibility.title", "settings.subtitle.accessibility"),
        12 => ("settings.release.title", "settings.subtitle.release"),
        _ => ("settings.title", "settings.subtitle.general"),
    };
    (crate::i18n::t(key), crate::i18n::t(subtitle))
}

const SETTINGS_SECTION_KEYS: [&str; 13] = [
    "settings.section.general",
    "settings.section.appearance",
    "settings.section.typography",
    "settings.section.keys",
    "settings.section.ai",
    "settings.section.language_servers",
    "settings.section.workspace",
    "settings.section.terminal",
    "settings.section.files_safety",
    "settings.section.ui_icons",
    "settings.section.languages",
    "settings.section.accessibility",
    "settings.section.release",
];

fn apply_palette_visuals(ctx: &egui::Context, theme: ThemeChoice, palette: Palette) {
    let mut visuals = match theme {
        ThemeChoice::Dark | ThemeChoice::HighContrast => egui::Visuals::dark(),
        ThemeChoice::Light => egui::Visuals::light(),
    };
    if theme == ThemeChoice::HighContrast {
        visuals.window_stroke = egui::Stroke::new(1.5, palette.border);
        visuals.selection.bg_fill = palette.selection;
        visuals.selection.stroke = egui::Stroke::new(1.0, palette.text);
    }
    visuals.panel_fill = palette.panel;
    visuals.window_fill = palette.panel;
    visuals.extreme_bg_color = palette.bg;
    visuals.widgets.noninteractive.bg_fill = palette.panel;
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, palette.border);
    visuals.widgets.inactive.bg_fill = palette.surface;
    visuals.widgets.hovered.bg_fill = palette.surface.gamma_multiply(1.12);
    visuals.widgets.active.bg_fill = palette.surface.gamma_multiply(0.9);
    visuals.widgets.inactive.weak_bg_fill = palette.surface;
    visuals.widgets.hovered.weak_bg_fill = palette.surface.gamma_multiply(1.12);
    visuals.widgets.active.weak_bg_fill = palette.surface.gamma_multiply(0.9);
    for widget in [
        &mut visuals.widgets.noninteractive,
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.corner_radius = egui::CornerRadius::same(6);
        widget.bg_stroke = egui::Stroke::new(1.0, palette.border);
    }
    // Keyboard focus uses the active visuals in egui, so make the focused
    // stroke a clearly visible accent ring instead of a hairline border.
    visuals.widgets.active.bg_stroke = egui::Stroke::new(2.0, palette.accent);
    visuals.widgets.open.bg_stroke = egui::Stroke::new(2.0, palette.accent);
    visuals.selection.stroke = egui::Stroke::new(1.0, palette.text);
    ctx.set_visuals(visuals);
}

fn settings_heading(ui: &mut egui::Ui, text: &str, palette: &Palette) {
    ui.add_space(4.0);
    ui.label(
        RichText::new(text)
            .strong()
            .size(13.5)
            .color(palette.text),
    );
}

pub(super) fn language_display_name(language: &str) -> String {
    match language {
        "bash" => "Shell (bash)".to_owned(),
        "csharp" => "C#".to_owned(),
        "cpp" => "C++".to_owned(),
        "css" => "CSS".to_owned(),
        "html" => "HTML".to_owned(),
        "javascript" => "JavaScript".to_owned(),
        "json" => "JSON".to_owned(),
        "php" => "PHP".to_owned(),
        "sql" => "SQL".to_owned(),
        "toml" => "TOML".to_owned(),
        "tsx" => "TypeScript React".to_owned(),
        "typescript" => "TypeScript".to_owned(),
        "yaml" => "YAML".to_owned(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => {
                    first.to_uppercase().collect::<String>() + chars.as_str()
                }
                None => String::new(),
            }
        }
    }
}

fn sentence_case(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

fn lsp_tip(ui: &mut egui::Ui, text: &str, palette: &Palette) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(10.0, 16.0), Sense::hover());
        ui.painter().circle_filled(
            Pos2::new(rect.center().x, rect.center().y),
            2.0,
            palette.accent,
        );
        ui.add(
            egui::Label::new(RichText::new(text).size(11.5).color(palette.muted)).wrap(),
        );
    });
}

impl EditorApp {
    pub(super) fn show_welcome(&mut self, ctx: &egui::Context) {
        self.ensure_logo_texture(ctx);
        let logo = self.logo_texture.as_ref().map(egui::TextureHandle::id);
        let mut done = false;
        egui::Window::new("Welcome to Nova")
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                if let Some(texture_id) = logo {
                    ui.vertical_centered(|ui| {
                        let (rect, _) = ui.allocate_exact_size(
                            egui::Vec2::splat(64.0),
                            egui::Sense::hover(),
                        );
                        crate::branding::paint_logo(ui.painter(), Some(texture_id), rect);
                    });
                    ui.add_space(4.0);
                }
                ui.label("Open a folder to browse and search your project.");
                ui.label(format!("Command palette: {}", self.config.keys.command_palette));
                ui.label(format!("Open file: {}     Open folder: {}", self.config.keys.open_file, self.config.keys.open_workspace));
                ui.label(format!("Save: {}     Save As: {}", self.config.keys.save, self.config.keys.save_as));
                ui.label(format!("Find in files: {}     Settings: use the command palette", self.config.keys.find_in_files));
                ui.separator();
                ui.label("Vim mode is on by default: press i to type, Esc to return to normal mode.");
                ui.label("For direct typing, turn off Vim editing mode in Settings.");
                ui.label("Choose Help: Welcome and shortcuts in the command palette to see this again.");
                ui.label("F6 switches focus between the editor and Explorer; Tab moves between controls.");
                done = ui.button("Get started").clicked();
            });
        if done || ctx.input(|input| input.key_pressed(Key::Escape)) {
            self.welcome_open = false;
            self.config.onboarding_complete = true;
            self.base_config.onboarding_complete = true;
            if let Some(directory) = self.config_dir.as_deref() {
                if let Err(error) = save_editor_config(directory, &self.base_config) {
                    self.status = format!("Could not save welcome preference: {error}");
                }
            } else {
                self.status =
                    "Could not save welcome preference: settings directory unavailable".into();
            }
        }
    }

    pub(super) fn show_search_bar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let mut options_changed = false;
        ui.horizontal(|ui| {
            ui.label(RichText::new("FIND").strong().color(self.palette.muted));
            let response = ui.add(
                egui::TextEdit::singleline(&mut self.search.query)
                    .hint_text("Search this file")
                    .desired_width(260.0),
            );
            add_text_edit_context_menu(&response, ctx, &self.search.query);
            let request_search_focus = self.search.focus_pending;
            if request_search_focus {
                response.request_focus();
                self.search.focus_pending = false;
            }
            self.search.input_focused = response.has_focus() || request_search_focus;

            if response.changed() {
                self.set_search_query(self.search.query.clone());
            }
            if (response.has_focus() || response.lost_focus())
                && ctx.input(|input| input.key_pressed(Key::Enter))
            {
                let backwards = ctx.input(|input| input.modifiers.shift);
                self.navigate_search(backwards);
                response.request_focus();
                self.search.input_focused = true;
            }
            if ui
                .add(egui::Button::new("↑").sense(egui::Sense::click()))
                .clicked()
            {
                self.navigate_search(true);
                response.request_focus();
                self.search.input_focused = true;
            }
            if ui
                .add(egui::Button::new("↓").sense(egui::Sense::click()))
                .clicked()
            {
                self.navigate_search(false);
                response.request_focus();
                self.search.input_focused = true;
            }
            let match_count = self.search.matches.len();
            let count_text = match self.search.current {
                Some(index) => format!("{} of {match_count}", index + 1),
                None if match_count == 0 && !self.search.query.is_empty() => {
                    "No matches".to_owned()
                }
                None => format!("{match_count} matches"),
            };
            ui.label(RichText::new(count_text).small().color(self.palette.muted));
            if ui
                .add(
                    egui::Button::selectable(
                        self.search.case_sensitive,
                        RichText::new("Aa").strong(),
                    )
                    .sense(egui::Sense::click()),
                )
                .on_hover_text("Match case")
                .clicked()
            {
                self.search.case_sensitive = !self.search.case_sensitive;
                options_changed = true;
            }
            if ui
                .add(
                    egui::Button::selectable(
                        self.search.whole_word,
                        RichText::new("ab").strong(),
                    )
                    .sense(egui::Sense::click()),
                )
                .on_hover_text("Match whole word")
                .clicked()
            {
                self.search.whole_word = !self.search.whole_word;
                options_changed = true;
            }
            if ui
                .add(
                    egui::Button::selectable(self.search.regex, RichText::new(".*").strong())
                        .sense(egui::Sense::click()),
                )
                .on_hover_text("Use regular expression")
                .clicked()
            {
                self.search.regex = !self.search.regex;
                options_changed = true;
            }
            if ui
                .add(egui::Button::new("×").sense(egui::Sense::click()))
                .on_hover_text("Close search (Esc)")
                .clicked()
            {
                self.close_search();
            }
        });
        if options_changed {
            self.refresh_search_options();
        }
        ui.horizontal(|ui| {
            ui.label("REPLACE");
            let replacement = ui.add(
                egui::TextEdit::singleline(&mut self.replace_text)
                    .hint_text("Replace with")
                    .desired_width(260.0),
            );
            add_text_edit_context_menu(&replacement, ctx, &self.replace_text);
            self.search.input_focused |= replacement.has_focus();
            if ui
                .add(egui::Button::new("Replace").sense(egui::Sense::click()))
                .clicked()
            {
                self.replace_matches(false);
            }
            if ui
                .add(egui::Button::new("Replace all").sense(egui::Sense::click()))
                .clicked()
            {
                self.replace_matches(true);
            }
        });
        if self.search.open
            && self.search.input_focused
            && ctx.input(|input| input.key_pressed(Key::Escape))
        {
            self.close_search();
        }
    }

    pub(super) fn replace_matches(&mut self, all: bool) {
        let matches = if all {
            self.search.matches.clone()
        } else {
            self.search
                .current
                .and_then(|index| self.search.matches.get(index))
                .copied()
                .into_iter()
                .collect()
        };
        if matches.is_empty() {
            self.status = "No match to replace".to_owned();
            return;
        }
        self.undo_group_active = false;
        self.record_undo();
        let replacement = self.replace_text.clone();
        for found in matches.iter().rev() {
            self.replace_lsp_range(found.start, found.end, &replacement);
        }
        self.undo_group_active = false;
        self.changed();
        self.status = format!("Replaced {} match(es)", matches.len());
    }

    pub(super) fn show_goto(&mut self, ctx: &egui::Context) {
        let mut visible = self.goto_open;
        let mut go = false;
        egui::Window::new("Go to Line")
            .open(&mut visible)
            .collapsible(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                let response = ui
                    .add(egui::TextEdit::singleline(&mut self.goto_line).hint_text("Line number"));
                add_text_edit_context_menu(&response, ctx, &self.goto_line);
                if self.goto_focus {
                    response.request_focus();
                    self.goto_focus = false;
                }
                go = ui.button("Go").clicked()
                    || (response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)));
            });
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        }
        if go {
            match self.goto_line.trim().parse::<usize>() {
                Ok(line) if line > 0 && line <= self.lines.len() => {
                    self.row = line - 1;
                    self.col = 0;
                    self.scroll_row = self.row;
                    self.display_scroll_row = self.row as f32;
                    self.wheel_scroll_remainder = 0.0;
                    self.scroll_col = 0;
                    self.selection_anchor = None;
                    self.status = format!("Line {line}");
                    visible = false;
                }
                _ => self.status = format!("Enter a line from 1 to {}", self.lines.len()),
            }
        }
        self.goto_open = visible;
        if !visible {
            self.editor_focus_pending = true;
        }
    }

    pub(super) fn show_open_folder(&mut self, ctx: &egui::Context) {
        let mut visible = self.open_folder_open;
        let mut open = false;
        let mut browse = false;
        egui::Window::new("Open Folder")
            .open(&mut visible)
            .collapsible(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label("Type or paste a folder path:");
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.open_folder_path)
                        .desired_width(460.0)
                        .hint_text(r"C:\Users\you\project"),
                );
                add_text_edit_context_menu(&response, ctx, &self.open_folder_path);
                if self.open_folder_focus {
                    response.request_focus();
                    self.open_folder_focus = false;
                }
                let entered =
                    response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
                ui.horizontal(|ui| {
                    open = ui.button("Open").clicked() || entered;
                    browse = ui.button("Browse…").clicked();
                });
            });
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        }
        if browse {
            visible = false;
            self.browse_workspace();
        } else if open {
            let text = self.open_folder_path.trim().trim_matches('"');
            let path = PathBuf::from(text);
            if text.is_empty() {
                self.status = "Enter a folder path".to_string();
            } else if path.is_dir() {
                visible = false;
                self.open_workspace_path(path);
            } else {
                self.status = format!("Not a folder: {text}");
            }
        }
        self.open_folder_open = visible;
        if !visible {
            self.editor_focus_pending = true;
        }
    }

    pub(super) fn show_recent(&mut self, ctx: &egui::Context) {
        let mut visible = self.recent_open;
        let mut selected_file = None;
        let mut selected_workspace = None;
        let mut toggle_pin = None;
        let mut open_workspace_file_dialog = false;
        let ordered = self.ordered_recent_workspaces();
        egui::Window::new("Recent")
            .open(&mut visible)
            .default_size([560.0, 360.0])
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.strong("Files");
                    if self.recent_files.is_empty() {
                        ui.label("No recent files");
                    }
                    for path in &self.recent_files {
                        if ui.button(path.display().to_string()).clicked() {
                            selected_file = Some(path.clone());
                        }
                    }
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.strong("Workspaces");
                        if ui.small_button("Open .nova-workspace...").clicked() {
                            open_workspace_file_dialog = true;
                        }
                    });
                    if ordered.is_empty() {
                        ui.label("No recent workspaces");
                    }
                    for path in &ordered {
                        let pinned = self.workspace_state.pinned_workspaces.iter().any(|item| {
                            item == path
                                || fs::canonicalize(item).ok() == fs::canonicalize(path).ok()
                        });
                        ui.horizontal(|ui| {
                            if ui
                                .selectable_label(
                                    false,
                                    format!(
                                        "{} {}",
                                        if pinned { "★" } else { " " },
                                        path.display()
                                    ),
                                )
                                .clicked()
                            {
                                selected_workspace = Some(path.clone());
                            }
                            if ui
                                .small_button(if pinned { "Unpin" } else { "Pin" })
                                .clicked()
                            {
                                toggle_pin = Some(path.clone());
                            }
                        });
                    }
                });
            });
        if let Some(path) = toggle_pin {
            self.toggle_workspace_pin(&path);
        }
        if open_workspace_file_dialog {
            visible = false;
            self.open_workspace_file_dialog();
        }
        if let Some(path) = selected_file {
            self.open_path(path);
            visible = false;
        }
        if let Some(path) = selected_workspace {
            self.open_workspace_path(path);
            visible = false;
        }
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        }
        self.recent_open = visible;
    }

    pub(super) fn show_diagnostics(&mut self, ctx: &egui::Context) {
        let palette = self.palette;
        let mut visible = self.diagnostics_open;
        let mut selected: Option<(PathBuf, u32, u32)> = None;
        let roots = self.workspace.roots().to_vec();
        let active = self
            .file
            .as_ref()
            .map(|path| fs::canonicalize(path).unwrap_or_else(|_| path.clone()));
        let mut filters = self.problems_filters;
        let mut workspace_scope = self.problems_workspace_scope;
        let mut show_ignored = self.lsp_tools.show_ignored_diagnostics;
        let mut source_filter = self.lsp_tools.diagnostic_source_filter.clone();
        let mut text_filter = self.lsp_tools.diagnostic_text_filter.clone();
        let mut inline_severity = self.lsp_tools.inline_severity;
        let mut clear_clicked = false;
        let mut copy_request: Option<String> = None;
        let mut ignore_action: Option<(String, lsp_state::IgnoreScope, bool)> = None;
        let mut quick_fix_request: Option<(PathBuf, u32, u32)> = None;
        let mut all = self.lsp.diagnostics_in_roots(&roots);
        if let Some(active_path) = active.as_ref() {
            all.retain(|(path, _)| path != active_path);
            all.extend(
                self.lsp
                    .diagnostics_for_path(active_path)
                    .into_iter()
                    .map(|diagnostic| (active_path.clone(), diagnostic)),
            );
            all.sort_by(|left, right| {
                left.0
                    .cmp(&right.0)
                    .then(left.1.line.cmp(&right.1.line))
                    .then(left.1.start.cmp(&right.1.start))
                    .then(left.1.severity.cmp(&right.1.severity))
            });
        }
        egui::Window::new("Problems")
            .open(&mut visible)
            .default_size([860.0, 460.0])
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Scope");
                    ui.selectable_value(&mut workspace_scope, false, "Active file");
                    ui.selectable_value(&mut workspace_scope, true, "All workspace folders");
                    ui.separator();
                    ui.checkbox(&mut show_ignored, "Show ignored");
                    if ui.button("Clear workspace diagnostics").clicked() {
                        clear_clicked = true;
                    }
                });
                let source_needle = source_filter.trim().to_ascii_lowercase();
                let text_needle = text_filter.trim().to_ascii_lowercase();
                let passes = |diagnostic: &Diagnostic| {
                    if !source_needle.is_empty()
                        && !diagnostic
                            .source()
                            .is_some_and(|value| value.to_ascii_lowercase().contains(&source_needle))
                    {
                        return false;
                    }
                    if !text_needle.is_empty() {
                        let code = diagnostic.code().unwrap_or_default().to_ascii_lowercase();
                        let haystack = format!(
                            "{} {} {}",
                            diagnostic.message.to_ascii_lowercase(),
                            code,
                            diagnostic.source().unwrap_or_default().to_ascii_lowercase()
                        );
                        if !haystack.contains(&text_needle) {
                            return false;
                        }
                    }
                    true
                };
                let scoped: Vec<&(PathBuf, Diagnostic)> = all
                    .iter()
                    .filter(|(path, _)| {
                        workspace_scope || active.as_deref().is_some_and(|active| active == path)
                    })
                    .collect();
                let mut counts = [0usize; 4];
                let mut ignored_count = 0usize;
                for (_, diagnostic) in &scoped {
                    if !passes(diagnostic) {
                        continue;
                    }
                    if self.diagnostic_is_ignored(diagnostic) {
                        ignored_count += 1;
                        if !show_ignored {
                            continue;
                        }
                    }
                    counts[diagnostic_bucket(diagnostic.severity)] += 1;
                }
                let names = ["Errors", "Warnings", "Info", "Hints"];
                ui.horizontal_wrapped(|ui| {
                    for index in 0..4 {
                        let label = format!("{} ({})", names[index], counts[index]);
                        if ui
                            .add(egui::Button::selectable(filters[index], label))
                            .clicked()
                        {
                            filters[index] = !filters[index];
                        }
                    }
                    if ignored_count > 0 {
                        ui.label(
                            RichText::new(format!("{ignored_count} ignored"))
                                .color(palette.muted),
                        );
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("Source");
                    ui.add(
                        egui::TextEdit::singleline(&mut source_filter)
                            .hint_text("filter by source")
                            .desired_width(140.0),
                    );
                    ui.label("Text");
                    ui.add(
                        egui::TextEdit::singleline(&mut text_filter)
                            .hint_text("message or code")
                            .desired_width(180.0),
                    );
                    ui.checkbox(&mut inline_severity, "Inline severity styling");
                });
                ui.separator();
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.label("Diagnostics published by language servers; unopened files may not be analyzed.");
                    let mut shown = 0usize;
                    for (path, diagnostic) in &scoped {
                        let bucket = diagnostic_bucket(diagnostic.severity);
                        if !filters[bucket] || !passes(diagnostic) {
                            continue;
                        }
                        let ignored = self.diagnostic_is_ignored(diagnostic);
                        if ignored && !show_ignored {
                            continue;
                        }
                        shown += 1;
                        let color = match bucket {
                            0 => Color32::from_rgb(240, 96, 96),
                            1 => Color32::from_rgb(232, 180, 88),
                            2 => Color32::from_rgb(112, 168, 240),
                            _ => palette.muted,
                        };
                        let row_color = if inline_severity { color } else { palette.text };
                        let relative = workspace_relative_label(&roots, path);
                        let location = format!(
                            "{}:{}:{}",
                            relative,
                            diagnostic.line + 1,
                            diagnostic.start + 1
                        );
                        let mut meta = vec![diagnostic_severity_label(diagnostic.severity).to_owned()];
                        if let Some(source) = diagnostic.source() {
                            meta.push(source.to_owned());
                        }
                        if let Some(code) = diagnostic.code() {
                            meta.push(code);
                        }
                        if diagnostic.is_unnecessary() {
                            meta.push("unnecessary".to_owned());
                        }
                        if diagnostic.is_deprecated() {
                            meta.push("deprecated".to_owned());
                        }
                        if ignored {
                            meta.push("ignored".to_owned());
                        }
                        let first_line = diagnostic.message.lines().next().unwrap_or("");
                        let extra_lines = diagnostic.message.lines().count().saturating_sub(1);
                        let label = if extra_lines > 0 {
                            format!(
                                "{location}  [{}]  {first_line}  (+{extra_lines} line(s))",
                                meta.join(", ")
                            )
                        } else {
                            format!("{location}  [{}]  {first_line}", meta.join(", "))
                        };
                        let has_detail =
                            extra_lines > 0 || !diagnostic.related_information().is_empty();
                        ui.horizontal_wrapped(|ui| {
                            let response = ui.selectable_label(
                                false,
                                RichText::new(label)
                                    .color(if ignored { palette.muted } else { row_color }),
                            );
                            if response.clicked() && !has_detail {
                                selected = Some((path.clone(), diagnostic.line, diagnostic.start));
                            }
                            if ui.small_button("Quick Fix").clicked() {
                                quick_fix_request =
                                    Some((path.clone(), diagnostic.line, diagnostic.start));
                            }
                            if ui.small_button("Copy").clicked() {
                                copy_request =
                                    Some(self.diagnostic_clipboard_text(Some(path), diagnostic));
                            }
                            let keys = lsp_state::diagnostic_rule_keys(diagnostic);
                            if !keys.is_empty() {
                                ui.menu_button("Ignore", |ui| {
                                    for key in &keys {
                                        ui.menu_button(key, |ui| {
                                            for scope in [
                                                lsp_state::IgnoreScope::Session,
                                                lsp_state::IgnoreScope::Workspace,
                                                lsp_state::IgnoreScope::User,
                                            ] {
                                                let active = self.check_ignore_rule(key, scope);
                                                let action_label = if active {
                                                    format!("Restore ({})", scope.label())
                                                } else {
                                                    format!("Ignore in {}", scope.label())
                                                };
                                                if ui.button(action_label).clicked() {
                                                    ignore_action =
                                                        Some((key.clone(), scope, !active));
                                                    ui.close();
                                                }
                                            }
                                        });
                                    }
                                });
                            }
                        });
                        if has_detail {
                            let extra: Vec<&str> =
                                diagnostic.message.lines().skip(1).collect();
                            if !extra.is_empty() {
                                for line in extra {
                                    ui.horizontal(|ui| {
                                        ui.add_space(22.0);
                                        ui.label(RichText::new(line).color(row_color));
                                    });
                                }
                            }
                            let related = diagnostic.related_information();
                            if !related.is_empty() {
                                ui.horizontal(|ui| {
                                    ui.add_space(22.0);
                                    if ui
                                        .small_button(
                                            format!("Related information ({})", related.len()),
                                        )
                                        .clicked()
                                    {
                                        selected =
                                            Some((path.clone(), diagnostic.line, diagnostic.start));
                                    }
                                });
                                for item in &related {
                                    ui.horizontal(|ui| {
                                        ui.add_space(34.0);
                                        let label = format!(
                                            "→ {} ({})",
                                            item.message,
                                            lsp::uri_to_path(&item.uri)
                                                .map(|target| workspace_relative_label(
                                                    &roots, &target
                                                ))
                                                .unwrap_or_else(|| item.uri.clone())
                                        );
                                        if ui
                                            .selectable_label(
                                                false,
                                                RichText::new(label).color(palette.muted),
                                            )
                                            .clicked()
                                            && let Some(target) = lsp::uri_to_path(&item.uri)
                                        {
                                            selected =
                                                Some((target, item.line, item.start));
                                        }
                                    });
                                }
                            }
                        }
                    }
                    if shown == 0 {
                        if all.is_empty() {
                            ui.label("No workspace diagnostics reported. Open a workspace and a supported file.");
                        } else {
                            ui.label("No problems match the current filters.");
                        }
                    }
                });
            });
        self.problems_filters = filters;
        self.problems_workspace_scope = workspace_scope;
        self.lsp_tools.show_ignored_diagnostics = show_ignored;
        self.lsp_tools.diagnostic_source_filter = source_filter;
        self.lsp_tools.diagnostic_text_filter = text_filter;
        self.lsp_tools.inline_severity = inline_severity;
        if let Some((rule, scope, ignore)) = ignore_action {
            self.set_ignore_rule(&rule, scope, ignore);
        }
        if let Some(text) = copy_request {
            ctx.copy_text(text);
            self.status = "Copied diagnostic to clipboard".to_owned();
        }
        if clear_clicked {
            self.clear_workspace_diagnostics();
        }
        if let Some((path, line, col)) = quick_fix_request {
            if self.open_problem_location(path, line, col) {
                self.sync_lsp_document();
                self.request_editor_action(false);
            }
            visible = false;
        }
        if let Some((path, line, col)) = selected {
            if self.open_problem_location(path, line, col) {
                visible = false;
            }
        }
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        }
        self.diagnostics_open = visible;
    }

    pub(super) fn show_lsp_setup(&mut self, ctx: &egui::Context) {
        let palette = self.palette;
        let mut visible = self.lsp_setup_open;
        let state = self.lsp.effective_state();
        let status = self.lsp.effective_status();
        let error = self.lsp.effective_error_detail().map(str::to_owned);
        let log = self.lsp.server_log_tail().map(str::to_owned);
        let server_name = self.lsp.server_name_label();
        let server_program = self.lsp.server_program_label();
        let active_file = self.file.as_ref().map(|path| path.display().to_string());
        let language = self.editor_language_id();
        let language_name = language.as_deref().map(language_display_name);
        let guide = language
            .as_deref()
            .and_then(|language| self.extension_lsp_info_for_language(language));
        let show_diagnostics = matches!(
            state,
            LspStatus::Connected | LspStatus::Indexing | LspStatus::Warning
        );
        let diagnostic_count = if show_diagnostics {
            self.lsp
                .status_diagnostic_count(self.workspace.roots(), self.file.as_deref())
        } else {
            0
        };
        let (badge_label, state_color, badge_icon) = match state {
            LspStatus::NoServer => ("NO SERVER", palette.muted, DialogBadgeIcon::Code),
            LspStatus::Connecting => ("CONNECTING", palette.warning, DialogBadgeIcon::Info),
            LspStatus::Connected => ("CONNECTED", palette.insert, DialogBadgeIcon::Check),
            LspStatus::Indexing => ("INDEXING", palette.warning, DialogBadgeIcon::Info),
            LspStatus::Warning => ("WARNING", palette.warning, DialogBadgeIcon::Info),
            LspStatus::Error => ("ERROR", palette.error, DialogBadgeIcon::Error),
        };
        let status_body = status
            .strip_prefix("LSP: ")
            .map(sentence_case)
            .unwrap_or_else(|| status.clone());
        let connected = state == LspStatus::Connected;
        let progress = self.lsp.active_progress_label();
        let recovery_attempts = self.lsp.recovery_attempts();
        let capability_labels = lsp::server_capability_labels(self.lsp.capabilities());
        let folder_count = self.workspace.roots().len();
        let mut retry_lsp = false;
        let mut restart_lsp = false;
        let mut open_status_center = false;
        let mut open_settings = false;
        let mut close_clicked = false;
        let mut copy_request: Option<(&'static str, String)> = None;

        egui::Window::new("Language server setup")
            .open(&mut visible)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .default_width(632.0)
            .frame(dialog_frame(&palette))
            .show(ctx, |ui| {
                ui.set_width(600.0);
                ui.horizontal(|ui| {
                    dialog_icon_badge(ui, badge_icon, state_color, &palette);
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new("Language server")
                                .strong()
                                .size(17.0)
                                .color(palette.text),
                        );
                        ui.label(
                            RichText::new("Connection, diagnostics, and setup help")
                                .size(11.5)
                                .color(palette.muted),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        status_mode_badge(ui, badge_label, state_color);
                    });
                });
                ui.add_space(10.0);

                egui::ScrollArea::vertical()
                    .id_salt("lsp-setup-body")
                    .max_height(520.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        dialog_card_frame(&palette).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            dialog_caps(ui, "STATUS", palette.muted);
                            ui.add_space(5.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(status_body.as_str())
                                        .size(13.0)
                                        .color(palette.text),
                                )
                                .wrap(),
                            );
                        });

                        if let Some(error) = error.as_deref() {
                            ui.add_space(8.0);
                            egui::Frame::NONE
                                .fill(topbar_alpha(palette.error, 20))
                                .stroke(egui::Stroke::new(
                                    1.0,
                                    topbar_alpha(palette.error, 90),
                                ))
                                .corner_radius(egui::CornerRadius::same(9))
                                .inner_margin(egui::Margin::symmetric(12, 10))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        dialog_caps(ui, "ERROR DETAIL", palette.error);
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if dialog_small_button(
                                                    ui,
                                                    "Copy error",
                                                    DialogButtonKind::Secondary,
                                                    true,
                                                    &palette,
                                                )
                                                .clicked()
                                                {
                                                    copy_request = Some((
                                                        "error detail",
                                                        error.to_owned(),
                                                    ));
                                                }
                                            },
                                        );
                                    });
                                    ui.add_space(5.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(error)
                                                .monospace()
                                                .size(11.0)
                                                .color(palette.text),
                                        )
                                        .selectable(true)
                                        .wrap(),
                                    );
                                });
                        }

                        ui.add_space(8.0);
                        dialog_card_frame(&palette).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            dialog_caps(ui, "CONTEXT", palette.muted);
                            ui.add_space(6.0);
                            dialog_detail_row(
                                ui,
                                "File",
                                active_file.as_deref().unwrap_or("No active file"),
                                &palette,
                            );
                            dialog_detail_row(
                                ui,
                                "Language",
                                language_name.as_deref().unwrap_or("Not detected"),
                                &palette,
                            );
                            let server_row = server_name
                                .as_deref()
                                .or_else(|| guide.as_ref().map(|guide| guide.server.as_str()))
                                .unwrap_or("No server configured");
                            dialog_detail_row(ui, "Server", server_row, &palette);
                            if let Some(program) = server_program.as_deref() {
                                dialog_detail_row(ui, "Executable", program, &palette);
                            }
                            if show_diagnostics {
                                let summary = if diagnostic_count == 1 {
                                    "1 issue".to_owned()
                                } else {
                                    format!("{diagnostic_count} issues")
                                };
                                dialog_detail_row(ui, "Diagnostics", &summary, &palette);
                            }
                            if let Some(progress) = progress.as_deref() {
                                dialog_detail_row(ui, "Progress", progress, &palette);
                            }
                            if recovery_attempts > 0 {
                                dialog_detail_row(
                                    ui,
                                    "Crash recovery",
                                    &format!("{recovery_attempts}/2 attempts"),
                                    &palette,
                                );
                            }
                            dialog_detail_row(
                                ui,
                                "Workspace folders",
                                &folder_count.to_string(),
                                &palette,
                            );
                            let caps = if capability_labels.is_empty() {
                                "Pending".to_owned()
                            } else {
                                capability_labels.join(", ")
                            };
                            dialog_detail_row(ui, "Capabilities", &caps, &palette);
                        });

                        if let Some(log) = log.as_deref() {
                            ui.add_space(8.0);
                            dialog_card_frame(&palette)
                                .fill(palette.bg)
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        dialog_caps(ui, "SERVER LOG", palette.muted);
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if dialog_small_button(
                                                    ui,
                                                    "Copy log",
                                                    DialogButtonKind::Secondary,
                                                    true,
                                                    &palette,
                                                )
                                                .clicked()
                                                {
                                                    copy_request = Some((
                                                        "server log",
                                                        log.to_owned(),
                                                    ));
                                                }
                                            },
                                        );
                                    });
                                    ui.add_space(5.0);
                                    egui::ScrollArea::vertical()
                                        .id_salt("lsp-setup-log")
                                        .max_height(120.0)
                                        .auto_shrink([false, true])
                                        .show(ui, |ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(log)
                                                        .monospace()
                                                        .size(11.0)
                                                        .color(palette.text),
                                                )
                                                .selectable(true)
                                                .wrap(),
                                            );
                                        });
                                });
                        }

                        ui.add_space(8.0);
                        dialog_card_frame(&palette).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            dialog_caps(
                                ui,
                                if connected { "READY" } else { "SETUP HELP" },
                                if connected {
                                    palette.insert
                                } else {
                                    palette.muted
                                },
                            );
                            ui.add_space(5.0);
                            if let (Some(lang), Some(guide)) = (language_name.as_deref(), guide.as_ref()) {
                                if connected {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!(
                                                "{} is connected for {} files. Diagnostics, completion, and navigation are available.",
                                                server_name
                                                    .as_deref()
                                                    .unwrap_or(guide.server.as_str()),
                                                lang
                                            ))
                                            .size(12.5)
                                            .color(palette.text),
                                        )
                                        .wrap(),
                                    );
                                    ui.add_space(4.0);
                                    lsp_tip(
                                        ui,
                                        "Use Retry LSP after changing PATH or language server settings.",
                                        &palette,
                                    );
                                    lsp_tip(
                                        ui,
                                        "Open Settings to customize server settings or extra PATH entries.",
                                        &palette,
                                    );
                                } else {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!(
                                                "For {} files, Nova looks for {}. Install it using its official instructions and keep it available on PATH.",
                                                lang, guide.server
                                            ))
                                            .size(12.5)
                                            .color(palette.text),
                                        )
                                        .wrap(),
                                    );
                                    if let Some(command) = guide.install_command.as_deref() {
                                        ui.add_space(8.0);
                                        ui.horizontal(|ui| {
                                            dialog_caps(ui, "INSTALL COMMAND", palette.muted);
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if dialog_small_button(
                                                        ui,
                                                        "Copy command",
                                                        DialogButtonKind::Secondary,
                                                        true,
                                                        &palette,
                                                    )
                                                    .clicked()
                                                    {
                                                        copy_request = Some((
                                                            "install command",
                                                            command.to_owned(),
                                                        ));
                                                    }
                                                },
                                            );
                                        });
                                        ui.add_space(4.0);
                                        dialog_input_frame(&palette).show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(command)
                                                        .monospace()
                                                        .size(11.5)
                                                        .color(palette.text),
                                                )
                                                .selectable(true)
                                                .wrap(),
                                            );
                                        });
                                    }
                                    ui.add_space(7.0);
                                    lsp_tip(
                                        ui,
                                        "After installing, click Retry LSP. If it still fails, confirm the executable is on PATH.",
                                        &palette,
                                    );
                                    lsp_tip(
                                        ui,
                                        "Large workspaces can take a moment to index after the server connects.",
                                        &palette,
                                    );
                                }
                            } else if let Some(lang) = language_name.as_deref() {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!(
                                            "{lang} files are open, but no enabled extension contributes a language server for this language."
                                        ))
                                        .size(12.5)
                                        .color(palette.text),
                                    )
                                    .wrap(),
                                );
                                ui.add_space(4.0);
                                lsp_tip(
                                    ui,
                                    "Enable or install an extension that declares a language server for this language.",
                                    &palette,
                                );
                            } else {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(
                                            "Open a supported code file to start a language server. Nova detects the language from the file extension.",
                                        )
                                        .size(12.5)
                                        .color(palette.text),
                                    )
                                    .wrap(),
                                );
                                if !connected {
                                    ui.add_space(4.0);
                                    lsp_tip(
                                        ui,
                                        "Then click Retry LSP if the server does not start automatically.",
                                        &palette,
                                    );
                                }
                            }
                        });
                    });

                ui.add_space(10.0);
                dialog_divider(ui, &palette);
                ui.add_space(8.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if dialog_button(
                        ui,
                        "Retry LSP",
                        DialogButtonKind::Primary,
                        true,
                        &palette,
                    )
                    .clicked()
                    {
                        retry_lsp = true;
                    }
                    if dialog_button(
                        ui,
                        "Restart",
                        DialogButtonKind::Secondary,
                        true,
                        &palette,
                    )
                    .clicked()
                    {
                        restart_lsp = true;
                    }
                    if dialog_button(
                        ui,
                        "Status center",
                        DialogButtonKind::Secondary,
                        true,
                        &palette,
                    )
                    .clicked()
                    {
                        open_status_center = true;
                    }
                    if dialog_button(
                        ui,
                        "Open Settings",
                        DialogButtonKind::Secondary,
                        true,
                        &palette,
                    )
                    .clicked()
                    {
                        open_settings = true;
                    }
                    if dialog_button(
                        ui,
                        "Close",
                        DialogButtonKind::Ghost,
                        true,
                        &palette,
                    )
                    .clicked()
                    {
                        close_clicked = true;
                    }
                });
            });

        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        }
        self.lsp_setup_open = visible && !close_clicked;
        if let Some((label, text)) = copy_request {
            ctx.copy_text(text);
            self.status = format!("Copied LSP {label}");
        }
        if open_settings {
            self.lsp_setup_open = false;
            self.settings_draft = self.base_config.clone();
            self.workspace_settings_draft = self.workspace_settings.clone();
            self.settings_tab = 5;
            self.settings_open = true;
        }
        if open_status_center {
            self.lsp_setup_open = false;
            self.lsp_tools.language_status_open = true;
        }
        if restart_lsp {
            self.restart_language_server();
        }
        if retry_lsp {
            self.sync_lsp_document();
            self.status = "Retrying language server".to_owned();
        }
    }

    pub(super) fn show_settings(&mut self, ctx: &egui::Context) {
        let mut visible = self.settings_open;
        if visible {
            let (preview_palette, preview_theme) = {
                let manifests = self.active_extension_manifests();
                let palette = palette_with_extension_theme(
                    self.settings_draft.theme,
                    &self.settings_draft.theme_overrides,
                    &self.settings_draft.ui,
                    &manifests,
                );
                let theme = if !self.settings_draft.ui.theme_extension.trim().is_empty()
                    && let Some((_, contributed)) = crate::extensions::theme_contribution(
                        &manifests,
                        self.settings_draft.ui.theme_extension.trim(),
                    )
                {
                    contributed.base
                } else {
                    self.settings_draft.theme
                };
                (palette, theme)
            };
            self.palette = preview_palette;
            self.settings_preview_palette_active = true;
            apply_palette_visuals(ctx, preview_theme, preview_palette);
        }
        let mut save = false;
        let mut import_clicked = false;
        let mut export_clicked = false;
        let mut close_clicked = false;
        let settings_title = crate::i18n::t("settings.title");
        egui::Window::new(settings_title)
            .open(&mut visible)
            .default_size([900.0, 660.0])
            .min_width(680.0)
            .frame(
                egui::Frame::NONE
                    .fill(self.palette.panel)
                    .stroke(egui::Stroke::new(1.0, self.palette.border))
                    .corner_radius(egui::CornerRadius::same(12))
                    .inner_margin(egui::Margin::same(16)),
            )
            .show(ctx, |ui| {
                rtl_root_ui(ui, |ui| {
                self.show_settings_toolbar(ui, &mut import_clicked, &mut export_clicked);
                ui.add_space(4.0);
                let (top_divider, _) = ui.allocate_exact_size(
                    egui::Vec2::new(ui.available_width(), 1.0),
                    egui::Sense::hover(),
                );
                ui.painter().rect_filled(
                    top_divider,
                    0,
                    topbar_alpha(self.palette.border, 190),
                );
                ui.add_space(8.0);
                let tab = self.settings_tab;
                let query = self.settings_search.trim().to_lowercase();
                let searching = !query.is_empty();
                let section_labels: Vec<String> = SETTINGS_SECTION_KEYS
                    .iter()
                    .map(|key| crate::i18n::t(key))
                    .collect();
                let section = |index: usize, name: &str, keywords: &str| -> bool {
                    if searching {
                        name.to_lowercase().contains(&query)
                            || keywords.contains(&query)
                    } else {
                        tab == index
                    }
                };
                let (theme_search_terms, icon_theme_search_terms) = if searching {
                    let mut themes = String::new();
                    let mut icon_themes = String::new();
                    for manifest in self.active_extension_manifests() {
                        let manifest_id = manifest.id().to_ascii_lowercase();
                        let display_name = manifest.display_name().to_ascii_lowercase();
                        for theme in &manifest.contributes.themes {
                            let theme_id = theme.id.to_ascii_lowercase();
                            themes.push_str(&format!(
                                " {} {manifest_id}:{theme_id} {theme_id} {display_name}",
                                theme.label.to_lowercase()
                            ));
                        }
                        for theme in &manifest.contributes.icon_themes {
                            let theme_id = theme.id.to_ascii_lowercase();
                            icon_themes.push_str(&format!(
                                " {} {manifest_id}:{theme_id} {theme_id} {display_name}",
                                theme.label.to_lowercase()
                            ));
                        }
                    }
                    (themes, icon_themes)
                } else {
                    (String::new(), String::new())
                };
                let theme_search_match =
                    searching && theme_search_terms.contains(&query);
                let icon_theme_search_match =
                    searching && icon_theme_search_terms.contains(&query);
                let key_command_match = searching
                    && command_definitions().iter().any(|definition| {
                        let binding = self
                            .settings_draft
                            .keys
                            .binding_for(definition.id)
                            .unwrap_or_else(|| definition.default_shortcut.to_owned());
                        definition.label.to_lowercase().contains(&query)
                            || crate::i18n::command_label(definition.id, definition.label)
                                .to_lowercase()
                                .contains(&query)
                            || definition.id.contains(&query)
                            || binding.to_lowercase().contains(&query)
                    });
                let body_height = ui.available_height().max(160.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = egui::Vec2::new(0.0, 4.0);
                    ui.allocate_ui_with_layout(
                        egui::Vec2::new(156.0, body_height),
                        egui::Layout::top_down(rtl_start_align()),
                        |ui| {
                            ui.set_min_width(156.0);
                            ui.set_max_width(156.0);
                            ui.label(
                                RichText::new(crate::i18n::t("settings.sections"))
                                    .strong()
                                    .size(10.0)
                                    .color(self.palette.muted),
                            );
                            ui.add_space(4.0);
                            for (index, label) in section_labels.iter().enumerate() {
                                if settings_nav_button(
                                    ui,
                                    label,
                                    self.settings_tab == index,
                                    &self.palette,
                                ) {
                                    self.settings_tab = index;
                                }
                            }
                        },
                    );
                    ui.add_space(8.0);
                    let (divider, _) = ui.allocate_exact_size(
                        egui::Vec2::new(1.0, body_height),
                        egui::Sense::hover(),
                    );
                    ui.painter().line_segment(
                        [
                            Pos2::new(divider.center().x, divider.top()),
                            Pos2::new(divider.center().x, divider.bottom()),
                        ],
                        egui::Stroke::new(1.0, topbar_alpha(self.palette.border, 170)),
                    );
                    ui.add_space(8.0);
                    let content_width = ui.available_width().max(200.0);
                    ui.allocate_ui_with_layout(
                        egui::Vec2::new(content_width, body_height),
                        egui::Layout::top_down(rtl_start_align()),
                        |ui| {
                            let (page_title, page_subtitle) = if searching {
                                (
                                    "Search results".to_owned(),
                                    "Sections and commands matching your search".to_owned(),
                                )
                            } else {
                                settings_page_meta(self.settings_tab)
                            };
                            ui.label(
                                RichText::new(page_title)
                                    .strong()
                                    .size(18.0)
                                    .color(self.palette.text),
                            );
                            ui.label(
                                RichText::new(page_subtitle)
                                    .size(11.5)
                                    .color(self.palette.muted),
                            );
                            ui.add_space(6.0);
                            let scroll_height = (ui.available_height() - 40.0).max(80.0);
                            egui::ScrollArea::vertical()
                                .id_salt("settings-sections")
                                .max_height(scroll_height)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                    if section(0, &section_labels[0], "word wrap indent format inlay hints vim cursor motion breadcrumbs minimap smooth sticky reduced blink") {
                        self.show_settings_general(ui);
                    }
                    if section(1, &section_labels[1], "theme appearance colors overrides whitespace line endings rulers rainbow brackets current scope highlight extension themes") || theme_search_match {
                        self.show_settings_appearance(ui);
                    }
                    if section(2, &section_labels[2], "font size line height fallback ligatures language sizes") {
                        self.show_settings_typography(ui);
                    }
                    if key_command_match || section(3, &section_labels[3], "keys shortcuts keybindings bindings chord timeout conflicts scope reset") {
                        self.show_settings_keys(ui);
                    }
                    if section(4, &section_labels[4], "ai provider copilot qoder sign in command build") {
                        settings_heading(ui, "AI", &self.palette);
                    let ai_palette = self.palette;
                    ui.label("AI provider");
                    let providers = [
                        (settings::AiProvider::GitHubCopilot, "GitHub Copilot CLI"),
                        (settings::AiProvider::Qoder, "Qoder CLI"),
                        (settings::AiProvider::CustomCommand, "Custom CLI"),
                        (settings::AiProvider::OpenAiCompatible, "OpenAI-compatible HTTP"),
                        (settings::AiProvider::LocalServer, "Local model server"),
                    ];
                    ui.horizontal_wrapped(|ui| {
                        for (provider, label) in providers {
                            let active = self.settings_draft.ai.provider == provider;
                            if ui.selectable_label(active, label).clicked() {
                                self.settings_draft.ai.set_provider(provider);
                            }
                        }
                    });
                    let is_cli = self.settings_draft.ai.provider.is_cli();
                    let is_http = self.settings_draft.ai.provider.is_http();
                    if is_cli {
                        ui.horizontal(|ui| {
                            ui.label("Command");
                            let response =
                                ui.text_edit_singleline(&mut self.settings_draft.ai.command);
                            add_text_edit_context_menu(
                                &response,
                                ui.ctx(),
                                &self.settings_draft.ai.command,
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.label("Arguments");
                            let response =
                                ui.text_edit_singleline(&mut self.settings_draft.ai.arguments);
                            add_text_edit_context_menu(
                                &response,
                                ui.ctx(),
                                &self.settings_draft.ai.arguments,
                            );
                        });
                    }
                    if is_http {
                        if self.settings_draft.ai.provider == settings::AiProvider::LocalServer {
                            ui.horizontal(|ui| {
                                ui.label("Local endpoint");
                                let response = ui.text_edit_singleline(
                                    &mut self.settings_draft.ai.local_endpoint,
                                );
                                add_text_edit_context_menu(
                                    &response,
                                    ui.ctx(),
                                    &self.settings_draft.ai.local_endpoint,
                                );
                            });
                            ui.horizontal(|ui| {
                                ui.label("Local model");
                                let response =
                                    ui.text_edit_singleline(&mut self.settings_draft.ai.local_model);
                                add_text_edit_context_menu(
                                    &response,
                                    ui.ctx(),
                                    &self.settings_draft.ai.local_model,
                                );
                            });
                            ui.label("Local endpoints must be http(s) on localhost or a local network address. Request/response bodies follow the OpenAI chat completions format.");
                        } else {
                            ui.horizontal(|ui| {
                                ui.label("Endpoint");
                                let response =
                                    ui.text_edit_singleline(&mut self.settings_draft.ai.endpoint);
                                add_text_edit_context_menu(
                                    &response,
                                    ui.ctx(),
                                    &self.settings_draft.ai.endpoint,
                                );
                            });
                            ui.horizontal(|ui| {
                                ui.label("Model");
                                let response =
                                    ui.text_edit_singleline(&mut self.settings_draft.ai.model);
                                add_text_edit_context_menu(
                                    &response,
                                    ui.ctx(),
                                    &self.settings_draft.ai.model,
                                );
                            });
                            ui.label("Uses an OpenAI-compatible /chat/completions endpoint. Set the API key through the provider's environment variable; Nova does not store keys.");
                        }
                    } else {
                        ui.horizontal(|ui| {
                            ui.label("Model (optional)");
                            let response =
                                ui.text_edit_singleline(&mut self.settings_draft.ai.model);
                            add_text_edit_context_menu(
                                &response,
                                ui.ctx(),
                                &self.settings_draft.ai.model,
                            );
                        });
                    }
                    ui.horizontal(|ui| {
                        ui.label("Build/check command (optional)");
                        let response =
                            ui.text_edit_singleline(&mut self.settings_draft.ai.build_command);
                        add_text_edit_context_menu(
                            &response,
                            ui.ctx(),
                            &self.settings_draft.ai.build_command,
                        );
                    });
                    ui.label("Custom build commands run in PowerShell at the workspace root and can execute project code.");
                    ui.label("GitHub Copilot CLI default: copilot  -p. Qoder CLI default: qoder  -p. Use {prompt} for a custom argument.");
                    ui.separator();
                    settings_heading(ui, "Model and context", &self.palette);
                    ui.horizontal(|ui| {
                        ui.label("Temperature");
                        ui.add(egui::Slider::new(&mut self.settings_draft.ai.temperature, 0.0..=2.0).fixed_decimals(1));
                    });
                    self.ai_settings_presets(ui, &ai_palette);
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Context tokens");
                        ui.add(egui::DragValue::new(&mut self.settings_draft.ai.context_tokens).range(2_000..=120_000).speed(250));
                        ui.label("Max output tokens");
                        ui.add(egui::DragValue::new(&mut self.settings_draft.ai.max_tokens).range(128..=64_000).speed(128));
                        ui.label("Timeout (s)");
                        ui.add(egui::DragValue::new(&mut self.settings_draft.ai.timeout_secs).range(5..=600));
                        ui.label("Retries");
                        ui.add(egui::DragValue::new(&mut self.settings_draft.ai.retries).range(0..=5));
                    });
                    ui.separator();
                    settings_heading(ui, "Privacy and safety", &self.palette);
                    ui.checkbox(&mut self.settings_draft.ai.local_only, "Local-only mode (block remote providers and endpoints)");
                    ui.checkbox(&mut self.settings_draft.ai.redact_secrets, "Scan and redact secrets before sending context");
                    ui.checkbox(&mut self.settings_draft.ai.memory_opt_in, "Enable per-workspace AI memory (opt-in, stored locally)");
                    ui.checkbox(&mut self.settings_draft.ai.inline_completion, "Enable opt-in inline ghost completions");
                    ui.horizontal(|ui| {
                        ui.label("Ghost completion debounce (ms)");
                        ui.add(egui::DragValue::new(&mut self.settings_draft.ai.inline_completion_debounce_ms).range(50..=5_000).speed(25));
                    });
                    ui.label("Excluded paths (one glob per line; used for retrieval, attachments, and indexing)");
                    let excluded_response = ui.add(
                        egui::TextEdit::multiline(&mut self.settings_draft.ai.excluded_paths)
                            .desired_rows(3)
                            .desired_width(460.0)
                            .hint_text(".env\nsecrets/**"),
                    );
                    add_text_edit_context_menu(
                        &excluded_response,
                        ui.ctx(),
                        &self.settings_draft.ai.excluded_paths,
                    );
                    ui.label("Nova AI has no telemetry. Requests go only to the selected provider; approvals and apply actions are recorded in .nova/ai/audit.jsonl.");
                    ui.collapsing("Prompt templates and reusable workflows", |ui| {
                        self.ai_prompt_templates_ui(ui, &ai_palette);
                    });
                    match self.settings_draft.ai.provider {
                        settings::AiProvider::GitHubCopilot => {
                            ui.separator();
                            settings_heading(ui, "GitHub Copilot sign-in", &self.palette);
                            ui.label("Sign in through your browser. Copilot CLI manages your credentials; Nova does not save them.");
                            ui.horizontal(|ui| {
                                if ui
                                    .add_enabled(
                                        !self.ai_chat.login.pending(),
                                        egui::Button::new("Sign in with GitHub"),
                                    )
                                    .clicked()
                                {
                                    self.ai_chat.login.start_browser(&self.settings_draft.ai.command);
                                }
                                if self.ai_chat.login.pending() && ui.button("Cancel sign-in").clicked() {
                                    self.ai_chat.login.cancel();
                                }
                            });
                            if !self.ai_chat.login.message.is_empty() {
                                ui.label(&self.ai_chat.login.message);
                            }
                            if !self.ai_chat.login.details.is_empty() {
                                ui.label("CLI output (if your browser did not open, copy the URL below):");
                                ui.add(
                                    egui::Label::new(&self.ai_chat.login.details).selectable(true),
                                );
                            }
                            ui.label("Copilot CLI may use existing environment tokens before a saved login.");
                        }
                        settings::AiProvider::Qoder => {
                            ui.separator();
                            settings_heading(ui, "Qoder sign-in", &self.palette);
                            ui.label("Sign in through your browser. Qoder CLI manages your credentials; Nova does not save them.");
                            ui.horizontal(|ui| {
                                if ui
                                    .add_enabled(
                                        !self.ai_chat.login.pending(),
                                        egui::Button::new("Sign in with Qoder"),
                                    )
                                    .clicked()
                                {
                                    self.ai_chat
                                        .login
                                        .start_qoder_browser(&self.settings_draft.ai.command);
                                }
                                if self.ai_chat.login.pending() && ui.button("Cancel sign-in").clicked() {
                                    self.ai_chat.login.cancel();
                                }
                            });
                            if !self.ai_chat.login.message.is_empty() {
                                ui.label(&self.ai_chat.login.message);
                            }
                            if !self.ai_chat.login.details.is_empty() {
                                ui.label("CLI output (if your browser did not open, copy the URL below):");
                                ui.add(
                                    egui::Label::new(&self.ai_chat.login.details).selectable(true),
                                );
                            }
                            ui.horizontal(|ui| {
                                if ui
                                    .add_enabled(
                                        !self.ai_chat.qoder.loading()
                                            && !self.ai_chat.login.pending(),
                                        egui::Button::new("Fetch account info"),
                                    )
                                    .clicked()
                                {
                                    self.ai_chat
                                        .qoder
                                        .fetch(&self.settings_draft.ai.command);
                                }
                            });
                            if !self.ai_chat.qoder.message.is_empty() {
                                ui.label(&self.ai_chat.qoder.message);
                            }
                            if !self.ai_chat.qoder.details.is_empty() {
                                ui.add(
                                    egui::Label::new(&self.ai_chat.qoder.details).selectable(true),
                                );
                            }
                            ui.label("Install Qoder CLI: irm https://qoder.com/install.ps1 | iex");
                            ui.label("Qoder CLI may use an existing QODER_PERSONAL_ACCESS_TOKEN before a saved login.");
                        }
                        settings::AiProvider::CustomCommand
                        | settings::AiProvider::OpenAiCompatible
                        | settings::AiProvider::LocalServer => {}
                    }
                    }
                    if section(5, &section_labels[5], "language servers lsp type checking pyright python interpreter environment venv semantic tokens code lens folding ranges document links") {
                    ui.separator();
                    settings_heading(ui, "Language servers", &self.palette);
                    ui.label("Type checking and import/search settings for all language servers.");
                    ui.horizontal_wrapped(|ui| {
                        ui.label(crate::i18n::t("settings.lsp.document_features"));
                        ui.checkbox(
                            &mut self.settings_draft.lsp.semantic_tokens,
                            crate::i18n::t("settings.lsp.semantic_tokens"),
                        );
                        ui.checkbox(
                            &mut self.settings_draft.lsp.code_lens,
                            crate::i18n::t("settings.lsp.code_lens"),
                        );
                        ui.checkbox(
                            &mut self.settings_draft.lsp.folding_ranges,
                            crate::i18n::t("settings.lsp.folding_ranges"),
                        );
                        ui.checkbox(
                            &mut self.settings_draft.lsp.document_links,
                            crate::i18n::t("settings.lsp.document_links"),
                        );
                    });
                    ui.label(crate::i18n::t("settings.lsp.document_features_hint"));
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Type checking");
                        for mode in [
                            settings::TypeCheckingMode::ServerDefault,
                            settings::TypeCheckingMode::Off,
                            settings::TypeCheckingMode::Basic,
                            settings::TypeCheckingMode::Standard,
                            settings::TypeCheckingMode::Strict,
                        ] {
                            ui.selectable_value(
                                &mut self.settings_draft.lsp.type_checking_mode,
                                mode,
                                mode.label(),
                            );
                        }
                    });
                    ui.label("Extra paths (one per line, relative to the workspace or absolute)");
                    let extra_paths_response = ui.add(
                        egui::TextEdit::multiline(&mut self.settings_draft.lsp.extra_paths)
                            .desired_rows(3)
                            .desired_width(460.0)
                            .hint_text("libs\nexternal/stubs"),
                    );
                    add_text_edit_context_menu(
                        &extra_paths_response,
                        ui.ctx(),
                        &self.settings_draft.lsp.extra_paths,
                    );
                    ui.label("Pyright receives python.analysis.typeCheckingMode and extraPaths. Other servers receive typeCheckingMode/extraPaths where supported, and existing extra paths are added as workspace folders.");
                    ui.collapsing("Advanced per-server settings (JSON)", |ui| {
                        ui.label("Optional object keyed by LSP configuration section, for example:");
                        ui.label("{\"rust-analyzer\": {\"checkOnSave\": true}}");
                        let server_settings_response = ui.add(
                            egui::TextEdit::multiline(
                                &mut self.settings_draft.lsp.server_settings,
                            )
                            .desired_rows(4)
                            .desired_width(460.0)
                            .code_editor(),
                        );
                        add_text_edit_context_menu(
                            &server_settings_response,
                            ui.ctx(),
                            &self.settings_draft.lsp.server_settings,
                        );
                    });
                    ui.separator();
                    settings_heading(ui, "Diagnostics triage", &self.palette);
                    ui.label("Ignored diagnostic rules apply to Problems and the terminal mirror. Use source:<name> or code:<id>.");
                    let mut remove_rule: Option<usize> = None;
                    for (index, rule) in self
                        .settings_draft
                        .lsp
                        .diagnostics_ignored
                        .iter()
                        .enumerate()
                    {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(rule).monospace());
                            if ui.small_button("Remove").clicked() {
                                remove_rule = Some(index);
                            }
                        });
                    }
                    if let Some(index) = remove_rule {
                        self.settings_draft.lsp.diagnostics_ignored.remove(index);
                    }
                    ui.horizontal(|ui| {
                        let response = ui.add(
                            egui::TextEdit::singleline(&mut self.lsp_tools.settings_new_ignore_rule)
                                .hint_text("source:clippy or code:E0308")
                                .desired_width(240.0),
                        );
                        add_text_edit_context_menu(
                            &response,
                            ui.ctx(),
                            &self.lsp_tools.settings_new_ignore_rule,
                        );
                        if ui.button("Add rule").clicked() {
                            let rule = self.lsp_tools.settings_new_ignore_rule.trim().to_ascii_lowercase();
                            if !rule.is_empty()
                                && !self
                                    .settings_draft
                                    .lsp
                                    .diagnostics_ignored
                                    .iter()
                                    .any(|existing| existing.eq_ignore_ascii_case(&rule))
                            {
                                self.settings_draft.lsp.diagnostics_ignored.push(rule);
                                self.lsp_tools.settings_new_ignore_rule.clear();
                            }
                        }
                    });
                    if let Some(workspace_rules) =
                        self.workspace_settings_draft.diagnostics_ignored.as_ref()
                    {
                        ui.label(format!(
                            "Workspace rules: {}",
                            if workspace_rules.is_empty() {
                                "none".to_owned()
                            } else {
                                workspace_rules.join(", ")
                            }
                        ));
                    }
                    ui.separator();
                    settings_heading(ui, "Python interpreter", &self.palette);
                    ui.label("Interpreter used by Pyright for diagnostics and completions.");
                    let workspace_root = self.workspace.root().map(Path::to_path_buf);
                    let detected = lsp::detect_python_environments(
                        workspace_root.as_deref(),
                        self.file.as_deref(),
                    );
                    let selected = self.settings_draft.python.interpreter.trim().to_owned();
                    let selected_text = if selected.is_empty() {
                        "Automatic (detect venv/conda)".to_owned()
                    } else {
                        selected.clone()
                    };
                    egui::ComboBox::from_id_salt("python-interpreter-picker")
                        .width(360.0)
                        .selected_text(selected_text)
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(
                                    selected.is_empty(),
                                    "Automatic (detect venv/conda)",
                                )
                                .clicked()
                            {
                                self.settings_draft.python.interpreter.clear();
                            }
                            for environment in &detected {
                                let value = environment.interpreter.to_string_lossy().into_owned();
                                let label =
                                    format!("{}  —  {}", environment.label, environment.interpreter.display());
                                let active = selected.eq_ignore_ascii_case(&value);
                                if ui.selectable_label(active, label).clicked() {
                                    self.settings_draft.python.interpreter = value;
                                }
                            }
                        });
                    ui.horizontal(|ui| {
                        ui.label("Path");
                        let path_response = ui.add(
                            egui::TextEdit::singleline(
                                &mut self.settings_draft.python.interpreter,
                            )
                            .hint_text("Leave blank for automatic detection")
                            .desired_width(360.0),
                        );
                        add_text_edit_context_menu(
                            &path_response,
                            ui.ctx(),
                            &self.settings_draft.python.interpreter,
                        );
                    });
                    let configured = self.settings_draft.python.interpreter.trim().to_owned();
                    if let Some(environment) = lsp::resolve_python_environment(
                        workspace_root.as_deref(),
                        self.file.as_deref(),
                        &configured,
                    ) {
                        if !configured.is_empty() && !environment.interpreter.is_file() {
                            ui.label(
                                RichText::new(format!(
                                    "Interpreter not found: {}",
                                    environment.interpreter.display()
                                ))
                                .color(self.palette.accent),
                            );
                        } else {
                            ui.label(format!(
                                "Pyright pythonPath: {}",
                                environment.interpreter.display()
                            ));
                        }
                        if let Some(venv_path) = environment.venv_path {
                            ui.label(format!(
                                "Pyright venvPath: {}",
                                venv_path.display()
                            ));
                        }
                    } else {
                        ui.label(
                            "No virtualenv or conda environment detected; Pyright will search PATH.",
                        );
                    }
                    }
                    if section(6, &section_labels[6], "workspace overrides sparse folder") {
                    ui.separator();
                    settings_heading(ui, "Workspace settings", &self.palette);
                    let workspace_root = self.workspace.root().map(Path::to_path_buf);
                    if let Some(root) = workspace_root.as_deref() {
                        ui.label(format!(
                            "Sparse overrides for this workspace: {}",
                            settings::workspace_settings_path(root).display()
                        ));
                        ui.collapsing("Workspace overrides", |ui| {
                            ui.horizontal(|ui| {
                                let mut enabled = self.workspace_settings_draft.font_size.is_some();
                                if ui
                                    .checkbox(&mut enabled, "Font size")
                                    .on_hover_text("Override font size for this workspace")
                                    .changed()
                                {
                                    self.workspace_settings_draft.font_size = if enabled {
                                        Some(self.settings_draft.font_size)
                                    } else {
                                        None
                                    };
                                }
                                if let Some(value) = self.workspace_settings_draft.font_size.as_mut() {
                                    ui.add(egui::Slider::new(value, 10.0..=19.0).text("workspace"));
                                } else {
                                    ui.label(
                                        RichText::new(format!(
                                            "Inherited ({:.0})",
                                            self.settings_draft.font_size
                                        ))
                                        .small()
                                        .color(self.palette.muted),
                                    );
                                }
                            });
                            ui.horizontal(|ui| {
                                let mut enabled = self.workspace_settings_draft.word_wrap.is_some();
                                if ui
                                    .checkbox(&mut enabled, "Word wrap")
                                    .on_hover_text("Override word wrap for this workspace")
                                    .changed()
                                {
                                    self.workspace_settings_draft.word_wrap = if enabled {
                                        Some(self.settings_draft.word_wrap)
                                    } else {
                                        None
                                    };
                                }
                                if let Some(value) = self.workspace_settings_draft.word_wrap.as_mut() {
                                    ui.checkbox(value, "Enabled");
                                } else {
                                    ui.label(
                                        RichText::new(format!(
                                            "Inherited ({})",
                                            if self.settings_draft.word_wrap { "on" } else { "off" }
                                        ))
                                        .small()
                                        .color(self.palette.muted),
                                    );
                                }
                            });
                            ui.horizontal(|ui| {
                                let mut enabled = self.workspace_settings_draft.indent_size.is_some();
                                if ui
                                    .checkbox(&mut enabled, "Indentation")
                                    .on_hover_text("Override indentation for this workspace")
                                    .changed()
                                {
                                    self.workspace_settings_draft.indent_size = if enabled {
                                        Some(self.settings_draft.indent_size)
                                    } else {
                                        None
                                    };
                                }
                                if let Some(value) = self.workspace_settings_draft.indent_size.as_mut() {
                                    ui.add(egui::Slider::new(value, 1..=8).text("spaces"));
                                } else {
                                    ui.label(
                                        RichText::new(format!(
                                            "Inherited ({})",
                                            self.settings_draft.indent_size
                                        ))
                                        .small()
                                        .color(self.palette.muted),
                                    );
                                }
                            });
                            ui.horizontal(|ui| {
                                let mut enabled = self.workspace_settings_draft.format_on_save.is_some();
                                if ui
                                    .checkbox(&mut enabled, "Format on save")
                                    .on_hover_text("Override format on save for this workspace")
                                    .changed()
                                {
                                    self.workspace_settings_draft.format_on_save = if enabled {
                                        Some(self.settings_draft.format_on_save)
                                    } else {
                                        None
                                    };
                                }
                                if let Some(value) = self.workspace_settings_draft.format_on_save.as_mut() {
                                    ui.checkbox(value, "Enabled");
                                } else {
                                    ui.label(
                                        RichText::new(format!(
                                            "Inherited ({})",
                                            if self.settings_draft.format_on_save { "on" } else { "off" }
                                        ))
                                        .small()
                                        .color(self.palette.muted),
                                    );
                                }
                            });
                            ui.horizontal(|ui| {
                                let mut enabled = self.workspace_settings_draft.format_on_type.is_some();
                                if ui
                                    .checkbox(&mut enabled, "Format on type")
                                    .on_hover_text("Override format on type for this workspace")
                                    .changed()
                                {
                                    self.workspace_settings_draft.format_on_type = if enabled {
                                        Some(self.settings_draft.lsp.format_on_type)
                                    } else {
                                        None
                                    };
                                }
                                if let Some(value) = self.workspace_settings_draft.format_on_type.as_mut() {
                                    ui.checkbox(value, "Enabled");
                                } else {
                                    ui.label(
                                        RichText::new(format!(
                                            "Inherited ({})",
                                            if self.settings_draft.lsp.format_on_type { "on" } else { "off" }
                                        ))
                                        .small()
                                        .color(self.palette.muted),
                                    );
                                }
                            });
                            ui.horizontal(|ui| {
                                let mut enabled = self.workspace_settings_draft.format_on_paste.is_some();
                                if ui
                                    .checkbox(&mut enabled, "Format on paste")
                                    .on_hover_text("Override format on paste for this workspace")
                                    .changed()
                                {
                                    self.workspace_settings_draft.format_on_paste = if enabled {
                                        Some(self.settings_draft.lsp.format_on_paste)
                                    } else {
                                        None
                                    };
                                }
                                if let Some(value) = self.workspace_settings_draft.format_on_paste.as_mut() {
                                    ui.checkbox(value, "Enabled");
                                } else {
                                    ui.label(
                                        RichText::new(format!(
                                            "Inherited ({})",
                                            if self.settings_draft.lsp.format_on_paste { "on" } else { "off" }
                                        ))
                                        .small()
                                        .color(self.palette.muted),
                                    );
                                }
                            });
                            ui.horizontal(|ui| {
                                let mut enabled = self.workspace_settings_draft.inlay_hints.is_some();
                                if ui
                                    .checkbox(&mut enabled, "Inlay hints")
                                    .on_hover_text("Override inlay hints for this workspace")
                                    .changed()
                                {
                                    self.workspace_settings_draft.inlay_hints = if enabled {
                                        Some(self.settings_draft.inlay_hints)
                                    } else {
                                        None
                                    };
                                }
                                if let Some(value) = self.workspace_settings_draft.inlay_hints.as_mut() {
                                    ui.checkbox(value, "Enabled");
                                } else {
                                    ui.label(
                                        RichText::new(format!(
                                            "Inherited ({})",
                                            if self.settings_draft.inlay_hints { "on" } else { "off" }
                                        ))
                                        .small()
                                        .color(self.palette.muted),
                                    );
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.label("Language server type checking");
                                let current = self.workspace_settings_draft.lsp_type_checking_mode;
                                egui::ComboBox::from_id_salt("workspace-type-checking")
                                    .selected_text(
                                        current
                                            .map(settings::TypeCheckingMode::label)
                                            .unwrap_or("Inherit global"),
                                    )
                                    .show_ui(ui, |ui| {
                                        if ui
                                            .selectable_label(current.is_none(), "Inherit global")
                                            .clicked()
                                        {
                                            self.workspace_settings_draft.lsp_type_checking_mode = None;
                                        }
                                        for mode in [
                                            settings::TypeCheckingMode::ServerDefault,
                                            settings::TypeCheckingMode::Off,
                                            settings::TypeCheckingMode::Basic,
                                            settings::TypeCheckingMode::Standard,
                                            settings::TypeCheckingMode::Strict,
                                        ] {
                                            if ui
                                                .selectable_label(current == Some(mode), mode.label())
                                                .clicked()
                                            {
                                                self.workspace_settings_draft.lsp_type_checking_mode =
                                                    Some(mode);
                                            }
                                        }
                                    });
                            });
                            let mut override_extra =
                                self.workspace_settings_draft.lsp_extra_paths.is_some();
                            if ui
                                .checkbox(&mut override_extra, "Language server extra paths")
                                .on_hover_text("Override extra paths for this workspace")
                                .changed()
                            {
                                self.workspace_settings_draft.lsp_extra_paths = if override_extra {
                                    Some(self.settings_draft.lsp.extra_paths.clone())
                                } else {
                                    None
                                };
                            }
                            if let Some(extra) = self.workspace_settings_draft.lsp_extra_paths.as_mut() {
                                let response = ui.add(
                                    egui::TextEdit::multiline(extra)
                                        .desired_rows(3)
                                        .desired_width(460.0)
                                        .hint_text("libs\nexternal/stubs"),
                                );
                                let current = extra.clone();
                                add_text_edit_context_menu(&response, ui.ctx(), &current);
                            } else {
                                ui.label(
                                    RichText::new("Extra paths: inherited from global settings")
                                        .small()
                                        .color(self.palette.muted),
                                );
                            }
                            let mut override_server =
                                self.workspace_settings_draft.lsp_server_settings.is_some();
                            if ui
                                .checkbox(&mut override_server, "Per-server settings (JSON)")
                                .on_hover_text("Override language server settings for this workspace")
                                .changed()
                            {
                                self.workspace_settings_draft.lsp_server_settings = if override_server {
                                    Some(self.settings_draft.lsp.server_settings.clone())
                                } else {
                                    None
                                };
                            }
                            if let Some(settings_text) =
                                self.workspace_settings_draft.lsp_server_settings.as_mut()
                            {
                                let response = ui.add(
                                    egui::TextEdit::multiline(settings_text)
                                        .desired_rows(4)
                                        .desired_width(460.0)
                                        .code_editor()
                                        .hint_text("{\"rust-analyzer\": {\"checkOnSave\": true}}"),
                                );
                                let current = settings_text.clone();
                                add_text_edit_context_menu(&response, ui.ctx(), &current);
                                ui.label(
                                    RichText::new("Workspace JSON is merged over the global server settings.")
                                        .small()
                                        .color(self.palette.muted),
                                );
                            } else {
                                ui.label(
                                    RichText::new("Per-server settings: inherited from global settings")
                                        .small()
                                        .color(self.palette.muted),
                                );
                            }
                            ui.separator();
                            let global_ai = self.settings_draft.ai.clone();
                            let mut ai_overrides = self.workspace_settings_draft.ai.is_some();
                            if ui
                                .checkbox(&mut ai_overrides, "AI overrides")
                                .on_hover_text("Override AI provider, model, and privacy settings for this workspace")
                                .changed()
                            {
                                self.workspace_settings_draft.ai = if ai_overrides {
                                    Some(settings::WorkspaceAiOverrides::default())
                                } else {
                                    None
                                };
                            }
                            if let Some(ai) = self.workspace_settings_draft.ai.as_mut() {
                                ui.horizontal_wrapped(|ui| {
                                    let mut enabled = ai.provider.is_some();
                                    if ui.checkbox(&mut enabled, "Provider").changed() {
                                        ai.provider = enabled.then_some(global_ai.provider);
                                    }
                                    if let Some(value) = ai.provider.as_mut() {
                                        egui::ComboBox::from_id_salt("workspace-ai-provider")
                                            .selected_text(value.label())
                                            .show_ui(ui, |ui| {
                                                for provider in [
                                                    settings::AiProvider::GitHubCopilot,
                                                    settings::AiProvider::Qoder,
                                                    settings::AiProvider::CustomCommand,
                                                    settings::AiProvider::OpenAiCompatible,
                                                    settings::AiProvider::LocalServer,
                                                ] {
                                                    ui.selectable_value(value, provider, provider.label());
                                                }
                                            });
                                    }
                                });
                                ui.horizontal(|ui| {
                                    let mut enabled = ai.endpoint.is_some();
                                    if ui.checkbox(&mut enabled, "Endpoint").changed() {
                                        ai.endpoint = enabled.then(|| global_ai.endpoint.clone());
                                    }
                                    if let Some(value) = ai.endpoint.as_mut() {
                                        ui.text_edit_singleline(value);
                                    }
                                });
                                ui.horizontal(|ui| {
                                    let mut enabled = ai.local_endpoint.is_some();
                                    if ui.checkbox(&mut enabled, "Local endpoint").changed() {
                                        ai.local_endpoint =
                                            enabled.then(|| global_ai.local_endpoint.clone());
                                    }
                                    if let Some(value) = ai.local_endpoint.as_mut() {
                                        ui.text_edit_singleline(value);
                                    }
                                });
                                ui.horizontal(|ui| {
                                    let mut enabled = ai.model.is_some();
                                    if ui.checkbox(&mut enabled, "Model").changed() {
                                        ai.model = enabled.then(|| global_ai.model.clone());
                                    }
                                    if let Some(value) = ai.model.as_mut() {
                                        ui.text_edit_singleline(value);
                                    }
                                });
                                ui.horizontal(|ui| {
                                    let mut enabled = ai.local_model.is_some();
                                    if ui.checkbox(&mut enabled, "Local model").changed() {
                                        ai.local_model =
                                            enabled.then(|| global_ai.local_model.clone());
                                    }
                                    if let Some(value) = ai.local_model.as_mut() {
                                        ui.text_edit_singleline(value);
                                    }
                                });
                                ui.horizontal(|ui| {
                                    let mut enabled = ai.temperature.is_some();
                                    if ui.checkbox(&mut enabled, "Temperature").changed() {
                                        ai.temperature =
                                            enabled.then_some(global_ai.temperature);
                                    }
                                    if let Some(value) = ai.temperature.as_mut() {
                                        ui.add(
                                            egui::Slider::new(value, 0.0..=2.0)
                                                .fixed_decimals(1),
                                        );
                                    }
                                });
                                ui.horizontal(|ui| {
                                    let mut enabled = ai.context_tokens.is_some();
                                    if ui.checkbox(&mut enabled, "Context tokens").changed() {
                                        ai.context_tokens =
                                            enabled.then_some(global_ai.context_tokens);
                                    }
                                    if let Some(value) = ai.context_tokens.as_mut() {
                                        ui.add(
                                            egui::DragValue::new(value)
                                                .range(2_000..=120_000)
                                                .speed(250),
                                        );
                                    }
                                });
                                ui.horizontal(|ui| {
                                    let mut enabled = ai.max_tokens.is_some();
                                    if ui.checkbox(&mut enabled, "Max output tokens").changed() {
                                        ai.max_tokens = enabled.then_some(global_ai.max_tokens);
                                    }
                                    if let Some(value) = ai.max_tokens.as_mut() {
                                        ui.add(
                                            egui::DragValue::new(value)
                                                .range(128..=64_000)
                                                .speed(128),
                                        );
                                    }
                                });
                                for (label, field, global) in [
                                    ("Local-only mode", &mut ai.local_only, global_ai.local_only),
                                    (
                                        "Redact secrets",
                                        &mut ai.redact_secrets,
                                        global_ai.redact_secrets,
                                    ),
                                    (
                                        "AI memory opt-in",
                                        &mut ai.memory_opt_in,
                                        global_ai.memory_opt_in,
                                    ),
                                    (
                                        "Inline ghost completion",
                                        &mut ai.inline_completion,
                                        global_ai.inline_completion,
                                    ),
                                ] {
                                    let mut enabled = field.is_some();
                                    if ui.checkbox(&mut enabled, label).changed() {
                                        *field = enabled.then_some(global);
                                    }
                                    if let Some(value) = field.as_mut() {
                                        ui.checkbox(value, "Enabled");
                                    }
                                }
                                let mut enabled = ai.excluded_paths.is_some();
                                if ui.checkbox(&mut enabled, "Excluded paths").changed() {
                                    ai.excluded_paths =
                                        enabled.then(|| global_ai.excluded_paths.clone());
                                }
                                if let Some(value) = ai.excluded_paths.as_mut() {
                                    ui.add(
                                        egui::TextEdit::multiline(value)
                                            .desired_rows(2)
                                            .desired_width(420.0)
                                            .hint_text(".env\nsecrets/**"),
                                    );
                                }
                            }
                        });
                    } else {
                        ui.label("Open a workspace folder to configure per-workspace overrides.");
                    }
                    }
                    if section(7, &section_labels[7], "terminal shell powershell cmd bash wsl working directory profile scrollback font cursor bell copy select right click paste regex integration wsl remote") {
                        self.show_settings_terminal_ui(ui);
                    }
                    if section(8, &section_labels[8], "files autosave watcher external reload backups history version large file safety chord") {
                        self.show_settings_safety(ui);
                    }
                    if section(9, &section_labels[9], "layout preset explorer dock docking panels right order panel order activity bar menu bar compact title bar traffic lights status bar status items icon icons icon theme mapping badges visibility theme preview theme editor import export file icons downloaded icon themes") || icon_theme_search_match {
                        self.show_settings_ui_icons(ui);
                    }
                    if section(10, &section_labels[10], "languages language per-language tab size word wrap rulers formatter diagnostics format on save extension language override") {
                        self.show_settings_languages(ui);
                    }
                    if section(11, &section_labels[11], "accessibility focus keyboard motion animation scale zoom language locale rtl high contrast color blind diagnostics palette reduced motion") {
                        self.show_settings_accessibility(ui);
                    }
                    if section(12, &section_labels[12], "diagnostics logs logging rotation crash dump upload bundle export update channel stable beta development dev commits source repository build cargo git branch commit cancel progress log check test restore rollback manifest signature restart shell association open with") {
                        self.show_settings_release(ui);
                    }
                                });
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                let save_button = egui::Button::new(
                                    RichText::new(crate::i18n::t("settings.save"))
                                        .strong()
                                        .color(self.palette.bg),
                                )
                                .fill(self.palette.accent)
                                .stroke(egui::Stroke::new(1.0, self.palette.accent))
                                .corner_radius(egui::CornerRadius::same(7))
                                .min_size(egui::Vec2::new(116.0, 28.0));
                                if ui.add(save_button).clicked() {
                                    save = true;
                                }
                                let close_label = crate::i18n::t("settings.close");
                                if topbar_action_button(ui, &close_label, false, &self.palette).clicked() {
                                    close_clicked = true;
                                }
                            });
                        },
                    );
                });
                });
            });
        if close_clicked {
            visible = false;
        }
        if import_clicked && self.open_settings_import() {
            self.settings_binding_drafts.clear();
            let imported = self.status.clone();
            self.status = match self.apply_config_visuals_and_fonts(&ctx) {
                Some(error) => format!("{imported}; could not load fallback fonts: {error}"),
                None => imported,
            };
        }
        if export_clicked {
            self.export_settings();
        }
        if save {
            let previous_lsp = self.config.lsp.clone();
            let previous_python = self.config.python.clone();
            self.settings_draft.migrate();
            if let Some(error) = validate_settings_draft(
                &self.settings_draft,
                &self.workspace_settings_draft,
            ) {
                self.status = error.to_owned();
            } else if let Some(directory) = self.config_dir.as_deref() {
                match save_editor_config(directory, &self.settings_draft) {
                    Ok(()) => {
                        self.base_config = self.settings_draft.clone();
                        let workspace_root = self.workspace.root().map(Path::to_path_buf);
                        let workspace_result = match workspace_root.as_deref() {
                            Some(root) => settings::save_workspace_settings(
                                root,
                                &self.workspace_settings_draft,
                            ),
                            None => Ok(()),
                        };
                        let apply = |editor: &mut Self| {
                            editor.apply_effective_config();
                            let font_error = editor.apply_config_visuals_and_fonts(&ctx);
                            if editor.config.lsp != previous_lsp
                                || editor.config.python != previous_python
                            {
                                editor.sync_lsp_document();
                            }
                            font_error
                        };
                        match workspace_result {
                            Ok(()) => {
                                if let Some(root) = workspace_root.as_deref() {
                                    self.workspace_settings = self.workspace_settings_draft.clone();
                                    self.set_root_workspace_settings(
                                        root,
                                        self.workspace_settings_draft.clone(),
                                    );
                                }
                                let font_error = apply(self);
                                self.status = match font_error {
                                    Some(error) => {
                                        format!("Settings saved; could not load fallback fonts: {error}")
                                    }
                                    None => "Settings saved".to_owned(),
                                };
                                visible = false;
                            }
                            Err(error) => {
                                let font_error = apply(self);
                                self.status = match font_error {
                                    Some(font_error) => format!(
                                        "Could not save workspace settings: {error}; could not load fallback fonts: {font_error}"
                                    ),
                                    None => format!("Could not save workspace settings: {error}"),
                                };
                            }
                        }
                    }
                    Err(error) => self.status = format!("Could not save settings: {error}"),
                }
            } else {
                self.status = "Settings directory is unavailable".to_owned();
            }
        }
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        }
        self.settings_open = visible;
        if !visible {
            self.settings_binding_drafts.clear();
            if self.settings_preview_palette_active {
                self.settings_preview_palette_active = false;
                self.apply_effective_config();
                let _ = self.apply_config_visuals_and_fonts(ctx);
            }
        }
    }

    fn apply_config_visuals_and_fonts(&mut self, ctx: &egui::Context) -> Option<String> {
        let (theme, palette) = {
            let manifests = self.active_extension_manifests();
            (effective_theme_choice(&self.config, &manifests), self.palette)
        };
        apply_palette_visuals(ctx, theme, palette);
        let scale = self.config.ui.ui_scale.clamp(0.75, 2.0);
        if (ctx.zoom_factor() - scale).abs() > 0.001 {
            ctx.set_zoom_factor(scale);
        }
        crate::i18n::configure(&self.config.ui.locale, self.config_dir.as_deref());
        if let Some(directory) = self.config_dir.as_deref() {
            crate::platform::logging::update_rotation(
                u64::from(self.config.diagnostics.log_max_kb).saturating_mul(1024),
                self.config.diagnostics.log_keep_files as usize,
            );
            let endpoint = self.config.diagnostics.upload_endpoint.trim();
            crate::platform::crash::configure(
                directory,
                self.config.diagnostics.local_crash_dumps,
                self.config.diagnostics.upload_opt_in,
                (!endpoint.is_empty()).then_some(endpoint),
            );
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(
            !self.config.ui.title_bar.is_custom(),
        ));
        configure_windows_fonts(ctx, &self.config.font_fallbacks, self.config.font_ligatures).err()
    }

    fn show_settings_accessibility(&mut self, ui: &mut egui::Ui) {
        settings_heading(ui, "Display and scaling", &self.palette);
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::i18n::t("settings.font_scale"));
            ui.add(
                egui::Slider::new(&mut self.settings_draft.ui.ui_scale, 0.75..=2.0)
                    .custom_formatter(|value, _| format!("{:.0}%", value * 100.0)),
            );
            ui.label(
                RichText::new("Applied to the whole interface when settings are saved.")
                    .small()
                    .color(self.palette.muted),
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::i18n::t("settings.locale"));
            let selected = crate::i18n::normalize_locale(&self.settings_draft.ui.locale);
            egui::ComboBox::from_id_salt("settings-locale")
                .selected_text(
                    crate::i18n::SUPPORTED_LOCALES
                        .iter()
                        .find(|(code, _)| *code == selected)
                        .map(|(_, label)| (*label).to_owned())
                        .unwrap_or_else(|| selected.clone()),
                )
                .width(220.0)
                .show_ui(ui, |ui| {
                    for (code, label) in crate::i18n::SUPPORTED_LOCALES {
                        ui.selectable_value(
                            &mut self.settings_draft.ui.locale,
                            (*code).to_owned(),
                            *label,
                        );
                    }
                });
            if crate::i18n::is_rtl_locale(&self.settings_draft.ui.locale) {
                ui.label(
                    RichText::new("Right-to-left preview: main shell chrome (menus, toolbars, activity bar, panel sides, status bar) and Settings navigation mirror their layout. Code, terminal output, Markdown preview, custom-painted tree/list rows, and most standalone dialogs remain left-to-right. egui does not yet shape bidirectional text, so mixed-direction strings may not display in perfect reading order.")
                        .small()
                        .color(self.palette.muted),
                );
            }
        });
        ui.separator();
        settings_heading(ui, "Diagnostic colors and contrast", &self.palette);
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::i18n::t("settings.color_blind_palette"));
            for mode in settings::ColorBlindMode::ALL {
                ui.selectable_value(
                    &mut self.settings_draft.ui.color_blind_palette,
                    mode,
                    mode.label(),
                );
            }
        });
        ui.label(
            RichText::new("High-contrast themes use the same accent focus ring and readable diagnostic colors.")
                .small()
                .color(self.palette.muted),
        );
        ui.separator();
        settings_heading(ui, "Motion and animations", &self.palette);
        ui.checkbox(
            &mut self.settings_draft.reduced_motion,
            crate::i18n::t("settings.reduced_motion"),
        );
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(!self.settings_draft.reduced_motion, |ui| {
                ui.checkbox(&mut self.settings_draft.smooth_scroll, "Smooth scrolling");
                ui.checkbox(&mut self.settings_draft.smooth_caret, "Smooth cursor motion");
                ui.checkbox(&mut self.settings_draft.cursor_blink, "Blinking cursor");
            });
        });
        ui.label(
            RichText::new("Keyboard focus rings are shown on buttons, settings navigation, and custom controls.")
                .small()
                .color(self.palette.muted),
        );
    }

    fn show_settings_release(&mut self, ui: &mut egui::Ui) {
        let release_status = self.release_status.clone();
        settings_heading(ui, "Diagnostics and logging", &self.palette);
        ui.checkbox(
            &mut self.settings_draft.diagnostics.local_crash_dumps,
            "Write local crash dumps",
        );
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(
                &mut self.settings_draft.diagnostics.upload_opt_in,
                "Upload crash reports (opt-in)",
            );
            ui.add(
                egui::TextEdit::singleline(
                    &mut self.settings_draft.diagnostics.upload_endpoint,
                )
                .hint_text("https://crash.example.com/upload")
                .desired_width(260.0),
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Log rotation size (KB)");
            ui.add(
                egui::DragValue::new(&mut self.settings_draft.diagnostics.log_max_kb)
                    .range(16..=65_536),
            );
            ui.label("Log files kept");
            ui.add(
                egui::DragValue::new(&mut self.settings_draft.diagnostics.log_keep_files)
                    .range(1..=50),
            );
        });
        ui.horizontal_wrapped(|ui| {
            if topbar_action_button(
                ui,
                &crate::i18n::t("settings.copy_diagnostics"),
                false,
                &self.palette,
            )
            .clicked()
            {
                self.copy_diagnostics(ui.ctx());
            }
            if topbar_action_button(
                ui,
                &crate::i18n::t("settings.export_diagnostics"),
                false,
                &self.palette,
            )
            .clicked()
            {
                self.export_diagnostics_bundle();
            }
        });
        ui.separator();
        settings_heading(ui, "Updates", &self.palette);
        ui.horizontal_wrapped(|ui| {
            ui.label("Update channel");
            for channel in crate::platform::updater::UpdateChannel::all() {
                ui.selectable_value(
                    &mut self.settings_draft.updates.channel,
                    channel,
                    channel.label(),
                );
            }
            ui.label(
                RichText::new(format!(
                    "Current version: {}",
                    crate::platform::updater::current_version()
                ))
                .small()
                .color(self.palette.muted),
            );
        });
        let development_channel = self.settings_draft.updates.channel
            == crate::platform::updater::UpdateChannel::Development;
        if development_channel {
            ui.label(
                RichText::new(
                    "Development mode checks commits in your local Nova source checkout, optionally checks out a branch or specific commit, builds the x64 executable with Cargo, and stages it for installation on restart. Requires Git and Cargo; no release artifact is downloaded.",
                )
                .small()
                .color(self.palette.muted),
            );
            ui.horizontal_wrapped(|ui| {
                ui.label("Source repository");
                let hint = crate::platform::updater::default_development_repository();
                let hint = if hint.is_empty() {
                    "Path to the Nova source checkout".to_owned()
                } else {
                    format!("Auto: {hint}")
                };
                ui.add(
                    egui::TextEdit::singleline(
                        &mut self.settings_draft.updates.development_repository,
                    )
                    .hint_text(hint)
                    .desired_width(420.0),
                );
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Branch");
                let branch_hint = if self.development_current_branch.is_empty() {
                    "Blank = current branch".to_owned()
                } else {
                    format!("Blank = current branch ({})", self.development_current_branch)
                };
                ui.add(
                    egui::TextEdit::singleline(
                        &mut self.settings_draft.updates.development_branch,
                    )
                    .hint_text(branch_hint)
                    .desired_width(200.0),
                );
                if !self.development_branches.is_empty() {
                    let selected_branch = self
                        .settings_draft
                        .updates
                        .development_branch
                        .trim()
                        .to_owned();
                    egui::ComboBox::from_id_salt("development-branch-picker")
                        .selected_text(if selected_branch.is_empty() {
                            "Current branch".to_owned()
                        } else {
                            selected_branch
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut self.settings_draft.updates.development_branch,
                                String::new(),
                                "Current branch",
                            );
                            for branch in &self.development_branches {
                                ui.selectable_value(
                                    &mut self.settings_draft.updates.development_branch,
                                    branch.clone(),
                                    branch,
                                );
                            }
                        });
                }
                if !self.development_current_branch.is_empty() {
                    ui.label(
                        RichText::new(format!(
                            "Current: {}",
                            self.development_current_branch
                        ))
                        .small()
                        .color(self.palette.muted),
                    );
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Specific commit");
                ui.add(
                    egui::TextEdit::singleline(
                        &mut self.settings_draft.updates.development_commit,
                    )
                    .hint_text("Blank = branch head; click a commit below or type a hash/ref")
                    .desired_width(360.0),
                );
                if !self.settings_draft.updates.development_commit.trim().is_empty()
                    && topbar_action_button(ui, "Clear commit", false, &self.palette).clicked()
                {
                    self.settings_draft.updates.development_commit.clear();
                }
            });
            let running = self.dev_build_rx.is_some();
            let busy = self.update_task_running();
            let previous_available = self.has_previous_development_build();
            let mut check_commits = false;
            let mut add_commits = false;
            let mut cancel_build = false;
            let mut restore_previous = false;
            let mut restart = false;
            ui.horizontal_wrapped(|ui| {
                if topbar_action_button(ui, "Check commits", false, &self.palette).clicked()
                    && !busy
                {
                    check_commits = true;
                }
                if topbar_action_button(
                    ui,
                    "Add commits & build",
                    false,
                    &self.palette,
                )
                .clicked()
                    && !busy
                {
                    add_commits = true;
                }
                if topbar_action_button(ui, "Cancel build", running, &self.palette).clicked()
                    && running
                {
                    cancel_build = true;
                }
                if topbar_action_button(
                    ui,
                    &crate::i18n::t("settings.restart_update"),
                    false,
                    &self.palette,
                )
                .clicked()
                {
                    restart = true;
                }
                if topbar_action_button(
                    ui,
                    "Restore previous build",
                    previous_available && !busy,
                    &self.palette,
                )
                .clicked()
                    && previous_available
                    && !busy
                {
                    restore_previous = true;
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(
                    &mut self.settings_draft.updates.development_check,
                    "Run cargo check before building",
                );
                ui.checkbox(
                    &mut self.settings_draft.updates.development_test,
                    "Run cargo test before staging",
                );
            });
            if check_commits {
                let updates = self.settings_draft.updates.clone();
                self.start_development_commit_check_with(&updates);
            }
            if add_commits {
                let updates = self.settings_draft.updates.clone();
                self.start_development_update_with(&updates);
            }
            if cancel_build {
                self.cancel_development_build();
            }
            if restore_previous {
                self.restore_previous_development_build();
            }
            if restart {
                self.restart_to_install_update(ui.ctx());
            }
            ui.checkbox(
                &mut self.settings_draft.updates.auto_check,
                "Check for commits automatically (startup and periodically)",
            );
            if let Some((step, total, label)) = self.development_build_progress.as_ref() {
                ui.label(RichText::new(format!("{label} ({step}/{total})")).strong());
                let progress = if *total == 0 {
                    0.0
                } else {
                    (*step as f32 / *total as f32).clamp(0.0, 1.0)
                };
                ui.add(egui::ProgressBar::new(progress).desired_width(420.0));
            } else if running {
                ui.label(
                    RichText::new("Starting development build...")
                        .small()
                        .color(self.palette.muted),
                );
            }
            if !self.development_build_log.is_empty() {
                let mut clear_log = false;
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Build log").strong());
                    if topbar_action_button(ui, "Clear log", false, &self.palette).clicked() {
                        clear_log = true;
                    }
                });
                egui::ScrollArea::vertical()
                    .id_salt("development-build-log")
                    .max_height(220.0)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for line in &self.development_build_log {
                            ui.label(
                                RichText::new(line)
                                    .monospace()
                                    .small()
                                    .color(self.palette.text),
                            );
                        }
                    });
                if clear_log {
                    self.development_build_log.clear();
                }
            }
            if !self.development_commits.is_empty() {
                let mut selected_commit: Option<String> = None;
                ui.label(
                    RichText::new(format!(
                        "New commits ({}):",
                        self.development_commits.len()
                    ))
                    .strong(),
                );
                ui.label(
                    RichText::new("Click a commit to target it, or leave Specific commit blank to build the branch head.")
                        .small()
                        .color(self.palette.muted),
                );
                egui::ScrollArea::vertical()
                    .id_salt("development-commits")
                    .max_height(150.0)
                    .show(ui, |ui| {
                        let selected = self
                            .settings_draft
                            .updates
                            .development_commit
                            .trim()
                            .to_owned();
                        for commit in &self.development_commits {
                            let is_selected = !selected.is_empty()
                                && (selected.eq_ignore_ascii_case(&commit.hash)
                                    || selected.eq_ignore_ascii_case(&commit.short_hash));
                            let response = ui.selectable_label(
                                is_selected,
                                RichText::new(format!(
                                    "{} {} - {}",
                                    commit.short_hash, commit.subject, commit.author
                                ))
                                .small()
                                .color(self.palette.text),
                            );
                            if response.clicked() {
                                selected_commit = Some(commit.hash.clone());
                            }
                            response.on_hover_text(format!("{}\n{}", commit.hash, commit.date));
                        }
                    });
                if let Some(hash) = selected_commit {
                    self.settings_draft.updates.development_commit = hash;
                }
            }
        } else {
            ui.label(
                RichText::new(format!(
                    "By default Nova checks GitHub Releases ({}) for a newer x64 release, verifies SHA256SUMS.txt, and stages it for automatic installation on the next restart.",
                    crate::platform::updater::GITHUB_REPOSITORY
                ))
                .small()
                .color(self.palette.muted),
            );
            ui.collapsing("Custom signed update manifest (optional)", |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Manifest URL");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.settings_draft.updates.manifest_url)
                            .hint_text("Leave blank to use GitHub Releases")
                            .desired_width(360.0),
                    );
                });
                ui.label(
                    "Trusted update signing keys (one 64-character hex Ed25519 public key per line)",
                );
                let mut keys_text = self
                    .settings_draft
                    .updates
                    .trusted_public_keys
                    .join("\n");
                let keys_response = ui.add(
                    egui::TextEdit::multiline(&mut keys_text)
                        .desired_rows(3)
                        .desired_width(f32::INFINITY),
                );
                if keys_response.changed() {
                    self.settings_draft.updates.trusted_public_keys = keys_text
                        .lines()
                        .map(str::trim)
                        .filter(|line| !line.is_empty())
                        .map(str::to_owned)
                        .collect();
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(
                    &mut self.settings_draft.updates.auto_check,
                    "Check for updates automatically (startup and periodically)",
                );
                if topbar_action_button(
                    ui,
                    &crate::i18n::t("settings.check_updates"),
                    false,
                    &self.palette,
                )
                .clicked()
                {
                    let updates = self.settings_draft.updates.clone();
                    self.start_update_check_with(&updates);
                }
                if topbar_action_button(
                    ui,
                    &crate::i18n::t("settings.restart_update"),
                    false,
                    &self.palette,
                )
                .clicked()
                {
                    self.restart_to_install_update(ui.ctx());
                }
            });
        }
        if let Some(line) = self.update_status_line() {
            ui.label(RichText::new(line).small().color(self.palette.muted));
        } else if !release_status.trim().is_empty() {
            ui.label(RichText::new(release_status).small().color(self.palette.muted));
        }
        ui.separator();
        settings_heading(ui, "Windows shell integration", &self.palette);
        ui.horizontal_wrapped(|ui| {
            if topbar_action_button(
                ui,
                &crate::i18n::t("settings.register_shell"),
                false,
                &self.palette,
            )
            .clicked()
            {
                self.register_shell_integration();
            }
            if topbar_action_button(
                ui,
                &crate::i18n::t("settings.unregister_shell"),
                false,
                &self.palette,
            )
            .clicked()
            {
                self.unregister_shell_integration();
            }
        });
        ui.label(
            RichText::new("Registers per-user file associations, Start menu/taskbar shortcuts, jump list recent files, and Open with Nova.")
                .small()
                .color(self.palette.muted),
        );
    }

    fn show_settings_toolbar(
        &mut self,
        ui: &mut egui::Ui,
        import_clicked: &mut bool,
        export_clicked: &mut bool,
    ) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::new(6.0, 4.0);
            let field_width = (ui.available_width() - 200.0).clamp(160.0, 430.0);
            egui::Frame::NONE
                .fill(self.palette.bg)
                .stroke(egui::Stroke::new(1.0, self.palette.border))
                .corner_radius(egui::CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(9, 4))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.horizontal(|ui| {
                        let (icon_rect, _) = ui.allocate_exact_size(
                            egui::Vec2::new(14.0, 18.0),
                            egui::Sense::hover(),
                        );
                        let icon_center = Pos2::new(icon_rect.left() + 4.5, icon_rect.center().y - 1.0);
                        let icon_stroke = egui::Stroke::new(1.3, self.palette.muted);
                        ui.painter().circle_stroke(icon_center, 3.5, icon_stroke);
                        ui.painter().line_segment(
                            [
                                Pos2::new(icon_center.x + 2.6, icon_center.y + 2.6),
                                Pos2::new(icon_center.x + 5.8, icon_center.y + 5.8),
                            ],
                            icon_stroke,
                        );
                        let response = ui.add(
                            egui::TextEdit::singleline(&mut self.settings_search)
                                .frame(egui::Frame::NONE)
                                .hint_text(crate::i18n::t("settings.search_hint"))
                                .desired_width((field_width - 58.0).max(120.0)),
                        );
                        add_text_edit_context_menu(
                            &response,
                            ui.ctx(),
                            &self.settings_search,
                        );
                        if !self.settings_search.is_empty()
                            && ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("×").color(self.palette.muted),
                                    )
                                    .frame(false)
                                    .min_size(egui::Vec2::splat(18.0)),
                                )
                                .on_hover_text("Clear search")
                                .clicked()
                        {
                            self.settings_search.clear();
                        }
                    });
                });
            ui.with_layout(rtl_end_layout(), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.add_space(4.0);
                let export_label = crate::i18n::t("settings.export_json");
                if topbar_action_button(ui, &export_label, false, &self.palette).clicked() {
                    *export_clicked = true;
                }
                let import_label = crate::i18n::t("settings.import_json");
                if topbar_action_button(ui, &import_label, false, &self.palette).clicked() {
                    *import_clicked = true;
                }
            });
        });
    }

    fn show_settings_general(&mut self, ui: &mut egui::Ui) {
        settings_heading(ui, "Editing", &self.palette);
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.settings_draft.word_wrap, "Word wrap");
            ui.add(
                egui::Slider::new(&mut self.settings_draft.indent_size, 1..=8)
                    .text("Indentation (spaces)"),
            );
            ui.checkbox(
                &mut self.settings_draft.format_on_save,
                "Format on save (requires a language server)",
            );
            ui.checkbox(
                &mut self.settings_draft.lsp.format_on_type,
                "Format on type",
            );
            ui.checkbox(
                &mut self.settings_draft.lsp.format_on_paste,
                "Format on paste",
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.settings_draft.inlay_hints, "Inlay hints");
            ui.checkbox(&mut self.settings_draft.vim_mode, "Vim editing mode");
        });
        ui.separator();
        settings_heading(ui, "Editor appearance and motion", &self.palette);
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.settings_draft.breadcrumbs, "Breadcrumbs");
            ui.checkbox(&mut self.settings_draft.indent_guides, "Indentation guides");
            ui.checkbox(&mut self.settings_draft.minimap, "Minimap / overview ruler");
            ui.checkbox(&mut self.settings_draft.sticky_scroll, "Sticky scroll");
        });
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.settings_draft.smooth_scroll, "Smooth scrolling");
            ui.checkbox(&mut self.settings_draft.smooth_caret, "Smooth cursor motion");
            ui.checkbox(&mut self.settings_draft.cursor_blink, "Blinking cursor");
            ui.checkbox(&mut self.settings_draft.reduced_motion, "Reduced motion");
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Cursor style");
            for style in [
                settings::CursorStyle::Block,
                settings::CursorStyle::Line,
                settings::CursorStyle::Underline,
            ] {
                ui.selectable_value(
                    &mut self.settings_draft.cursor_style,
                    style,
                    style.label(),
                );
            }
        });
        ui.label("Reduced motion disables smooth scrolling, smooth cursor motion and cursor blinking.");
        ui.separator();
        settings_heading(ui, "Autosave and recovery", &self.palette);
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.settings_draft.autosave, "Autosave");
            ui.add(
                egui::DragValue::new(&mut self.settings_draft.autosave_interval_secs)
                    .range(1..=86400)
                    .prefix("Interval (seconds): "),
            );
        });
    }

    fn show_settings_appearance(&mut self, ui: &mut egui::Ui) {
        let theme_options: Vec<(String, String, String)> = {
            let manifests = self.active_extension_manifests();
            let mut options = Vec::new();
            for manifest in manifests {
                for theme in &manifest.contributes.themes {
                    options.push((
                        format!("{}:{}", manifest.id(), theme.id),
                        if theme.label.trim().is_empty() {
                            theme.id.clone()
                        } else {
                            theme.label.clone()
                        },
                        manifest.display_name(),
                    ));
                }
            }
            options
        };
        settings_heading(ui, "Theme", &self.palette);
        ui.horizontal_wrapped(|ui| {
            for theme in ThemeChoice::ALL {
                ui.selectable_value(&mut self.settings_draft.theme, theme, theme.label());
            }
        });
        ui.horizontal(|ui| {
            ui.label("Extension color theme");
            let selected_label = if self.settings_draft.ui.theme_extension.trim().is_empty() {
                "Base theme".to_owned()
            } else {
                theme_options
                    .iter()
                    .find(|(id, _, _)| id == self.settings_draft.ui.theme_extension.trim())
                    .map(|(_, label, extension)| format!("{label} — {extension}"))
                    .unwrap_or_else(|| {
                        format!(
                            "{} (not available)",
                            self.settings_draft.ui.theme_extension.trim()
                        )
                    })
            };
            egui::ComboBox::from_id_salt("settings-theme-extension")
                .selected_text(selected_label)
                .width(260.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut self.settings_draft.ui.theme_extension,
                        String::new(),
                        "Base theme",
                    );
                    for (id, label, extension) in &theme_options {
                        ui.selectable_value(
                            &mut self.settings_draft.ui.theme_extension,
                            id.clone(),
                            format!("{label} — {extension}"),
                        );
                    }
                });
        });
        if theme_options.is_empty() {
            ui.label(
                RichText::new(
                    "No extension color themes installed. Download a theme from Extensions > Marketplace, click Install extension in the review window, then select it here and save.",
                )
                .small()
                .color(self.palette.muted),
            );
        } else {
            ui.label(
                RichText::new(format!(
                    "{} color theme(s) available from installed extensions. Select one here and click Save settings to apply it.",
                    theme_options.len()
                ))
                .small()
                .color(self.palette.muted),
            );
        }
        let appearance_palette = self.palette;
        ui.horizontal_wrapped(|ui| {
            if ui.button("Import theme JSON...").clicked() {
                self.import_theme_draft();
            }
            if ui.button("Export theme JSON...").clicked() {
                self.export_theme_draft();
            }
            ui.label(
                RichText::new("Colors and theme changes preview live in the editor; Save settings keeps them.")
                    .small()
                    .color(appearance_palette.muted),
            );
        });
        let preview = {
            let manifests = self.active_extension_manifests();
            palette_with_extension_theme(
                self.settings_draft.theme,
                &self.settings_draft.theme_overrides,
                &self.settings_draft.ui,
                &manifests,
            )
        };
        ui.horizontal_wrapped(|ui| {
            for (name, color) in [
                ("bg", preview.bg),
                ("panel", preview.panel),
                ("text", preview.text),
                ("accent", preview.accent),
                ("keyword", preview.keyword),
                ("string", preview.string),
                ("comment", preview.comment),
                ("number", preview.number),
            ] {
                ui.colored_label(color, "■");
                ui.label(RichText::new(name).small().color(self.palette.muted));
            }
        });
        ui.separator();
        settings_heading(ui, "Whitespace and guides", &self.palette);
        ui.horizontal_wrapped(|ui| {
            ui.label("Render whitespace");
            for mode in settings::RenderWhitespace::ALL {
                ui.selectable_value(
                    &mut self.settings_draft.render_whitespace,
                    mode,
                    mode.label(),
                );
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(
                &mut self.settings_draft.render_line_endings,
                "Show line-ending markers",
            );
            ui.checkbox(&mut self.settings_draft.rainbow_brackets, "Rainbow brackets");
            ui.checkbox(
                &mut self.settings_draft.highlight_current_scope,
                "Highlight current scope",
            );
        });
        ui.horizontal(|ui| {
            ui.label("Ruler columns");
            let response = ui.add(
                egui::TextEdit::singleline(&mut self.settings_draft.rulers)
                    .hint_text("80, 120")
                    .desired_width(160.0),
            );
            add_text_edit_context_menu(&response, ui.ctx(), &self.settings_draft.rulers);
            ui.label(
                RichText::new("Comma or space separated character columns")
                    .small()
                    .color(self.palette.muted),
            );
        });
        ui.separator();
        settings_heading(ui, "Token color overrides", &self.palette);
        ui.label("Hex colors such as #ff8800 or #ff8800cc. Leave empty to use the theme color.");
        let overrides = &mut self.settings_draft.theme_overrides;
        ui.columns(2, |columns| {
            settings_color_field(&mut columns[0], "Background", &mut overrides.background);
            settings_color_field(&mut columns[0], "Foreground", &mut overrides.foreground);
            settings_color_field(&mut columns[0], "Accent / function", &mut overrides.accent);
            settings_color_field(&mut columns[0], "Selection", &mut overrides.selection);
            settings_color_field(&mut columns[0], "Gutter / muted", &mut overrides.gutter);
            settings_color_field(&mut columns[0], "Comment", &mut overrides.comment);
            settings_color_field(&mut columns[1], "Keyword", &mut overrides.keyword);
            settings_color_field(&mut columns[1], "String", &mut overrides.string);
            settings_color_field(&mut columns[1], "Number / constant", &mut overrides.number);
            settings_color_field(&mut columns[1], "Function / type", &mut overrides.function);
            settings_color_field(&mut columns[1], "Error", &mut overrides.error);
            settings_color_field(&mut columns[1], "Warning", &mut overrides.warning);
        });
        if !self.settings_draft.theme_overrides.is_empty()
            && ui.button("Clear color overrides").clicked()
        {
            self.settings_draft.theme_overrides = settings::ThemeOverrides::default();
        }
    }

    fn show_settings_typography(&mut self, ui: &mut egui::Ui) {
        ui.add(
            egui::Slider::new(&mut self.settings_draft.font_size, 10.0..=32.0).text("Font size"),
        );
        ui.add(
            egui::Slider::new(&mut self.settings_draft.line_height, 0.9..=2.4)
                .text("Line height multiplier"),
        );
        ui.horizontal(|ui| {
            ui.label("Font fallbacks");
            let response = ui.add(
                egui::TextEdit::singleline(&mut self.settings_draft.font_fallbacks)
                    .hint_text("Cascadia Mono, Consolas, Segoe UI")
                    .desired_width(320.0),
            );
            add_text_edit_context_menu(&response, ui.ctx(), &self.settings_draft.font_fallbacks);
        });
        ui.checkbox(
            &mut self.settings_draft.font_ligatures,
            "Prefer ligature-capable font shaping (when the renderer/font supports it)",
        );
        ui.label(
            RichText::new("Fonts are loaded from the Windows Fonts folder. Missing entries are skipped.")
                .small()
                .color(self.palette.muted),
        );
        ui.separator();
        settings_heading(ui, "Per-language font size", &self.palette);
        ui.label("Override the editor font size by file extension (for example py, rs, md).");
        let mut remove_key = None;
        for (extension, size) in self.settings_draft.language_font_sizes.iter_mut() {
            ui.horizontal(|ui| {
                ui.label(format!(".{extension}"));
                ui.add(egui::Slider::new(size, 6.0..=64.0).text("px"));
                if ui.small_button("Remove").clicked() {
                    remove_key = Some(extension.clone());
                }
            });
        }
        if let Some(key) = remove_key {
            self.settings_draft.language_font_sizes.remove(&key);
        }
        let mut add_override = false;
        ui.horizontal(|ui| {
            ui.label("Extension");
            let ext_response = ui.add(
                egui::TextEdit::singleline(&mut self.settings_new_language)
                    .hint_text("rs")
                    .desired_width(70.0),
            );
            add_text_edit_context_menu(&ext_response, ui.ctx(), &self.settings_new_language);
            ui.label("Size");
            ui.add(
                egui::TextEdit::singleline(&mut self.settings_new_language_size)
                    .hint_text("16")
                    .desired_width(50.0),
            );
            if ui.button("Add override").clicked() {
                add_override = true;
            }
        });
        if add_override {
            let extension = self
                .settings_new_language
                .trim()
                .trim_start_matches('.')
                .to_ascii_lowercase();
            let size = self.settings_new_language_size.trim().parse::<f32>();
            match (extension.is_empty(), size) {
                (false, Ok(size)) if (6.0..=64.0).contains(&size) => {
                    self.settings_draft
                        .language_font_sizes
                        .insert(extension, size);
                    self.settings_new_language.clear();
                    self.settings_new_language_size.clear();
                }
                _ => {
                    self.status = "Enter an extension and a font size between 6 and 64".to_owned();
                }
            }
        }
    }

    fn show_settings_keys(&mut self, ui: &mut egui::Ui) {
        let defs = command_definitions();
        let pairs: Vec<(&str, &str)> = defs
            .iter()
            .map(|definition| (definition.id, definition.default_shortcut))
            .collect();
        let conflicts = self.settings_draft.keys.conflicts(&pairs);
        let conflict_bindings: std::collections::HashSet<String> = conflicts
            .iter()
            .map(|(binding, _)| binding.clone())
            .collect();
        ui.horizontal(|ui| {
            ui.label("Chord timeout (ms)");
            ui.add(
                egui::DragValue::new(&mut self.settings_draft.chord_timeout_ms)
                    .range(200..=5000),
            );
            if ui.button("Reset all keybindings").clicked() {
                self.settings_draft.keys.reset_all();
                self.settings_binding_drafts.clear();
            }
        });
        ui.label(
            RichText::new("Bindings can be single shortcuts (Ctrl+S) or chords (Ctrl+K Ctrl+S). Leave empty to unbind.")
                .small()
                .color(self.palette.muted),
        );
        if !conflicts.is_empty() {
            let labels: std::collections::HashMap<&str, String> = defs
                .iter()
                .map(|definition| {
                    (
                        definition.id,
                        crate::i18n::command_label(definition.id, definition.label),
                    )
                })
                .collect();
            for (binding, commands) in &conflicts {
                let names = commands
                    .iter()
                    .map(|id| {
                        labels
                            .get(id.as_str())
                            .map(String::as_str)
                            .unwrap_or(id.as_str())
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                ui.colored_label(
                    Color32::from_rgb(255, 170, 60),
                    format!("Conflict on {binding}: {names}"),
                );
            }
        }
        let filter = self.settings_search.trim().to_lowercase();
        ui.separator();
        egui::Grid::new("settings-keybinding-grid")
            .striped(true)
            .num_columns(5)
            .spacing([8.0, 4.0])
            .show(ui, |ui| {
                ui.label(RichText::new("Command").strong());
                ui.label(RichText::new("Binding").strong());
                ui.label(RichText::new("Scope").strong());
                ui.label(RichText::new("Status").strong());
                ui.label(RichText::new("").strong());
                ui.end_row();
                for definition in &defs {
                    let binding = self
                        .settings_draft
                        .keys
                        .binding_for(definition.id)
                        .unwrap_or_else(|| definition.default_shortcut.to_owned());
                    let localized_label =
                        crate::i18n::command_label(definition.id, definition.label);
                    if !filter.is_empty()
                        && !definition.label.to_lowercase().contains(&filter)
                        && !localized_label.to_lowercase().contains(&filter)
                        && !definition.id.contains(&filter)
                        && !binding.to_lowercase().contains(&filter)
                    {
                        continue;
                    }
                    ui.label(localized_label);
                    let mut edited = self
                        .settings_binding_drafts
                        .get(definition.id)
                        .cloned()
                        .unwrap_or_else(|| binding.clone());
                    let response =
                        ui.add(egui::TextEdit::singleline(&mut edited).desired_width(165.0));
                    if response.changed() {
                        self.settings_binding_drafts
                            .insert(definition.id.to_owned(), edited.clone());
                        self.settings_draft.keys.set_binding(definition.id, &edited);
                    }
                    add_text_edit_context_menu(&response, ui.ctx(), &edited);
                    let mut scope = self
                        .settings_draft
                        .keys
                        .scopes
                        .get(definition.id)
                        .copied()
                        .unwrap_or(definition.scope);
                    let previous_scope = scope;
                    egui::ComboBox::from_id_salt(format!("key-scope-{}", definition.id))
                        .selected_text(scope.label())
                        .width(130.0)
                        .show_ui(ui, |ui| {
                            for option in [
                                settings::CommandScope::Global,
                                settings::CommandScope::Editor,
                                settings::CommandScope::TextInput,
                            ] {
                                if ui
                                    .selectable_label(scope == option, option.label())
                                    .clicked()
                                {
                                    scope = option;
                                }
                            }
                        });
                    if scope != previous_scope {
                        if scope == definition.scope {
                            self.settings_draft.keys.scopes.remove(definition.id);
                        } else {
                            self.settings_draft
                                .keys
                                .scopes
                                .insert(definition.id.to_owned(), scope);
                        }
                    }
                    let trimmed = edited.trim();
                    if trimmed.is_empty() {
                        ui.label(RichText::new("Unbound").small().color(self.palette.muted));
                    } else if !valid_shortcut(trimmed) {
                        ui.colored_label(ui.visuals().error_fg_color, "Invalid");
                    } else if conflict_bindings.contains(&settings::normalize_binding(trimmed)) {
                        ui.colored_label(Color32::from_rgb(255, 170, 60), "Conflict");
                    } else {
                        ui.label(RichText::new("OK").small().color(self.palette.muted));
                    }
                    if ui.small_button("Reset").clicked() {
                        self.settings_draft.keys.reset_binding(definition.id);
                        self.settings_binding_drafts.remove(definition.id);
                    }
                    ui.end_row();
                }
            });
    }

    fn show_settings_ui_icons(&mut self, ui: &mut egui::Ui) {
        let icon_themes: Vec<(String, String, String)> = {
            let manifests = self.active_extension_manifests();
            let mut themes = Vec::new();
            for manifest in manifests {
                for theme in &manifest.contributes.icon_themes {
                    themes.push((
                        format!("{}:{}", manifest.id(), theme.id),
                        if theme.label.trim().is_empty() {
                            theme.id.clone()
                        } else {
                            theme.label.clone()
                        },
                        manifest.display_name(),
                    ));
                }
            }
            themes
        };
        let mut extension_status_entries: Vec<(String, String, String)> = Vec::new();
        {
            let manifests = self.active_extension_manifests();
            for manifest in manifests {
                let id = manifest.id();
                for item in &manifest.contributes.status_bar {
                    if item.text.trim().is_empty() {
                        continue;
                    }
                    extension_status_entries.push((
                        format!("{id}:{}", item.id),
                        item.id.clone(),
                        format!("{}: {}", manifest.display_name(), item.text),
                    ));
                }
            }
        }
        settings_heading(ui, "Layout", &self.palette);
        ui.horizontal_wrapped(|ui| {
            ui.label("Preset");
            for preset in settings::LayoutPreset::ALL {
                let selected = self.settings_draft.ui.layout_preset == preset;
                if ui.selectable_label(selected, preset.label()).clicked() {
                    if preset == settings::LayoutPreset::Custom {
                        self.settings_draft.ui.layout_preset = preset;
                    } else {
                        self.settings_draft.ui.apply_preset(preset);
                    }
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(
                &mut self.settings_draft.ui.show_explorer_panel,
                "Show explorer panel",
            );
            ui.label("Explorer dock side");
            for side in settings::PanelSide::ALL {
                if ui
                    .selectable_value(
                        &mut self.settings_draft.ui.explorer_side,
                        side,
                        side.label(),
                    )
                    .changed()
                {
                    self.settings_draft.ui.layout_preset = settings::LayoutPreset::Custom;
                }
            }
        });
        ui.label(RichText::new("Right-side panel order").small().color(self.palette.muted));
        let mut move_panel: Option<(settings::RightPanel, i32)> = None;
        let order = self.settings_draft.ui.ordered_right_panels();
        for (index, panel) in order.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(panel.label());
                if index > 0 && ui.small_button("Up").clicked() {
                    move_panel = Some((*panel, -1));
                }
                if index + 1 < order.len() && ui.small_button("Down").clicked() {
                    move_panel = Some((*panel, 1));
                }
            });
        }
        if let Some((panel, delta)) = move_panel {
            self.settings_draft.ui.move_right_panel(panel, delta);
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Navigation");
            for style in settings::NavigationStyle::ALL {
                if ui
                    .selectable_value(&mut self.settings_draft.ui.navigation, style, style.label())
                    .changed()
                {
                    self.settings_draft.ui.layout_preset = settings::LayoutPreset::Custom;
                    if style == settings::NavigationStyle::MenuBar {
                        self.settings_draft.ui.menu_bar = true;
                    }
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            if ui
                .checkbox(&mut self.settings_draft.ui.compact_mode, "Compact mode")
                .changed()
            {
                self.settings_draft.ui.layout_preset = settings::LayoutPreset::Custom;
            }
            ui.checkbox(
                &mut self.settings_draft.ui.menu_bar,
                "Show native-style menu bar",
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Title bar");
            for style in settings::TitleBarStyle::ALL {
                ui.selectable_value(&mut self.settings_draft.ui.title_bar, style, style.label());
            }
            ui.label(
                RichText::new("Custom title bars render inside the app with window drag and controls.")
                    .small()
                    .color(self.palette.muted),
            );
        });
        ui.separator();
        settings_heading(ui, "Status bar", &self.palette);
        let status_bar = &mut self.settings_draft.ui.status_bar;
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut status_bar.show_language, "Language");
            ui.checkbox(&mut status_bar.show_lsp, "LSP");
            ui.checkbox(&mut status_bar.show_ts_stats, "Editor stats");
            ui.checkbox(&mut status_bar.show_git, "Git");
            ui.checkbox(&mut status_bar.show_tasks, "Tasks");
            ui.checkbox(&mut status_bar.show_tests, "Tests");
            ui.checkbox(&mut status_bar.show_debug, "Debug");
            ui.checkbox(&mut status_bar.show_cursor, "Cursor position");
            ui.checkbox(&mut status_bar.show_diagnostics, "Diagnostics");
            ui.checkbox(&mut status_bar.show_status_text, "Status message");
            ui.checkbox(&mut status_bar.show_trust, "Workspace trust");
        });
        if !extension_status_entries.is_empty() {
            ui.label(
                RichText::new("Extension status bar items")
                    .small()
                    .color(self.palette.muted),
            );
            for (qualified, raw, label) in &extension_status_entries {
                let mut visible = !status_bar.hidden_extension_items.contains(qualified)
                    && !status_bar.hidden_extension_items.contains(raw);
                if ui.checkbox(&mut visible, label).changed() {
                    if visible {
                        status_bar.hidden_extension_items.remove(qualified);
                        status_bar.hidden_extension_items.remove(raw);
                    } else {
                        status_bar.hidden_extension_items.insert(qualified.clone());
                    }
                }
            }
        }
        if ui.button("Reset status bar visibility").clicked() {
            *status_bar = settings::StatusBarConfig::default();
        }
        ui.separator();
        settings_heading(ui, "File icons", &self.palette);
        ui.horizontal_wrapped(|ui| {
            ui.label("Icon style");
            for style in settings::IconStyle::ALL {
                ui.selectable_value(&mut self.settings_draft.ui.icon_style, style, style.label());
            }
        });
        ui.horizontal(|ui| {
            ui.label("Icon theme");
            let selected_label = if self.settings_draft.ui.icon_theme.trim().is_empty() {
                "Built-in file icons".to_owned()
            } else {
                icon_themes
                    .iter()
                    .find(|(id, _, _)| id == self.settings_draft.ui.icon_theme.trim())
                    .map(|(_, label, extension)| format!("{label} — {extension}"))
                    .unwrap_or_else(|| {
                        format!("{} (not available)", self.settings_draft.ui.icon_theme.trim())
                    })
            };
            egui::ComboBox::from_id_salt("settings-icon-theme")
                .selected_text(selected_label)
                .width(250.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut self.settings_draft.ui.icon_theme,
                        String::new(),
                        "Built-in file icons",
                    );
                    for (id, label, extension) in &icon_themes {
                        ui.selectable_value(
                            &mut self.settings_draft.ui.icon_theme,
                            id.clone(),
                            format!("{label} — {extension}"),
                        );
                    }
                });
        });
        ui.label("Custom file-type icon mapping (one per line: pattern=badge)");
        let response = ui.add(
            egui::TextEdit::multiline(&mut self.settings_draft.custom_icons)
                .desired_rows(4)
                .desired_width(420.0)
                .hint_text("*.rs=RS\nDockerfile=DK\n*.sql=SQL"),
        );
        add_text_edit_context_menu(&response, ui.ctx(), &self.settings_draft.custom_icons);
        ui.label(
            RichText::new(
                "Patterns match exact names, extensions, or globs. Badges are drawn as 1-3 character labels; extension icon themes are merged after custom mappings. Extension icon themes with SVG, PNG, or font icons are rendered from the extension package. Built-in icons cover source code, web, data/config, lockfiles, Docker/Makefiles, docs, images, media, archives, fonts, binaries and shell scripts.",
            )
            .small()
            .color(self.palette.muted),
        );
        ui.horizontal_wrapped(|ui| {
            if ui.button("Import icons JSON...").clicked() {
                self.import_icon_draft();
            }
            if ui.button("Export icons JSON...").clicked() {
                self.export_icon_draft();
            }
            ui.label(
                RichText::new("Icon changes preview below; Save settings keeps them.")
                    .small()
                    .color(self.palette.muted),
            );
        });
        let mut preview_mappings = self.settings_draft.custom_icons.clone();
        let extension_icons = self
            .extensions
            .icon_mappings(&self.settings_draft.ui.icon_theme, self.workspace_trusted());
        for (pattern, badge) in extension_icons {
            if !preview_mappings.is_empty() && !preview_mappings.ends_with('\n') {
                preview_mappings.push('\n');
            }
            preview_mappings.push_str(&format!("{pattern}={badge}"));
        }
        let preview_icons = explorer::parse_custom_icons(&preview_mappings);
        let manual_preview_icons = explorer::parse_custom_icons(&self.settings_draft.custom_icons);
        let preview_style = self.settings_draft.ui.icon_style;
        let preview_palette = self.palette;
        let preview_theme = self.settings_draft.ui.icon_theme.clone();
        let workspace_trusted = self.workspace_trusted();
        self.file_icons
            .sync(ui.ctx(), &self.extensions, &preview_theme, workspace_trusted);
        ui.label(RichText::new("Icon preview").small().color(preview_palette.muted));
        ui.horizontal_wrapped(|ui| {
            for name in [
                "main.rs",
                "app.py",
                "index.ts",
                "Dockerfile",
                "README.md",
                "data.json",
            ] {
                let entry = WorkspaceEntry {
                    path: PathBuf::from(name),
                    name: name.to_owned(),
                    is_dir: false,
                };
                let (rect, _) =
                    ui.allocate_exact_size(Vec2::new(92.0, 48.0), egui::Sense::hover());
                let center = Pos2::new(rect.center().x, rect.center().y - 7.0);
                let manual_override =
                    explorer::resolve_custom_icon(&manual_preview_icons, name, false).is_some();
                let themed = if !manual_override
                    && matches!(preview_style, settings::IconStyle::Badges)
                {
                    self.file_icons.file_icon(ui.ctx(), &entry.path, name)
                } else {
                    None
                };
                let painter = ui.painter();
                if let Some(paint) = themed {
                    self.file_icons
                        .paint(painter, center, paint, preview_palette.accent, 20.0);
                } else {
                    let (icon, color) = if let Some(custom) =
                        explorer::resolve_custom_icon(&preview_icons, name, false)
                    {
                        (custom.to_owned(), preview_palette.accent)
                    } else {
                        let (icon, color) = workspace_entry_icon(&entry);
                        (icon.to_owned(), color)
                    };
                    let color = if matches!(preview_style, settings::IconStyle::Minimal) {
                        preview_palette.muted
                    } else {
                        color
                    };
                    explorer::draw_explorer_file_badge(painter, center, &icon, color);
                }
                painter.text(
                    Pos2::new(rect.center().x, rect.center().y + 15.0),
                    egui::Align2::CENTER_CENTER,
                    name,
                    egui::FontId::proportional(10.0),
                    preview_palette.muted,
                );
            }
        });
    }

    fn show_settings_languages(&mut self, ui: &mut egui::Ui) {
        ui.label(
            RichText::new(
                "Per-language overrides use file extensions as keys (for example py, rs, md) or * for all files. Create, remove, and edit them here; new languages can also be registered by extensions.",
            )
            .small()
            .color(self.palette.muted),
        );
        let default_tab = self.settings_draft.indent_size.clamp(1, 16);
        let mut remove_key: Option<String> = None;
        for (key, language) in self.settings_draft.language_settings.iter_mut() {
            ui.push_id(key.as_str(), |ui| {
                egui::Frame::NONE
                    .fill(self.palette.bg)
                    .stroke(egui::Stroke::new(1.0, self.palette.border))
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(if key == "*" {
                                    "All languages (*)".to_owned()
                                } else {
                                    format!("*.{key}")
                                })
                                .strong()
                                .color(self.palette.text),
                            );
                            if ui.small_button("Remove").clicked() {
                                remove_key = Some(key.clone());
                            }
                        });
                        ui.horizontal_wrapped(|ui| {
                            let mut tab_enabled = language.tab_size.is_some();
                            if ui.checkbox(&mut tab_enabled, "Tab size").changed() {
                                language.tab_size = if tab_enabled {
                                    Some(default_tab)
                                } else {
                                    None
                                };
                            }
                            if let Some(size) = language.tab_size.as_mut() {
                                ui.add(egui::DragValue::new(size).range(1..=16));
                            }
                            language_tristate_control(
                                ui,
                                &format!("lang-wrap-{key}"),
                                "Word wrap",
                                &mut language.word_wrap,
                            );
                            language_tristate_control(
                                ui,
                                &format!("lang-diagnostics-{key}"),
                                "Diagnostics",
                                &mut language.diagnostics,
                            );
                            language_tristate_control(
                                ui,
                                &format!("lang-format-save-{key}"),
                                "Format on save",
                                &mut language.format_on_save,
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.label("Rulers");
                            let mut rulers = language.rulers.clone().unwrap_or_default();
                            let response = ui.add(
                                egui::TextEdit::singleline(&mut rulers)
                                    .hint_text("Inherit (e.g. 80, 120)")
                                    .desired_width(150.0),
                            );
                            if response.changed() {
                                language.rulers = if rulers.trim().is_empty() {
                                    None
                                } else {
                                    Some(rulers.trim().to_owned())
                                };
                            }
                        });
                        ui.horizontal_wrapped(|ui| {
                            ui.label("Formatter");
                            let mut formatter = language.formatter.clone().unwrap_or_default();
                            let response = ui.add(
                                egui::TextEdit::singleline(&mut formatter)
                                    .hint_text("Inherit (lsp, extension, none, or id)")
                                    .desired_width(220.0),
                            );
                            if response.changed() {
                                language.formatter = if formatter.trim().is_empty() {
                                    None
                                } else {
                                    Some(formatter.trim().to_owned())
                                };
                            }
                            for preset in ["lsp", "extension", "none"] {
                                let selected = language.formatter.as_deref() == Some(preset);
                                if ui.selectable_label(selected, preset).clicked() {
                                    language.formatter = Some(preset.to_owned());
                                }
                            }
                            if language.formatter.is_some() && ui.small_button("Clear").clicked() {
                                language.formatter = None;
                            }
                        });
                    });
            });
        }
        if let Some(key) = remove_key {
            self.settings_draft.language_settings.remove(&key);
        }
        ui.add_space(6.0);
        let mut add_clicked = false;
        ui.horizontal(|ui| {
            ui.label("Add language");
            let response = ui.add(
                egui::TextEdit::singleline(&mut self.settings_new_language_key)
                    .hint_text("py, rs, md, *")
                    .desired_width(110.0),
            );
            add_text_edit_context_menu(&response, ui.ctx(), &self.settings_new_language_key);
            if ui.button("Add language").clicked() {
                add_clicked = true;
            }
        });
        if add_clicked {
            match settings::normalize_language_key(&self.settings_new_language_key) {
                Some(key) => {
                    if self.settings_draft.language_settings.contains_key(&key) {
                        self.status = format!("Language settings for `{key}` already exist");
                    } else {
                        self.settings_draft
                            .language_settings
                            .insert(key.clone(), settings::LanguageSettings::default());
                        self.settings_new_language_key.clear();
                        self.status = format!("Added language settings for `{key}`");
                    }
                }
                None => {
                    self.status = "Enter a language key such as py, rs, md or *".to_owned();
                }
            }
        }
        ui.label(
            RichText::new(
                "Formatter routing: `lsp` uses the active language server, `extension` uses an extension formatter hook, `none` disables formatting, or enter an extension id. Diagnostics off hides LSP diagnostics for matching files.",
            )
            .small()
            .color(self.palette.muted),
        );
    }

    fn show_settings_safety(&mut self, ui: &mut egui::Ui) {
        settings_heading(ui, "External files", &self.palette);
        ui.checkbox(
            &mut self.settings_draft.watch_external_files,
            "Watch open files for external changes",
        );
        ui.checkbox(
            &mut self.settings_draft.auto_reload_external,
            "Automatically reload unmodified files changed on disk",
        );
        ui.separator();
        settings_heading(ui, "Backups and local history", &self.palette);
        ui.checkbox(
            &mut self.settings_draft.backup_history,
            "Keep a backup of the previous version on every save",
        );
        ui.add(
            egui::DragValue::new(&mut self.settings_draft.backup_limit)
                .range(1..=200)
                .prefix("Backups kept per file: "),
        );
        if ui.button("Open local history for current file").clicked() {
            self.open_local_history();
        }
        ui.separator();
        settings_heading(ui, "Large files", &self.palette);
        ui.add(
            egui::DragValue::new(&mut self.settings_draft.large_file_mode_mb)
                .range(1..=1024)
                .suffix(" MB")
                .prefix("Large-file mode threshold: "),
        );
        ui.label(
            RichText::new("Large-file mode disables expensive syntax and decoration work for big documents.")
                .small()
                .color(self.palette.muted),
        );
        ui.separator();
        settings_heading(ui, "Key chords", &self.palette);
        ui.add(
            egui::DragValue::new(&mut self.settings_draft.chord_timeout_ms)
                .range(200..=5000)
                .suffix(" ms")
                .prefix("Timeout: "),
        );
    }

    pub(super) fn request_editor_action(&mut self, format: bool) {
        if format {
            match self.formatter_route() {
                FormatterRoute::Disabled => {
                    self.action_snapshot = None;
                    self.format_on_save_pending = None;
                    self.status = "Formatting is disabled for this language (formatter: none)".to_owned();
                    return;
                }
                FormatterRoute::Extension(only) => {
                    self.action_snapshot = None;
                    self.format_on_save_pending = None;
                    if let Err(error) = self.format_active_document_with_extension(only.as_deref()) {
                        self.status = format!("Format failed: {error}");
                    }
                    return;
                }
                FormatterRoute::Lsp => {}
            }
        }
        self.action_snapshot = Some(self.document_snapshot());
        self.format_on_save_pending = None;
        let sent = if format {
            let tab_size = self.active_tab_size().clamp(1, 16) as u32;
            self.request_format_with_providers(tab_size)
        } else {
            self.request_code_actions_with_providers(self.lsp_cursor_position(), None)
                || self.lsp.request_quick_fix(self.lsp_cursor_position())
        };
        if sent {
            self.status = if format {
                "Formatting document..."
            } else {
                "Finding code actions..."
            }
            .to_owned();
        } else {
            self.action_snapshot = None;
            self.status = if format
                && self.lsp.has_active_document()
                && self.lsp.capabilities().enabled_feature_count() > 0
                && !self.lsp.capabilities().formatting
            {
                "Formatting is not supported by the active language server".to_owned()
            } else {
                "This action requires an active language server".to_owned()
            };
        }
    }

    pub(super) fn request_organize_imports(&mut self) {
        self.action_snapshot = Some(self.document_snapshot());
        self.format_on_save_pending = None;
        if self.request_organize_imports_with_providers() || self.lsp.request_organize_imports() {
            self.status = "Organizing imports...".to_owned();
        } else {
            self.action_snapshot = None;
            self.status = "Organize imports requires an active language server or provider".to_owned();
        }
    }

    pub(super) fn apply_editor_action(
        &mut self,
        edits: Vec<lsp::DocumentEdit>,
    ) -> Result<usize, String> {
        if edits.is_empty() {
            self.action_snapshot = None;
            return Ok(0);
        }
        let snapshot = self.action_snapshot.take();
        self.apply_workspace_edits(edits, snapshot)
    }

    pub(super) fn show_quick_fixes(&mut self, ctx: &egui::Context) {
        let mut visible = self.quick_fixes_open;
        let mut selected = None;
        let mut keep_snapshot = false;
        let mut source_action: Option<(&'static str, &'static str)> = None;
        egui::Window::new("Code actions")
            .open(&mut visible)
            .default_size([520.0, 320.0])
            .show(ctx, |ui| {
                if self.quick_fixes.is_empty() {
                    ui.label("No code actions available at the cursor.");
                }
                for (index, action) in self.quick_fixes.iter().enumerate() {
                    let enabled = action.edits.is_ok() || action.resolvable;
                    let label = if action.kind.is_empty() {
                        action.title.clone()
                    } else {
                        format!("{}  [{}]", action.title, action.kind)
                    };
                    let response = ui.add_enabled(enabled, egui::Button::new(label));
                    if let Err(error) = &action.edits
                        && !action.resolvable
                    {
                        response.on_hover_text(error);
                    } else if response.clicked() {
                        selected = Some(index);
                    }
                }
                ui.separator();
                ui.label(RichText::new("Source actions").strong());
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Organize imports").clicked() {
                        source_action = Some(("source.organizeImports", "Organize imports"));
                    }
                    if ui.button("Fix all").clicked() {
                        source_action = Some(("source.fixAll", "Fix all"));
                    }
                    if ui.button("Refactor extract").clicked() {
                        source_action = Some(("refactor.extract", "Refactor extract"));
                    }
                });
                ui.label(
                    RichText::new("All edits are previewed before they are applied.")
                        .size(11.0)
                        .color(self.palette.muted),
                );
            });
        if let Some(index) = selected {
            if let Some(action) = self.quick_fixes.get(index).cloned() {
                if action.resolvable {
                    self.resolve_or_preview_action(&action);
                    keep_snapshot = self.action_snapshot.is_some();
                } else if action.edits.is_ok() {
                    self.resolve_or_preview_action(&action);
                }
            }
            visible = false;
        }
        if let Some((kind, label)) = source_action {
            self.request_source_action_kind(kind, label);
            keep_snapshot = self.action_snapshot.is_some();
            visible = false;
        }
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            visible = false;
        }
        if !visible && !keep_snapshot {
            self.action_snapshot = None;
            self.lsp_tools.pending_action_title = None;
        }
        self.quick_fixes_open = visible;
    }
}

fn language_tristate_control(
    ui: &mut egui::Ui,
    id: &str,
    label: &str,
    value: &mut Option<bool>,
) {
    let mut mode = match value {
        None => 0,
        Some(false) => 1,
        Some(true) => 2,
    };
    ui.label(label);
    egui::ComboBox::from_id_salt(id)
        .selected_text(match mode {
            0 => "Inherit",
            1 => "Off",
            _ => "On",
        })
        .width(78.0)
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut mode, 0, "Inherit");
            ui.selectable_value(&mut mode, 1, "Off");
            ui.selectable_value(&mut mode, 2, "On");
        });
    let next = match mode {
        0 => None,
        1 => Some(false),
        _ => Some(true),
    };
    if next != *value {
        *value = next;
    }
}

fn settings_color_field(ui: &mut egui::Ui, label: &str, slot: &mut Option<String>) {
    ui.horizontal(|ui| {
        ui.label(label);
        let mut text = slot.clone().unwrap_or_default();
        let response = ui.add(
            egui::TextEdit::singleline(&mut text)
                .hint_text("#rrggbb")
                .desired_width(95.0),
        );
        if response.changed() {
            *slot = if text.trim().is_empty() {
                None
            } else {
                Some(text.trim().to_owned())
            };
        }
        match slot.as_deref() {
            Some(value) => match settings::parse_hex_color(value) {
                Some(color) => {
                    ui.colored_label(color, "■");
                }
                None => {
                    ui.colored_label(ui.visuals().error_fg_color, "Invalid");
                }
            },
            None => {
                ui.label("");
            }
        }
    });
}
