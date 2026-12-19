use super::*;

pub(crate) fn add_text_edit_context_menu(
    response: &egui::Response,
    ctx: &egui::Context,
    text: &str,
) {
    let has_selection = egui::TextEdit::load_state(ctx, response.id)
        .and_then(|state| state.cursor.char_range())
        .is_some_and(|range| range.primary.index != range.secondary.index);
    let mut cut = false;
    let mut copy = false;
    let mut paste = false;
    let mut select_all = false;
    response.context_menu(|ui| {
        if ui
            .add_enabled(has_selection, egui::Button::new("Cut"))
            .clicked()
        {
            cut = true;
            ui.close();
        }
        if ui
            .add_enabled(has_selection, egui::Button::new("Copy"))
            .clicked()
        {
            copy = true;
            ui.close();
        }
        if ui.button("Paste").clicked() {
            paste = true;
            ui.close();
        }
        ui.separator();
        if ui.button("Select All").clicked() {
            select_all = true;
            ui.close();
        }
    });
    if cut {
        response.request_focus();
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestCut);
    }
    if copy {
        response.request_focus();
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestCopy);
    }
    if paste {
        response.request_focus();
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
    }
    if select_all {
        response.request_focus();
        if let Some(mut state) = egui::TextEdit::load_state(ctx, response.id) {
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::select_all_str(text)));
            state.store(ctx, response.id);
        }
    }
}

pub(super) fn lock_focus_arrows(ctx: &egui::Context, id: egui::Id) {
    ctx.memory_mut(|memory| {
        memory.set_focus_lock_filter(
            id,
            egui::EventFilter {
                tab: true,
                horizontal_arrows: true,
                vertical_arrows: true,
                escape: true,
            },
        );
    });
}

pub(super) fn toolbar_button(
    ui: &mut egui::Ui,
    text: impl Into<egui::WidgetText>,
    palette: &Palette,
) -> egui::Response {
    let height = ui
        .available_rect_before_wrap()
        .height()
        .clamp(28.0, 40.0)
        .max(30.0);
    ui.add(
        egui::Button::new(text)
            .sense(egui::Sense::CLICK)
            .fill(palette.surface)
            .stroke(egui::Stroke::new(1.0, palette.border))
            .corner_radius(egui::CornerRadius::same(6))
            .min_size(egui::Vec2::new(0.0, height)),
    )
}
pub(super) fn configure_windows_fonts(
    ctx: &egui::Context,
    fallbacks: &str,
    _ligatures: bool,
) -> Result<(), String> {
    let windows = env::var_os("WINDIR").ok_or("Windows font directory is unavailable")?;
    let directory = PathBuf::from(windows).join("Fonts");
    let mut fonts = egui::FontDefinitions::default();
    let mut errors = Vec::new();
    for (name, filename) in [
        ("windows-ui", "segoeui.ttf"),
        ("windows-symbols", "seguisym.ttf"),
        ("windows-emoji", "seguiemj.ttf"),
    ] {
        let path = directory.join(filename);
        match fs::read(&path) {
            Ok(data) => {
                fonts.font_data.insert(
                    name.to_owned(),
                    std::sync::Arc::new(egui::FontData::from_owned(data)),
                );
                for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                    fonts
                        .families
                        .entry(family)
                        .or_default()
                        .push(name.to_owned());
                }
            }
            Err(error) => errors.push(format!("{}: {error}", path.display())),
        }
    }
    let mut configured = Vec::new();
    for (index, fallback) in fallbacks
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .enumerate()
    {
        let filename = match fallback.to_ascii_lowercase().as_str() {
            "cascadia mono" | "cascadia mono regular" => {
                ["CascadiaMono.ttf", "CascadiaCode.ttf"].as_slice()
            }
            "cascadia code" => ["CascadiaCode.ttf", "CascadiaMono.ttf"].as_slice(),
            "consolas" => ["consola.ttf"].as_slice(),
            "segoe ui" => ["segoeui.ttf"].as_slice(),
            "courier new" => ["cour.ttf"].as_slice(),
            "lucida console" => ["lucon.ttf"].as_slice(),
            "jetbrains mono" => ["JetBrainsMono-Regular.ttf"].as_slice(),
            "fira code" => ["FiraCode-Regular.ttf"].as_slice(),
            "source code pro" => ["SourceCodePro-Regular.ttf"].as_slice(),
            _ => {
                let direct = directory.join(fallback);
                if direct.is_file() {
                    let key = format!("custom-{index}");
                    if let Ok(data) = fs::read(&direct) {
                        fonts.font_data.insert(
                            key.clone(),
                            std::sync::Arc::new(egui::FontData::from_owned(data)),
                        );
                        configured.push(key);
                    }
                }
                continue;
            }
        };
        if let Some((_, data)) = filename.iter().find_map(|name| {
            let path = directory.join(name);
            fs::read(&path).ok().map(|data| (*name, data))
        }) {
            let key = format!("custom-{index}");
            fonts.font_data.insert(
                key.clone(),
                std::sync::Arc::new(egui::FontData::from_owned(data)),
            );
            configured.push(key);
        }
    }
    if !configured.is_empty() {
        let monospace = fonts
            .families
            .entry(egui::FontFamily::Monospace)
            .or_default();
        for (offset, key) in configured.iter().enumerate() {
            monospace.insert(offset, key.clone());
        }
    }
    ctx.set_fonts(fonts);
    if errors.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "Some Windows fallback fonts could not be loaded: {}",
            errors.join("; ")
        ))
    }
}

#[cfg(test)]
pub(super) fn visible_editor_rows(viewport_height: f32) -> usize {
    visible_editor_rows_for(viewport_height, LINE_HEIGHT)
}

pub(super) fn visible_editor_rows_for(viewport_height: f32, line_height: f32) -> usize {
    ((viewport_height - 24.0).max(line_height) / line_height) as usize
}

pub(super) fn show_workspace_entry_tooltip(
    ui: &mut egui::Ui,
    entry: &WorkspaceEntry,
    palette: &Palette,
) {
    let kind = if entry.is_dir {
        "Folder".to_owned()
    } else {
        entry.path.extension().map_or_else(
            || "File".to_owned(),
            |extension| format!("{} file", extension.to_string_lossy().to_uppercase()),
        )
    };
    ui.set_min_width(250.0);
    ui.set_max_width(360.0);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(if entry.is_dir { "▸" } else { "·" })
                .size(20.0)
                .color(if entry.is_dir {
                    palette.accent
                } else {
                    palette.text
                }),
        );
        ui.vertical(|ui| {
            ui.label(RichText::new(&entry.name).strong().color(palette.text));
            ui.label(RichText::new(kind).small().color(palette.muted));
        });
    });
    ui.separator();
    ui.label(
        RichText::new(entry.path.display().to_string())
            .small()
            .color(palette.muted),
    );
    ui.add_space(3.0);
    ui.label(
        RichText::new(if entry.is_dir {
            "Click to expand or collapse this folder"
        } else {
            "Click to open this file"
        })
        .small()
        .color(palette.accent),
    );
}

pub(super) fn workspace_entry_icon(entry: &WorkspaceEntry) -> (&'static str, Color32) {
    if entry.is_dir {
        return ("▸", ACCENT);
    }

    match entry
        .path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "rs" => ("RS", Color32::from_rgb(240, 145, 90)),
        "py" => ("PY", Color32::from_rgb(90, 165, 235)),
        "js" | "jsx" | "mjs" | "cjs" => ("JS", Color32::from_rgb(240, 205, 90)),
        "ts" | "tsx" => ("TS", Color32::from_rgb(85, 155, 230)),
        "md" | "markdown" => ("MD", Color32::from_rgb(150, 175, 210)),
        "json" => ("{}", Color32::from_rgb(230, 190, 90)),
        "toml" | "yaml" | "yml" => ("CFG", Color32::from_rgb(190, 145, 225)),
        "html" | "htm" => ("<>", Color32::from_rgb(235, 135, 85)),
        "css" | "scss" | "sass" => ("CSS", Color32::from_rgb(100, 160, 235)),
        "go" => ("GO", Color32::from_rgb(95, 205, 210)),
        "java" => ("JV", Color32::from_rgb(225, 125, 105)),
        "c" => ("C", Color32::from_rgb(115, 160, 220)),
        "h" => ("H", Color32::from_rgb(115, 160, 220)),
        "cc" | "cpp" | "cxx" | "hpp" => ("C++", Color32::from_rgb(115, 160, 220)),
        "ps1" | "psm1" => ("PS", Color32::from_rgb(100, 155, 225)),
        "sh" | "bash" => ("$>", Color32::from_rgb(130, 195, 140)),
        "sql" => ("DB", Color32::from_rgb(185, 145, 225)),
        "png" | "jpg" | "jpeg" | "gif" | "svg" | "webp" => {
            ("IMG", Color32::from_rgb(185, 145, 225))
        }
        "txt" | "log" => ("TXT", MUTED),
        _ => ("FILE", MUTED),
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct PopupScrollState {
    pub(super) rect: Rect,
    pub(super) offset: Vec2,
    pub(super) max_offset: Vec2,
}

pub(super) fn show_signature_help(
    ctx: &egui::Context,
    position: Pos2,
    signature: &lsp::SignatureHelp,
    highlighter: &mut SyntaxHighlighter,
    palette: &Palette,
) {
    let screen = ctx.content_rect();
    let size = Vec2::new(
        (screen.width() - 16.0).clamp(0.0, 720.0),
        (screen.height() - 16.0).clamp(0.0, 300.0),
    );
    egui::Area::new(egui::Id::unique("lsp-signature"))
        .order(egui::Order::Foreground)
        .fixed_pos(fit_popup_position(screen, position, size))
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_max_width(size.x);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Signature").strong().color(palette.accent));
                    if signature.signature_count > 1 {
                        ui.label(
                            RichText::new(format!(
                                "{} / {}",
                                signature.active_signature + 1,
                                signature.signature_count
                            ))
                            .small()
                            .color(palette.muted),
                        );
                    }
                });
                egui::ScrollArea::both()
                    .id_salt("signature-content")
                    .max_width(size.x)
                    .max_height(size.y)
                    .auto_shrink([true, true])
                    .show(ui, |ui| {
                        let mut job = egui::text::LayoutJob::default();
                        let normal = egui::TextFormat {
                            font_id: FontId::monospace(14.0),
                            color: palette.text,
                            ..Default::default()
                        };
                        if let Some(range) = &signature.active_range {
                            job.append(&signature.label[..range.start], 0.0, normal.clone());
                            let mut active = normal.clone();
                            active.color = palette.accent;
                            active.background = palette.bracket_match;
                            job.append(&signature.label[range.clone()], 0.0, active);
                            job.append(&signature.label[range.end..], 0.0, normal);
                        } else {
                            job.append(&signature.label, 0.0, normal);
                        }
                        ui.label(job);
                        if let Some(documentation) = signature.parameter_documentation.as_deref()
                            && !documentation.is_empty()
                        {
                            ui.separator();
                            markdown::render(ui, documentation, highlighter, palette);
                        }
                        if let Some(documentation) = signature.documentation.as_deref()
                            && !documentation.is_empty()
                            && signature.parameter_documentation.as_deref() != Some(documentation)
                        {
                            ui.separator();
                            markdown::render(ui, documentation, highlighter, palette);
                        }
                    });
            });
        });
}

pub(super) fn show_lsp_text(
    ctx: &egui::Context,
    id: &str,
    position: Pos2,
    title: &str,
    text: &str,
    scroll_offset: Vec2,
    highlighter: &mut SyntaxHighlighter,
    palette: &Palette,
) -> PopupScrollState {
    let screen = ctx.content_rect();
    let popup_max_size = Vec2::new(
        (screen.width() - 16.0).max(0.0).min(720.0),
        (screen.height() - 16.0).max(0.0).min(560.0),
    );
    let position = fit_popup_position(screen, position, popup_max_size);
    let area = egui::Area::new(egui::Id::unique(id))
        .order(egui::Order::Foreground)
        .fixed_pos(position)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_max_width(popup_max_size.x);
                ui.label(RichText::new(title).strong().color(palette.accent));
                ui.separator();
                egui::ScrollArea::both()
                    .id_salt("lsp-text-content")
                    .scroll_offset(scroll_offset)
                    .max_width(popup_max_size.x)
                    .max_height(popup_max_size.y)
                    .auto_shrink([true, true])
                    .show(ui, |ui| {
                        markdown::render(ui, text, highlighter, palette);
                    })
            })
        });
    let scroll = area.inner.inner;
    PopupScrollState {
        rect: area.response.rect,
        offset: scroll.state.clamped_offset(),
        max_offset: Vec2::new(
            (scroll.content_size.x - scroll.inner_rect.width()).max(0.0),
            (scroll.content_size.y - scroll.inner_rect.height()).max(0.0),
        ),
    }
}

pub(super) fn is_arrow_key(key: Key) -> bool {
    matches!(
        key,
        Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown
    )
}

pub(super) fn scroll_offset_for_key(offset: Vec2, max_offset: Vec2, key: Key) -> Option<Vec2> {
    let step = LINE_HEIGHT * 3.0;
    let mut next = offset;
    match key {
        Key::ArrowLeft => next.x -= step,
        Key::ArrowRight => next.x += step,
        Key::ArrowUp => next.y -= step,
        Key::ArrowDown => next.y += step,
        _ => return None,
    }
    Some(Vec2::new(
        next.x.clamp(0.0, max_offset.x.max(0.0)),
        next.y.clamp(0.0, max_offset.y.max(0.0)),
    ))
}

pub(super) fn fit_popup_position(screen: Rect, desired: Pos2, max_size: Vec2) -> Pos2 {
    let margin = 8.0;
    let min_x = screen.left() + margin;
    let min_y = screen.top() + margin;
    let max_x = (screen.right() - max_size.x - margin).max(min_x);
    let max_y = (screen.bottom() - max_size.y - margin).max(min_y);
    Pos2::new(desired.x.clamp(min_x, max_x), desired.y.clamp(min_y, max_y))
}
