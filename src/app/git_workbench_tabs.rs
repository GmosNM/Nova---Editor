use super::*;
use super::git_workbench::*;
use crate::git::*;
use std::collections::VecDeque;

pub(super) fn show_sync_tab(
    ui: &mut egui::Ui,
    wb: &mut GitWorkbench,
    palette: &Palette,
    busy: bool,
    action: &mut Option<WorkAction>,
) {
    if let Some(status) = wb.status.clone() {
        wb_card(
            ui,
            palette,
            "REPOSITORY",
            status.operation.as_deref(),
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(&status.branch)
                            .strong()
                            .size(14.0)
                            .color(palette.text),
                    );
                    wb_badge(ui, &format!("↑{} ↓{}", status.ahead.unwrap_or(0), status.behind.unwrap_or(0)), palette.accent);
                    if status.dirty() {
                        wb_badge(ui, &format!("{} changed", status.entries.len()), palette.warning);
                    }
                    if status.conflicted_count() > 0 {
                        wb_badge(ui, &format!("{} conflicts", status.conflicted_count()), palette.error);
                    }
                });
                wb_text(
                    ui,
                    &format!(
                        "Upstream: {} · HEAD {}",
                        status.upstream.as_deref().unwrap_or("not configured"),
                        status
                            .oid
                            .as_deref()
                            .map(|oid| &oid[..oid.len().min(12)])
                            .unwrap_or("unborn")
                    ),
                    palette.muted,
                    11.5,
                );
                wb_text(ui, &status.root.display().to_string(), palette.muted, 11.0);
                if let Some(operation) = status.operation.as_deref() {
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        wb_badge(ui, operation, palette.warning);
                        if dialog_small_button(
                            ui,
                            "Continue",
                            DialogButtonKind::Primary,
                            !busy,
                            palette,
                        )
                        .clicked()
                        {
                            *action = Some(WorkAction::Continue(operation.to_owned()));
                        }
                        if dialog_small_button(
                            ui,
                            "Abort operation",
                            DialogButtonKind::Danger,
                            !busy,
                            palette,
                        )
                        .clicked()
                        {
                            *action = Some(WorkAction::Abort(operation.to_owned()));
                        }
                    });
                }
            },
        );
        wb_card(ui, palette, "FETCH & PULL", None, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Remote").size(11.0).color(palette.muted));
                egui::ComboBox::from_id_salt("wb-sync-remote")
                    .selected_text(if wb.selected_remote.is_empty() {
                        "all remotes"
                    } else {
                        wb.selected_remote.as_str()
                    })
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(wb.selected_remote.is_empty(), "all remotes").clicked() {
                            wb.selected_remote.clear();
                        }
                        for remote in &wb.remotes {
                            if ui
                                .selectable_label(wb.selected_remote == *remote, remote)
                                .clicked()
                            {
                                wb.selected_remote = remote.clone();
                            }
                        }
                    });
                if dialog_small_button(
                    ui,
                    "Fetch",
                    DialogButtonKind::Primary,
                    !busy,
                    palette,
                )
                .clicked()
                {
                    let remote = (!wb.selected_remote.is_empty())
                        .then(|| wb.selected_remote.clone());
                    *action = Some(WorkAction::Fetch(remote));
                }
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                for mode in [PullMode::Merge, PullMode::Rebase, PullMode::FastForwardOnly] {
                    if dialog_small_button(
                        ui,
                        &format!("Pull ({})", mode.label()),
                        DialogButtonKind::Secondary,
                        !busy && status.operation.is_none(),
                        palette,
                    )
                    .on_hover_text(mode.description())
                    .clicked()
                    {
                        *action = Some(WorkAction::Pull(mode));
                    }
                }
            });
            wb_text(
                ui,
                "Fetch updates remote-tracking references without touching your working tree. Pull always asks for confirmation first.",
                palette.muted,
                11.0,
            );
        });
        wb_card(ui, palette, "PUSH & PUBLISH", None, |ui| {
            let has_upstream = status.upstream.is_some();
            let detached = status.branch == "(detached)";
            let has_commit = status.oid.is_some();
            ui.horizontal_wrapped(|ui| {
                if dialog_small_button(
                    ui,
                    "Push",
                    DialogButtonKind::Primary,
                    !busy && has_upstream && !detached && has_commit,
                    palette,
                )
                .on_hover_text(if has_upstream {
                    "Push the current branch to its configured upstream"
                } else {
                    "Configure an upstream first or use Publish branch"
                })
                .clicked()
                {
                    *action = Some(WorkAction::Push {
                        publish: false,
                        remote: None,
                    });
                }
                if dialog_small_button(
                    ui,
                    "Publish branch",
                    DialogButtonKind::Secondary,
                    !busy && !detached && has_commit,
                    palette,
                )
                .on_hover_text("Push the branch and set its upstream tracking branch")
                .clicked()
                {
                    let remote = if wb.selected_remote.is_empty() {
                        Some("origin".into())
                    } else {
                        Some(wb.selected_remote.clone())
                    };
                    *action = Some(WorkAction::Push {
                        publish: true,
                        remote,
                    });
                }
            });
            wb_text(
                ui,
                "Push only sends committed changes and never forces. Publish sets the upstream branch.",
                palette.muted,
                11.0,
            );
        });
        if let Some(warning) = lfs_warning(&wb.lfs, "Pull, push, and checkout") {
            wb_card(ui, palette, "GIT LFS WARNING", None, |ui| {
                wb_text(ui, &warning, palette.warning, 11.5);
            });
        }
        if !wb.auth.warnings.is_empty() {
            wb_card(ui, palette, "AUTHENTICATION NOTES", None, |ui| {
                for warning in &wb.auth.warnings {
                    wb_text(ui, &format!("• {warning}"), palette.warning, 11.5);
                }
                if dialog_small_button(
                    ui,
                    "Open diagnostics",
                    DialogButtonKind::Secondary,
                    true,
                    palette,
                )
                .clicked()
                {
                    wb.tab = GitTab::Tools;
                }
            });
        }
        if !wb.recent_messages.is_empty() {
            wb_card(ui, palette, "RECENT COMMITS", None, |ui| {
                for node in wb.graph.iter().take(5) {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(&node.oid[..node.oid.len().min(8)])
                                .monospace()
                                .size(11.0)
                                .color(palette.accent),
                        );
                        wb_text(ui, &node.subject, palette.text, 11.5);
                        if dialog_small_button(
                            ui,
                            "Details",
                            DialogButtonKind::Secondary,
                            true,
                            palette,
                        )
                        .clicked()
                        {
                            wb.tab = GitTab::History;
                            *action = Some(WorkAction::LoadCommit(node.oid.clone()));
                        }
                    });
                }
            });
        }
    } else {
        wb_card(ui, palette, "REPOSITORY", None, |ui| {
            wb_text(ui, "Loading repository status...", palette.muted, 12.0);
        });
    }
}

pub(super) fn show_changes_tab(
    ui: &mut egui::Ui,
    wb: &mut GitWorkbench,
    palette: &Palette,
    busy: bool,
    action: &mut Option<WorkAction>,
) {
    if let (Some(path), Some(document)) = (wb.conflict_path.clone(), wb.conflict.clone()) {
        wb_card(
            ui,
            palette,
            "THREE-WAY MERGE EDITOR",
            Some(&format!("{} conflict(s)", document.blocks.len())),
            |ui| {
                wb_text(ui, &format!("File: {path}"), palette.text, 12.0);
                wb_text(
                    ui,
                    "Compare current (ours), common base, and incoming (theirs). Accept each hunk independently, then mark the file resolved.",
                    palette.muted,
                    11.0,
                );
                ui.add_space(4.0);
                for (index, block) in document.blocks.iter().enumerate() {
                    egui::Frame::NONE
                        .fill(palette.bg)
                        .stroke(egui::Stroke::new(1.0, topbar_alpha(palette.border, 160)))
                        .corner_radius(egui::CornerRadius::same(8))
                        .inner_margin(egui::Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                dialog_caps(ui, &format!("HUNK {}", index + 1), palette.warning);
                            });
                            ui.add_space(4.0);
                            ui.columns(3, |columns| {
                                for (column, (title, color, lines)) in columns.iter_mut().zip([
                                    ("CURRENT (OURS)", palette.accent, &block.current),
                                    ("BASE", palette.muted, &block.base),
                                    ("INCOMING (THEIRS)", palette.insert, &block.incoming),
                                ]) {
                                    dialog_caps(column, title, color);
                                    let text = if lines.is_empty() {
                                        "(empty)".to_owned()
                                    } else {
                                        lines.concat()
                                    };
                                    column.add(
                                        egui::Label::new(
                                            RichText::new(text)
                                                .monospace()
                                                .size(10.5)
                                                .color(palette.text),
                                        )
                                        .selectable(true)
                                        .wrap(),
                                    );
                                }
                            });
                            ui.add_space(5.0);
                            ui.horizontal_wrapped(|ui| {
                                for (label, choice, enabled) in [
                                    ("Accept current", ConflictChoice::Current, true),
                                    ("Accept incoming", ConflictChoice::Incoming, true),
                                    ("Accept base", ConflictChoice::Base, block.has_base),
                                    ("Accept both", ConflictChoice::Both, true),
                                ] {
                                    if dialog_small_button(
                                        ui,
                                        label,
                                        DialogButtonKind::Secondary,
                                        !busy && enabled,
                                        palette,
                                    )
                                    .clicked()
                                    {
                                        *action = Some(WorkAction::ResolveConflict {
                                            path: path.clone(),
                                            block: index,
                                            choice,
                                        });
                                    }
                                }
                            });
                        });
                    ui.add_space(5.0);
                }
                if document.blocks.is_empty() {
                    wb_text(
                        ui,
                        "No conflict markers remain. Mark the file resolved to stage it for the operation.",
                        palette.insert,
                        11.5,
                    );
                }
                ui.horizontal_wrapped(|ui| {
                    if dialog_small_button(
                        ui,
                        "Mark resolved",
                        DialogButtonKind::Primary,
                        !busy,
                        palette,
                    )
                    .clicked()
                    {
                        *action = Some(WorkAction::MarkResolved(path.clone()));
                    }
                    if dialog_small_button(
                        ui,
                        "Open file",
                        DialogButtonKind::Secondary,
                        !busy,
                        palette,
                    )
                    .clicked()
                    {
                        *action = Some(WorkAction::OpenFile(path.clone()));
                    }
                    if dialog_small_button(
                        ui,
                        "Close editor",
                        DialogButtonKind::Secondary,
                        !busy,
                        palette,
                    )
                    .clicked()
                    {
                        wb.conflict_path = None;
                        wb.conflict = None;
                    }
                });
            },
        );
    }
    let entries = wb.status.as_ref().map(|status| status.entries.clone()).unwrap_or_default();
    wb_card(
        ui,
        palette,
        "WORKING TREE CHANGES",
        Some(&format!("{} file(s)", entries.len())),
        |ui| {
            if entries.is_empty() {
                wb_text(ui, "No changes in the working tree or index.", palette.muted, 12.0);
            }
            for entry in &entries {
                let color = if entry.is_conflicted() {
                    palette.error
                } else if entry.is_untracked() {
                    palette.warning
                } else if entry.is_staged() {
                    palette.insert
                } else {
                    palette.accent
                };
                egui::Frame::NONE
                    .fill(palette.bg)
                    .stroke(egui::Stroke::new(1.0, topbar_alpha(palette.border, 140)))
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(10, 7))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            wb_badge(ui, entry.status.trim(), color);
                            ui.label(
                                RichText::new(&entry.path)
                                    .strong()
                                    .size(12.0)
                                    .color(palette.text),
                            );
                            if let Some(original) = &entry.original {
                                ui.label(
                                    RichText::new(format!("from {original}"))
                                        .size(11.0)
                                        .color(palette.muted),
                                );
                            }
                        });
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            if dialog_small_button(
                                ui,
                                "Open",
                                DialogButtonKind::Secondary,
                                !busy,
                                palette,
                            )
                            .clicked()
                            {
                                *action = Some(WorkAction::OpenFile(entry.path.clone()));
                            }
                            if entry.is_conflicted() {
                                if dialog_small_button(
                                    ui,
                                    "Merge editor",
                                    DialogButtonKind::Primary,
                                    !busy,
                                    palette,
                                )
                                .clicked()
                                {
                                    *action = Some(WorkAction::OpenConflict(entry.path.clone()));
                                }
                                if dialog_small_button(
                                    ui,
                                    "Mark resolved",
                                    DialogButtonKind::Secondary,
                                    !busy,
                                    palette,
                                )
                                .clicked()
                                {
                                    *action = Some(WorkAction::MarkResolved(entry.path.clone()));
                                }
                            } else {
                                if entry.is_staged()
                                    && dialog_small_button(
                                        ui,
                                        "Unstage",
                                        DialogButtonKind::Secondary,
                                        !busy,
                                        palette,
                                    )
                                    .clicked()
                                {
                                    *action = Some(WorkAction::UnstagePath(entry.path.clone()));
                                }
                                if (!entry.is_staged() || entry.is_untracked())
                                    && dialog_small_button(
                                        ui,
                                        "Stage",
                                        DialogButtonKind::Secondary,
                                        !busy,
                                        palette,
                                    )
                                    .clicked()
                                {
                                    *action = Some(WorkAction::StagePath(entry.path.clone()));
                                }
                                if dialog_small_button(
                                    ui,
                                    "Diff",
                                    DialogButtonKind::Secondary,
                                    !busy,
                                    palette,
                                )
                                .clicked()
                                {
                                    *action = Some(WorkAction::LoadDiff {
                                        path: entry.path.clone(),
                                        staged: false,
                                    });
                                }
                                if entry.is_staged()
                                    && dialog_small_button(
                                        ui,
                                        "Staged diff",
                                        DialogButtonKind::Secondary,
                                        !busy,
                                        palette,
                                    )
                                    .clicked()
                                {
                                    *action = Some(WorkAction::LoadDiff {
                                        path: entry.path.clone(),
                                        staged: true,
                                    });
                                }
                                if dialog_small_button(
                                    ui,
                                    "Discard",
                                    DialogButtonKind::Danger,
                                    !busy,
                                    palette,
                                )
                                .clicked()
                                {
                                    *action = Some(WorkAction::DiscardPath(entry.path.clone()));
                                }
                            }
                        });
                    });
                ui.add_space(5.0);
            }
        },
    );
    if let Some(diff) = wb.selected_diff.clone() {
        let path = wb.diff_path.clone().unwrap_or_else(|| diff.path.clone());
        let staged = wb.diff_staged;
        let mode_label = if staged { "STAGED DIFF" } else { "WORKING TREE DIFF" };
        wb_card(
            ui,
            palette,
            mode_label,
            Some(&format!(
                "{} · {} changed line(s)",
                diff.path,
                diff.changed_line_count()
            )),
            |ui| {
                if diff.binary {
                    wb_text(
                        ui,
                        "Binary file: line-level staging is unavailable. Stage/unstage the whole file from the file list.",
                        palette.warning,
                        11.5,
                    );
                }
                let hunks = diff.hunks.clone();
                for (hunk_index, hunk) in hunks.iter().enumerate() {
                    egui::Frame::NONE
                        .fill(palette.bg)
                        .stroke(egui::Stroke::new(1.0, topbar_alpha(palette.border, 140)))
                        .corner_radius(egui::CornerRadius::same(8))
                        .inner_margin(egui::Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal_wrapped(|ui| {
                                dialog_caps(
                                    ui,
                                    &format!("HUNK {}", hunk_index + 1),
                                    palette.muted,
                                );
                                wb_text(ui, &hunk.header, palette.muted, 10.5);
                                let all_selected = hunk
                                    .selectable_lines()
                                    .iter()
                                    .all(|line| wb.diff_selection.contains(&(hunk_index, *line)));
                                if dialog_small_button(
                                    ui,
                                    if all_selected { "Clear hunk" } else { "Select hunk" },
                                    DialogButtonKind::Secondary,
                                    !busy,
                                    palette,
                                )
                                .clicked()
                                {
                                    if all_selected {
                                        wb.diff_selection.retain(|(h, _)| *h != hunk_index);
                                    } else {
                                        for line in hunk.selectable_lines() {
                                            wb.diff_selection.insert((hunk_index, line));
                                        }
                                    }
                                }
                            });
                            ui.add_space(3.0);
                            for (line_index, line) in hunk.lines.iter().enumerate() {
                                match line.kind {
                                    DiffLineKind::Context => {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(format!("  {}", line.text))
                                                    .monospace()
                                                    .size(10.5)
                                                    .color(palette.muted),
                                            )
                                            .selectable(true),
                                        );
                                    }
                                    DiffLineKind::Addition | DiffLineKind::Removal => {
                                        let key = (hunk_index, line_index);
                                        let mut checked = wb.diff_selection.contains(&key);
                                        let (prefix, color) = if line.kind == DiffLineKind::Addition {
                                            ("+", palette.insert)
                                        } else {
                                            ("-", palette.error)
                                        };
                                        ui.horizontal(|ui| {
                                            if ui.checkbox(&mut checked, "").changed() {
                                                if checked {
                                                    wb.diff_selection.insert(key);
                                                } else {
                                                    wb.diff_selection.remove(&key);
                                                }
                                            }
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(format!(
                                                        "{prefix}{}",
                                                        line.text
                                                    ))
                                                    .monospace()
                                                    .size(10.5)
                                                    .color(color),
                                                )
                                                .selectable(true),
                                            );
                                        });
                                    }
                                    DiffLineKind::NoNewline => {}
                                }
                            }
                            ui.add_space(4.0);
                            let mut selected_now: Vec<usize> = wb
                                .diff_selection
                                .iter()
                                .filter(|(h, _)| *h == hunk_index)
                                .map(|(_, line)| *line)
                                .collect();
                            selected_now.sort_unstable();
                            let hunk_count = hunk.selectable_lines().len();
                            ui.horizontal_wrapped(|ui| {
                                if staged {
                                    if dialog_small_button(
                                        ui,
                                        "Unstage hunk",
                                        DialogButtonKind::Secondary,
                                        !busy && hunk_count > 0,
                                        palette,
                                    )
                                    .clicked()
                                    {
                                        *action = Some(WorkAction::UnstageHunk {
                                            path: path.clone(),
                                            hunk: hunk_index,
                                        });
                                    }
                                    if dialog_small_button(
                                        ui,
                                        &format!("Unstage selected ({})", selected_now.len()),
                                        DialogButtonKind::Secondary,
                                        !busy && !selected_now.is_empty(),
                                        palette,
                                    )
                                    .clicked()
                                    {
                                        *action = Some(WorkAction::UnstageLines {
                                            path: path.clone(),
                                            selections: vec![(hunk_index, selected_now.clone())],
                                        });
                                    }
                                } else {
                                    if dialog_small_button(
                                        ui,
                                        "Stage hunk",
                                        DialogButtonKind::Secondary,
                                        !busy && hunk_count > 0,
                                        palette,
                                    )
                                    .clicked()
                                    {
                                        *action = Some(WorkAction::StageHunk {
                                            path: path.clone(),
                                            hunk: hunk_index,
                                        });
                                    }
                                    if dialog_small_button(
                                        ui,
                                        &format!("Stage selected ({})", selected_now.len()),
                                        DialogButtonKind::Primary,
                                        !busy && !selected_now.is_empty(),
                                        palette,
                                    )
                                    .clicked()
                                    {
                                        *action = Some(WorkAction::StageLines {
                                            path: path.clone(),
                                            selections: vec![(hunk_index, selected_now.clone())],
                                        });
                                    }
                                    if dialog_small_button(
                                        ui,
                                        "Discard hunk",
                                        DialogButtonKind::Danger,
                                        !busy && hunk_count > 0,
                                        palette,
                                    )
                                    .clicked()
                                    {
                                        *action = Some(WorkAction::DiscardHunk {
                                            path: path.clone(),
                                            hunk: hunk_index,
                                            line_count: hunk_count,
                                        });
                                    }
                                    if dialog_small_button(
                                        ui,
                                        &format!("Discard selected ({})", selected_now.len()),
                                        DialogButtonKind::Danger,
                                        !busy && !selected_now.is_empty(),
                                        palette,
                                    )
                                    .clicked()
                                    {
                                        *action = Some(WorkAction::DiscardLines {
                                            path: path.clone(),
                                            selections: vec![(hunk_index, selected_now.clone())],
                                            line_count: selected_now.len(),
                                        });
                                    }
                                }
                            });
                        });
                    ui.add_space(5.0);
                }
                ui.horizontal_wrapped(|ui| {
                    let total = diff.changed_line_count();
                    if staged {
                        if dialog_small_button(
                            ui,
                            "Unstage all",
                            DialogButtonKind::Secondary,
                            !busy && total > 0,
                            palette,
                        )
                        .clicked()
                        {
                            *action = Some(WorkAction::UnstagePath(diff.path.clone()));
                        }
                    } else if dialog_small_button(
                        ui,
                        "Stage all in file",
                        DialogButtonKind::Secondary,
                        !busy && total > 0,
                        palette,
                    )
                    .clicked()
                    {
                        *action = Some(WorkAction::StagePath(diff.path.clone()));
                    }
                    if !staged
                        && dialog_small_button(
                            ui,
                            "Discard all in file",
                            DialogButtonKind::Danger,
                            !busy && total > 0,
                            palette,
                        )
                        .clicked()
                    {
                        *action = Some(WorkAction::DiscardPath(diff.path.clone()));
                    }
                });
                if diff.hunks.is_empty() && !diff.binary {
                    wb_text(ui, "No line changes in this diff.", palette.muted, 11.5);
                }
            },
        );
    }
}

pub(super) fn current_commit_request(wb: &GitWorkbench) -> CommitRequest {
    CommitRequest {
        message: wb.commit_message.clone(),
        amend: wb.commit_amend,
        signoff: wb.commit_signoff,
        coauthor_name: wb.commit_coauthor_name.clone(),
        coauthor_email: wb.commit_coauthor_email.clone(),
    }
}

pub(super) fn show_commit_tab(
    ui: &mut egui::Ui,
    wb: &mut GitWorkbench,
    palette: &Palette,
    busy: bool,
    action: &mut Option<WorkAction>,
) {
    let status = wb.status.clone().unwrap_or_default();
    let staged = status.staged_count();
    let conflicts = status.conflicted_count();
    wb_card(
        ui,
        palette,
        "COMMIT STAGED CHANGES",
        Some(&format!("{staged} staged · {conflicts} conflicts")),
        |ui| {
            let response = wb_multiline(
                ui,
                &mut wb.commit_message,
                "Commit subject and body",
                4,
                palette,
            );
            if !response.has_focus() {}
            ui.add_space(5.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Templates").size(11.0).color(palette.muted));
                for (label, prefix) in builtin_commit_templates() {
                    if dialog_small_button(
                        ui,
                        label,
                        DialogButtonKind::Secondary,
                        !busy,
                        palette,
                    )
                    .clicked()
                    {
                        if wb.commit_message.trim().is_empty() {
                            wb.commit_message = prefix.to_owned();
                        } else if !wb.commit_message.starts_with(prefix) {
                            wb.commit_message = format!("{prefix}{}", wb.commit_message);
                        }
                    }
                }
                if wb.commit_template.is_some()
                    && dialog_small_button(
                        ui,
                        "Repository template",
                        DialogButtonKind::Secondary,
                        !busy,
                        palette,
                    )
                    .clicked()
                {
                    if let Some(template) = wb.commit_template.clone() {
                        wb.commit_message = template;
                    }
                }
            });
            ui.add_space(5.0);
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut wb.commit_amend, "Amend latest commit");
                ui.checkbox(&mut wb.commit_signoff, "Add sign-off (-s)");
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Co-author name").size(11.0).color(palette.muted));
                wb_input(
                    ui,
                    &mut wb.commit_coauthor_name,
                    "Pair programmer",
                    150.0,
                    palette,
                );
                ui.label(RichText::new("Email").size(11.0).color(palette.muted));
                wb_input(
                    ui,
                    &mut wb.commit_coauthor_email,
                    "pair@example.com",
                    180.0,
                    palette,
                );
            });
            if wb.commit_amend {
                wb_text(
                    ui,
                    "Amend replaces the latest commit. Leave the message empty to keep the existing message.",
                    palette.warning,
                    11.0,
                );
            }
            ui.add_space(6.0);
            let can_commit = !busy
                && conflicts == 0
                && (staged > 0 || wb.commit_amend)
                && (!wb.commit_message.trim().is_empty() || wb.commit_amend);
            let request = current_commit_request(wb);
            ui.horizontal_wrapped(|ui| {
                if dialog_small_button(
                    ui,
                    if wb.commit_amend { "Amend commit" } else { "Commit staged" },
                    DialogButtonKind::Primary,
                    can_commit,
                    palette,
                )
                .clicked()
                {
                    *action = Some(WorkAction::Commit(request.clone()));
                }
                let target_remote = if wb.selected_remote.is_empty() {
                    "origin".to_owned()
                } else {
                    wb.selected_remote.clone()
                };
                let set_upstream = status.upstream.is_none();
                let push_remote = if set_upstream {
                    Some(target_remote.clone())
                } else {
                    None
                };
                let push_target = if set_upstream {
                    target_remote.clone()
                } else {
                    status
                        .upstream
                        .clone()
                        .unwrap_or_else(|| "configured upstream".into())
                };
                if dialog_small_button(
                    ui,
                    "Commit & push",
                    DialogButtonKind::Secondary,
                    can_commit && !wb.commit_amend && status.branch != "(detached)",
                    palette,
                )
                .on_hover_text(format!(
                    "Commit staged changes then push to {push_target}{}",
                    if set_upstream { " and set upstream" } else { "" }
                ))
                .clicked()
                {
                    *action = Some(WorkAction::CommitAndPush {
                        request,
                        remote: push_remote,
                        set_upstream,
                    });
                }
                if dialog_small_button(
                    ui,
                    "Clear message",
                    DialogButtonKind::Secondary,
                    !busy,
                    palette,
                )
                .clicked()
                {
                    wb.commit_message.clear();
                }
            });
            if conflicts > 0 {
                wb_text(
                    ui,
                    "Resolve all conflicts in the Changes tab before committing.",
                    palette.error,
                    11.5,
                );
            }
        },
    );
    wb_card(ui, palette, "RECENT COMMIT MESSAGES", None, |ui| {
        if wb.recent_messages.is_empty() {
            wb_text(ui, "No recent commits yet.", palette.muted, 11.5);
        }
        for (index, message) in wb.recent_messages.clone().iter().enumerate() {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!("#{}", index + 1))
                        .monospace()
                        .size(10.5)
                        .color(palette.muted),
                );
                let preview: String = message.lines().next().unwrap_or("").chars().take(90).collect();
                if dialog_small_button(
                    ui,
                    &preview,
                    DialogButtonKind::Secondary,
                    !busy,
                    palette,
                )
                .on_hover_text(message.as_str())
                .clicked()
                {
                    wb.commit_message = message.clone();
                }
            });
        }
    });
}

pub(super) fn show_branches_tab(
    ui: &mut egui::Ui,
    wb: &mut GitWorkbench,
    palette: &Palette,
    busy: bool,
    action: &mut Option<WorkAction>,
) {
    wb_card(
        ui,
        palette,
        "LOCAL BRANCHES",
        Some(&format!("{} branch(es)", wb.branches.len())),
        |ui| {
            for branch in wb.branches.clone() {
                egui::Frame::NONE
                    .fill(palette.bg)
                    .stroke(egui::Stroke::new(1.0, topbar_alpha(palette.border, 140)))
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(10, 7))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(&branch.name)
                                    .strong()
                                    .size(12.0)
                                    .color(if branch.current {
                                        palette.accent
                                    } else {
                                        palette.text
                                    }),
                            );
                            if branch.current {
                                wb_badge(ui, "CURRENT", palette.accent);
                            }
                            if let Some(upstream) = &branch.upstream {
                                wb_badge(ui, &format!("tracks {upstream}"), palette.insert);
                            } else {
                                wb_badge(ui, "no upstream", palette.muted);
                            }
                            ui.label(
                                RichText::new(&branch.subject)
                                    .size(11.0)
                                    .color(palette.muted),
                            );
                        });
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            if !branch.current
                                && dialog_small_button(
                                    ui,
                                    "Checkout",
                                    DialogButtonKind::Primary,
                                    !busy,
                                    palette,
                                )
                                .clicked()
                            {
                                *action = Some(WorkAction::CheckoutBranch(branch.name.clone()));
                            }
                            if !branch.current
                                && dialog_small_button(
                                    ui,
                                    "Compare",
                                    DialogButtonKind::Secondary,
                                    !busy,
                                    palette,
                                )
                                .clicked()
                            {
                                *action = Some(WorkAction::CompareBranch(branch.name.clone()));
                            }
                            if dialog_small_button(
                                ui,
                                "Rename…",
                                DialogButtonKind::Secondary,
                                !busy,
                                palette,
                            )
                            .clicked()
                            {
                                wb.rename_old = branch.name.clone();
                                wb.rename_new = branch.name.clone();
                            }
                            if !branch.current
                                && dialog_small_button(
                                    ui,
                                    "Delete",
                                    DialogButtonKind::Danger,
                                    !busy,
                                    palette,
                                )
                                .clicked()
                            {
                                *action = Some(WorkAction::DeleteBranch {
                                    name: branch.name.clone(),
                                    force: wb.delete_force,
                                });
                            }
                            if !branch.current {
                                ui.checkbox(&mut wb.delete_force, "force");
                            }
                        });
                    });
                ui.add_space(5.0);
            }
        },
    );
    wb_card(ui, palette, "CREATE BRANCH", None, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Name").size(11.0).color(palette.muted));
            wb_input(ui, &mut wb.new_branch, "feature/name", 180.0, palette);
            ui.label(RichText::new("Start").size(11.0).color(palette.muted));
            wb_input(ui, &mut wb.branch_start, "HEAD, tag, or commit", 170.0, palette);
            ui.checkbox(&mut wb.branch_checkout, "Checkout");
            if dialog_small_button(
                ui,
                "Create branch",
                DialogButtonKind::Primary,
                !busy && !wb.new_branch.trim().is_empty(),
                palette,
            )
            .clicked()
            {
                *action = Some(WorkAction::CreateBranch {
                    name: wb.new_branch.trim().to_owned(),
                    start: (!wb.branch_start.trim().is_empty())
                        .then(|| wb.branch_start.trim().to_owned()),
                    checkout: wb.branch_checkout,
                });
            }
        });
    });
    wb_card(ui, palette, "RENAME BRANCH", None, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("From").size(11.0).color(palette.muted));
            egui::ComboBox::from_id_salt("wb-rename-old")
                .selected_text(if wb.rename_old.is_empty() {
                    "Select branch"
                } else {
                    wb.rename_old.as_str()
                })
                .show_ui(ui, |ui| {
                    for branch in &wb.branches {
                        if ui
                            .selectable_label(wb.rename_old == branch.name, &branch.name)
                            .clicked()
                        {
                            wb.rename_old = branch.name.clone();
                        }
                    }
                });
            ui.label(RichText::new("To").size(11.0).color(palette.muted));
            wb_input(ui, &mut wb.rename_new, "new-name", 180.0, palette);
            if dialog_small_button(
                ui,
                "Rename",
                DialogButtonKind::Secondary,
                !busy
                    && !wb.rename_old.trim().is_empty()
                    && !wb.rename_new.trim().is_empty()
                    && wb.rename_old.trim() != wb.rename_new.trim(),
                palette,
            )
            .clicked()
            {
                *action = Some(WorkAction::RenameBranch {
                    old: wb.rename_old.trim().to_owned(),
                    new: wb.rename_new.trim().to_owned(),
                });
            }
        });
    });
    wb_card(ui, palette, "COMPARE WITH BASE", None, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Target").size(11.0).color(palette.muted));
            egui::ComboBox::from_id_salt("wb-compare-target")
                .selected_text(if wb.compare_target.is_empty() {
                    "Select branch"
                } else {
                    wb.compare_target.as_str()
                })
                .show_ui(ui, |ui| {
                    for branch in &wb.branches {
                        if !branch.current
                            && ui
                                .selectable_label(
                                    wb.compare_target == branch.name,
                                    &branch.name,
                                )
                                .clicked()
                        {
                            wb.compare_target = branch.name.clone();
                        }
                    }
                });
            if dialog_small_button(
                ui,
                "Compare",
                DialogButtonKind::Primary,
                !busy && !wb.compare_target.is_empty(),
                palette,
            )
            .clicked()
            {
                *action = Some(WorkAction::CompareBranch(wb.compare_target.clone()));
            }
        });
        if let Some(comparison) = &wb.comparison {
            ui.add_space(5.0);
            wb_text(
                ui,
                &format!(
                    "{} vs {} · merge base {} · ahead {} · behind {}",
                    comparison.target,
                    wb.status.as_ref().map(|s| s.branch.as_str()).unwrap_or("HEAD"),
                    &comparison.merge_base[..comparison.merge_base.len().min(12)],
                    comparison.ahead,
                    comparison.behind
                ),
                palette.accent,
                11.5,
            );
            if !comparison.branch_diff_stat.trim().is_empty() {
                wb_text(ui, "Committed branch diff:", palette.muted, 11.0);
                wb_mono(ui, comparison.branch_diff_stat.trim(), palette);
            }
            if !comparison.worktree_diff_stat.trim().is_empty() {
                wb_text(ui, "Working tree vs target:", palette.muted, 11.0);
                wb_mono(ui, comparison.worktree_diff_stat.trim(), palette);
            }
            if !comparison.diff.trim().is_empty() {
                ui.add_space(4.0);
                egui::ScrollArea::vertical()
                    .id_salt("wb-compare-diff")
                    .max_height(180.0)
                    .show(ui, |ui| wb_mono(ui, comparison.diff.trim(), palette));
            }
        }
    });
    wb_card(ui, palette, "TRACK UPSTREAM", None, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Branch").size(11.0).color(palette.muted));
            wb_input(ui, &mut wb.upstream_branch, "current branch", 150.0, palette);
            ui.label(RichText::new("Remote").size(11.0).color(palette.muted));
            egui::ComboBox::from_id_salt("wb-upstream-remote")
                .selected_text(if wb.upstream_remote.is_empty() {
                    "Select remote"
                } else {
                    wb.upstream_remote.as_str()
                })
                .show_ui(ui, |ui| {
                    for remote in &wb.remotes {
                        if ui
                            .selectable_label(wb.upstream_remote == *remote, remote)
                            .clicked()
                        {
                            wb.upstream_remote = remote.clone();
                        }
                    }
                });
            ui.label(RichText::new("Remote branch").size(11.0).color(palette.muted));
            wb_input(
                ui,
                &mut wb.upstream_remote_branch,
                "branch name",
                160.0,
                palette,
            );
            if dialog_small_button(
                ui,
                "Set upstream",
                DialogButtonKind::Secondary,
                !busy
                    && !wb.upstream_branch.trim().is_empty()
                    && !wb.upstream_remote.is_empty()
                    && !wb.upstream_remote_branch.trim().is_empty(),
                palette,
            )
            .clicked()
            {
                *action = Some(WorkAction::SetUpstream {
                    branch: wb.upstream_branch.trim().to_owned(),
                    remote: wb.upstream_remote.clone(),
                    remote_branch: wb.upstream_remote_branch.trim().to_owned(),
                });
            }
        });
    });
}

pub(super) fn show_tags_tab(
    ui: &mut egui::Ui,
    wb: &mut GitWorkbench,
    palette: &Palette,
    busy: bool,
    action: &mut Option<WorkAction>,
) {
    wb_card(
        ui,
        palette,
        "TAGS",
        Some(&format!("{} tag(s)", wb.tags.len())),
        |ui| {
            if wb.tags.is_empty() {
                wb_text(ui, "No tags in this repository.", palette.muted, 11.5);
            }
            for tag in wb.tags.clone() {
                ui.horizontal_wrapped(|ui| {
                    wb_badge(
                        ui,
                        if tag.annotated { "ANNOTATED" } else { "LIGHTWEIGHT" },
                        if tag.annotated { palette.insert } else { palette.accent },
                    );
                    ui.label(
                        RichText::new(&tag.name)
                            .strong()
                            .size(12.0)
                            .color(palette.text),
                    );
                    ui.label(
                        RichText::new(&tag.oid[..tag.oid.len().min(10)])
                            .monospace()
                            .size(10.5)
                            .color(palette.muted),
                    );
                    if !tag.message.is_empty() {
                        ui.label(
                            RichText::new(&tag.message).size(11.0).color(palette.muted),
                        );
                    }
                    if !wb.tag_push_remote.is_empty()
                        && dialog_small_button(
                            ui,
                            "Push",
                            DialogButtonKind::Secondary,
                            !busy,
                            palette,
                        )
                        .clicked()
                    {
                        *action = Some(WorkAction::PushTag {
                            remote: wb.tag_push_remote.clone(),
                            name: tag.name.clone(),
                        });
                    }
                    if dialog_small_button(
                        ui,
                        "Delete",
                        DialogButtonKind::Danger,
                        !busy,
                        palette,
                    )
                    .clicked()
                    {
                        *action = Some(WorkAction::DeleteTag(tag.name.clone()));
                    }
                });
            }
        },
    );
    wb_card(ui, palette, "CREATE TAG", None, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Name").size(11.0).color(palette.muted));
            wb_input(ui, &mut wb.tag_name, "v1.0.0", 130.0, palette);
            ui.label(RichText::new("Target").size(11.0).color(palette.muted));
            wb_input(ui, &mut wb.tag_target, "HEAD (default)", 170.0, palette);
            ui.checkbox(&mut wb.tag_annotated, "Annotated");
            if dialog_small_button(
                ui,
                "Create tag",
                DialogButtonKind::Primary,
                !busy && !wb.tag_name.trim().is_empty(),
                palette,
            )
            .clicked()
            {
                *action = Some(WorkAction::CreateTag {
                    name: wb.tag_name.trim().to_owned(),
                    target: (!wb.tag_target.trim().is_empty())
                        .then(|| wb.tag_target.trim().to_owned()),
                    message: wb
                        .tag_annotated
                        .then(|| wb.tag_message.trim().to_owned())
                        .filter(|message| !message.is_empty()),
                });
            }
        });
        if wb.tag_annotated {
            ui.add_space(4.0);
            wb_multiline(ui, &mut wb.tag_message, "Annotation message", 2, palette);
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Push remote").size(11.0).color(palette.muted));
            egui::ComboBox::from_id_salt("wb-tag-push-remote")
                .selected_text(if wb.tag_push_remote.is_empty() {
                    "Select remote"
                } else {
                    wb.tag_push_remote.as_str()
                })
                .show_ui(ui, |ui| {
                    for remote in &wb.remotes {
                        if ui
                            .selectable_label(wb.tag_push_remote == *remote, remote)
                            .clicked()
                        {
                            wb.tag_push_remote = remote.clone();
                        }
                    }
                });
        });
    });
}

pub(super) fn show_stash_tab(
    ui: &mut egui::Ui,
    wb: &mut GitWorkbench,
    palette: &Palette,
    busy: bool,
    action: &mut Option<WorkAction>,
) {
    wb_card(ui, palette, "SAVE STASH", None, |ui| {
        ui.horizontal_wrapped(|ui| {
            wb_input(
                ui,
                &mut wb.stash_message,
                "Stash message (optional)",
                260.0,
                palette,
            );
            ui.checkbox(&mut wb.stash_include_untracked, "Include untracked");
            if dialog_small_button(
                ui,
                "Save stash",
                DialogButtonKind::Primary,
                !busy,
                palette,
            )
            .clicked()
            {
                *action = Some(WorkAction::SaveStash {
                    message: wb.stash_message.trim().to_owned(),
                    include_untracked: wb.stash_include_untracked,
                });
            }
        });
    });
    wb_card(
        ui,
        palette,
        "STASH LIST",
        Some(&format!("{} stash(es)", wb.stashes.len())),
        |ui| {
            if wb.stashes.is_empty() {
                wb_text(ui, "No stashes saved.", palette.muted, 11.5);
            }
            for stash in wb.stashes.clone() {
                ui.horizontal_wrapped(|ui| {
                    wb_badge(ui, &stash.selector, palette.accent);
                    wb_text(ui, &stash.message, palette.text, 11.5);
                    ui.label(
                        RichText::new(&stash.date).size(10.5).color(palette.muted),
                    );
                    if dialog_small_button(
                        ui,
                        "Apply",
                        DialogButtonKind::Secondary,
                        !busy,
                        palette,
                    )
                    .clicked()
                    {
                        *action = Some(WorkAction::ApplyStash(stash.selector.clone()));
                    }
                    if dialog_small_button(
                        ui,
                        "Pop",
                        DialogButtonKind::Secondary,
                        !busy,
                        palette,
                    )
                    .clicked()
                    {
                        *action = Some(WorkAction::PopStash(stash.selector.clone()));
                    }
                    if dialog_small_button(
                        ui,
                        "Drop",
                        DialogButtonKind::Danger,
                        !busy,
                        palette,
                    )
                    .clicked()
                    {
                        *action = Some(WorkAction::DropStash(stash.selector.clone()));
                    }
                });
                ui.add_space(3.0);
            }
        },
    );
}

pub(super) fn show_history_tab(
    ui: &mut egui::Ui,
    wb: &mut GitWorkbench,
    palette: &Palette,
    busy: bool,
    active_rel: &str,
    action: &mut Option<WorkAction>,
) {
    let status_for_graph = wb.status.clone();
    wb_card(
        ui,
        palette,
        "COMMIT GRAPH",
        Some(&format!("{} commit(s)", wb.graph.len())),
        |ui| {
            if let Some(status) = status_for_graph.as_ref() {
                ui.horizontal_wrapped(|ui| {
                    wb_badge(ui, &status.branch, palette.accent);
                    wb_badge(
                        ui,
                        &format!(
                            "↑ {} ahead · ↓ {} behind",
                            status.ahead.unwrap_or(0),
                            status.behind.unwrap_or(0)
                        ),
                        if status.upstream.is_some() {
                            palette.insert
                        } else {
                            palette.muted
                        },
                    );
                    if let Some(comparison) = wb.comparison.as_ref() {
                        wb_badge(
                            ui,
                            &format!(
                                "vs {}: {} ahead / {} behind",
                                comparison.target, comparison.ahead, comparison.behind
                            ),
                            palette.warning,
                        );
                    }
                });
                ui.add_space(4.0);
            }
            let merge_base = wb
                .comparison
                .as_ref()
                .map(|comparison| comparison.merge_base.clone());
            if wb.graph.is_empty() {
                wb_text(ui, "No commits yet.", palette.muted, 11.5);
            }
            egui::ScrollArea::vertical()
                .id_salt("wb-graph")
                .max_height(260.0)
                .show(ui, |ui| {
                    for node in wb.graph.clone() {
                        let selected = wb.selected_commit.as_deref() == Some(node.oid.as_str());
                        ui.horizontal_wrapped(|ui| {
                            let lane_indent = "  ".repeat(node.lane.min(8));
                            ui.label(
                                RichText::new(format!("{lane_indent}●"))
                                    .monospace()
                                    .size(11.0)
                                    .color(if selected { palette.accent } else { palette.insert }),
                            );
                            ui.label(
                                RichText::new(&node.oid[..node.oid.len().min(8)])
                                    .monospace()
                                    .size(10.5)
                                    .color(palette.muted),
                            );
                            if merge_base.as_deref() == Some(node.oid.as_str()) {
                                wb_badge(ui, "merge-base", palette.warning);
                            }
                            for reference in &node.refs {
                                let color = match reference.kind {
                                    RefKind::Head => palette.accent,
                                    RefKind::Branch => palette.insert,
                                    RefKind::Remote => palette.keyword,
                                    RefKind::Tag => palette.warning,
                                };
                                let reference_label = if reference.kind == RefKind::Tag {
                                    format!("tag:{}", reference.name)
                                } else {
                                    reference.name.clone()
                                };
                                wb_badge(ui, &reference_label, color);
                            }
                            if dialog_small_button(
                                ui,
                                if selected { "Selected" } else { "Details" },
                                DialogButtonKind::Secondary,
                                !busy,
                                palette,
                            )
                            .clicked()
                            {
                                *action = Some(WorkAction::LoadCommit(node.oid.clone()));
                            }
                            ui.label(
                                RichText::new(format!("{} · {}", node.subject, node.author))
                                    .size(11.0)
                                    .color(palette.text),
                            );
                        });
                    }
                });
        },
    );
    if let Some(details) = wb.details.clone() {
        wb_card(
            ui,
            palette,
            "COMMIT DETAILS",
            details.node.as_ref().map(|node| node.oid.as_str()),
            |ui| {
                if let Some(node) = details.node.as_ref() {
                    ui.label(
                        RichText::new(&node.subject)
                            .strong()
                            .size(13.0)
                            .color(palette.text),
                    );
                    wb_text(
                        ui,
                        &format!("{} <{}> · {}", node.author, node.email, node.date),
                        palette.muted,
                        11.5,
                    );
                    wb_text(
                        ui,
                        &format!("Parents: {}", node.parents.join(", ")),
                        palette.muted,
                        11.0,
                    );
                    if !node.body.is_empty() && node.body != node.subject {
                        wb_mono(ui, &node.body, palette);
                    }
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        if dialog_small_button(
                            ui,
                            "Cherry-pick",
                            DialogButtonKind::Secondary,
                            !busy,
                            palette,
                        )
                        .clicked()
                        {
                            *action = Some(WorkAction::CherryPick(node.oid.clone()));
                        }
                        if dialog_small_button(
                            ui,
                            "Revert",
                            DialogButtonKind::Secondary,
                            !busy,
                            palette,
                        )
                        .clicked()
                        {
                            *action = Some(WorkAction::Revert(node.oid.clone()));
                        }
                        if dialog_small_button(
                            ui,
                            "Use for reset",
                            DialogButtonKind::Secondary,
                            !busy,
                            palette,
                        )
                        .clicked()
                        {
                            wb.reset_rev = node.oid.clone();
                        }
                    });
                }
                if !details.files.is_empty() {
                    ui.add_space(5.0);
                    dialog_caps(ui, "FILES", palette.muted);
                    for file in &details.files {
                        ui.horizontal_wrapped(|ui| {
                            wb_badge(
                                ui,
                                file.status.trim(),
                                if file.status.starts_with('D') {
                                    palette.error
                                } else {
                                    palette.insert
                                },
                            );
                            ui.label(
                                RichText::new(&file.path)
                                    .monospace()
                                    .size(11.0)
                                    .color(palette.text),
                            );
                            if dialog_small_button(
                                ui,
                                "File history",
                                DialogButtonKind::Secondary,
                                !busy,
                                palette,
                            )
                            .clicked()
                            {
                                wb.history_path = file.path.clone();
                                *action = Some(WorkAction::LoadFileHistory(file.path.clone()));
                            }
                        });
                    }
                }
                if !details.diff_stat.trim().is_empty() {
                    wb_mono(ui, details.diff_stat.trim(), palette);
                }
                if !details.diff.trim().is_empty() {
                    egui::ScrollArea::both()
                        .id_salt("wb-commit-diff")
                        .max_height(200.0)
                        .show(ui, |ui| wb_mono(ui, details.diff.trim(), palette));
                }
            },
        );
    }
    wb_card(ui, palette, "BLAME VIEW", None, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Path").size(11.0).color(palette.muted));
            wb_input(ui, &mut wb.blame_path, "src/main.rs", 220.0, palette);
            if !active_rel.is_empty()
                && dialog_small_button(
                    ui,
                    &format!("Use active: {active_rel}"),
                    DialogButtonKind::Secondary,
                    !busy,
                    palette,
                )
                .clicked()
            {
                wb.blame_path = active_rel.to_owned();
            }
            ui.label(RichText::new("Lines").size(11.0).color(palette.muted));
            wb_input(ui, &mut wb.blame_start, "start", 60.0, palette);
            wb_input(ui, &mut wb.blame_end, "end", 60.0, palette);
            if dialog_small_button(
                ui,
                "Load blame",
                DialogButtonKind::Primary,
                !busy && !wb.blame_path.trim().is_empty(),
                palette,
            )
            .clicked()
            {
                let start = wb.blame_start.trim().parse::<u32>().ok();
                let end = wb.blame_end.trim().parse::<u32>().ok();
                *action = Some(WorkAction::LoadBlame {
                    path: wb.blame_path.trim().to_owned(),
                    start,
                    end,
                });
            }
        });
        if let Some((path, lines)) = wb.blame.clone() {
            ui.add_space(5.0);
            wb_text(ui, &format!("Blame for {path}"), palette.accent, 11.5);
            egui::ScrollArea::both()
                .id_salt("wb-blame")
                .max_height(220.0)
                .show(ui, |ui| {
                    for line in lines {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(format!("{:>4}", line.line))
                                    .monospace()
                                    .size(10.5)
                                    .color(palette.muted),
                            );
                            if dialog_small_button(
                                ui,
                                &line.oid[..line.oid.len().min(8)],
                                DialogButtonKind::Secondary,
                                !busy && !line.oid.is_empty(),
                                palette,
                            )
                            .on_hover_text(format!(
                                "{} <{}> {} · {}",
                                line.author, line.author, line.date, line.summary
                            ))
                            .clicked()
                            {
                                *action = Some(WorkAction::LoadCommit(line.oid.clone()));
                            }
                            ui.label(
                                RichText::new(format!(
                                    "{} · {}",
                                    line.author,
                                    line.date.split(' ').next().unwrap_or(&line.date)
                                ))
                                .size(10.5)
                                .color(palette.muted),
                            );
                            ui.label(
                                RichText::new(line.content.as_str())
                                    .monospace()
                                    .size(10.5)
                                    .color(palette.text),
                            );
                        });
                    }
                });
        }
    });
    wb_card(ui, palette, "LINE & FILE HISTORY", None, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Path").size(11.0).color(palette.muted));
            wb_input(ui, &mut wb.history_path, "src/main.rs", 220.0, palette);
            if !active_rel.is_empty()
                && dialog_small_button(
                    ui,
                    "Use active file",
                    DialogButtonKind::Secondary,
                    !busy,
                    palette,
                )
                .clicked()
            {
                wb.history_path = active_rel.to_owned();
            }
            if dialog_small_button(
                ui,
                "File history",
                DialogButtonKind::Primary,
                !busy && !wb.history_path.trim().is_empty(),
                palette,
            )
            .clicked()
            {
                *action = Some(WorkAction::LoadFileHistory(
                    wb.history_path.trim().to_owned(),
                ));
            }
            ui.label(RichText::new("Line").size(11.0).color(palette.muted));
            wb_input(ui, &mut wb.history_line, "1", 55.0, palette);
            if dialog_small_button(
                ui,
                "Line history",
                DialogButtonKind::Secondary,
                !busy
                    && !wb.history_path.trim().is_empty()
                    && wb.history_line.trim().parse::<u32>().is_ok(),
                palette,
            )
            .clicked()
            {
                *action = Some(WorkAction::LoadLineHistory {
                    path: wb.history_path.trim().to_owned(),
                    line: wb.history_line.trim().parse().unwrap_or(1),
                });
            }
        });
        if let Some((path, nodes)) = wb.file_history.clone() {
            ui.add_space(5.0);
            wb_text(ui, &format!("File history: {path}"), palette.accent, 11.5);
            for node in nodes {
                show_history_node_row(ui, palette, busy, &node, action);
            }
        }
        if let Some((path, line, nodes)) = wb.line_history.clone() {
            ui.add_space(5.0);
            wb_text(
                ui,
                &format!("Line history: {path}:{line}"),
                palette.accent,
                11.5,
            );
            for node in nodes {
                show_history_node_row(ui, palette, busy, &node, action);
            }
        }
    });
    wb_card(ui, palette, "REWRITE & CLEANUP ALTERNATIVES", None, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Reset target").size(11.0).color(palette.muted));
            wb_input(ui, &mut wb.reset_rev, "HEAD~1", 150.0, palette);
            for mode in [ResetMode::Soft, ResetMode::Mixed, ResetMode::Hard] {
                if dialog_small_button(
                    ui,
                    &format!("Reset {}", mode.label()),
                    if mode == ResetMode::Hard {
                        DialogButtonKind::Danger
                    } else {
                        DialogButtonKind::Secondary
                    },
                    !busy && !wb.reset_rev.trim().is_empty(),
                    palette,
                )
                .on_hover_text(mode.description())
                .clicked()
                {
                    *action = Some(WorkAction::Reset {
                        rev: wb.reset_rev.trim().to_owned(),
                        mode,
                    });
                }
            }
        });
        wb_text(
            ui,
            "Interactive-style alternatives: squash recent commits, reword the latest, or remove the latest commit while keeping its changes staged.",
            palette.muted,
            11.0,
        );
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Squash last").size(11.0).color(palette.muted));
            wb_input(ui, &mut wb.cleanup_count, "2", 45.0, palette);
            wb_input(
                ui,
                &mut wb.cleanup_message,
                "Replacement commit message",
                250.0,
                palette,
            );
            if dialog_small_button(
                ui,
                "Squash",
                DialogButtonKind::Secondary,
                !busy
                    && wb.cleanup_count.trim().parse::<usize>().is_ok_and(|count| count >= 2)
                    && !wb.cleanup_message.trim().is_empty(),
                palette,
            )
            .clicked()
            {
                *action = Some(WorkAction::Squash {
                    count: wb.cleanup_count.trim().parse().unwrap_or(2),
                    message: wb.cleanup_message.trim().to_owned(),
                });
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Reword latest").size(11.0).color(palette.muted));
            wb_input(
                ui,
                &mut wb.reword_message,
                "New message for HEAD",
                250.0,
                palette,
            );
            if dialog_small_button(
                ui,
                "Reword",
                DialogButtonKind::Secondary,
                !busy && !wb.reword_message.trim().is_empty(),
                palette,
            )
            .clicked()
            {
                *action = Some(WorkAction::Reword(wb.reword_message.trim().to_owned()));
            }
            if dialog_small_button(
                ui,
                "Undo last commit (keep changes)",
                DialogButtonKind::Secondary,
                !busy,
                palette,
            )
            .clicked()
            {
                *action = Some(WorkAction::UndoLastCommit);
            }
        });
    });
}

pub(super) fn show_history_node_row(
    ui: &mut egui::Ui,
    palette: &Palette,
    busy: bool,
    node: &CommitNode,
    action: &mut Option<WorkAction>,
) {
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(&node.oid[..node.oid.len().min(8)])
                .monospace()
                .size(10.5)
                .color(palette.accent),
        );
        ui.label(
            RichText::new(format!("{} · {} · {}", node.subject, node.author, node.date))
                .size(11.0)
                .color(palette.text),
        );
        if dialog_small_button(
            ui,
            "Details",
            DialogButtonKind::Secondary,
            !busy,
            palette,
        )
        .clicked()
        {
            *action = Some(WorkAction::LoadCommit(node.oid.clone()));
        }
    });
}

pub(super) fn show_tools_tab(
    ui: &mut egui::Ui,
    wb: &mut GitWorkbench,
    palette: &Palette,
    busy: bool,
    active_rel: &str,
    action: &mut Option<WorkAction>,
) {
    let _ = active_rel;
    wb_card(
        ui,
        palette,
        "REPOSITORIES OVERVIEW",
        Some(&format!("{} repositor{}", wb.repositories.len(), if wb.repositories.len() == 1 { "y" } else { "ies" })),
        |ui| {
            if wb.repositories.is_empty() {
                wb_text(ui, "No repositories discovered in this workspace.", palette.muted, 11.5);
            }
            for repo in wb.repositories.clone() {
                ui.horizontal_wrapped(|ui| {
                    let active = wb.repo.as_deref() == Some(repo.root.as_path());
                    ui.label(
                        RichText::new(&repo.name)
                            .strong()
                            .size(12.0)
                            .color(if active { palette.accent } else { palette.text }),
                    );
                    wb_badge(ui, &repo.branch, palette.insert);
                    wb_badge(
                        ui,
                        &format!("{} changed", repo.entries.len()),
                        if repo.entries.is_empty() {
                            palette.muted
                        } else {
                            palette.warning
                        },
                    );
                    ui.label(
                        RichText::new(repo.root.display().to_string())
                            .size(10.5)
                            .color(palette.muted),
                    );
                    if !active
                        && dialog_small_button(
                            ui,
                            "Use",
                            DialogButtonKind::Primary,
                            !busy,
                            palette,
                        )
                        .clicked()
                    {
                        *action = Some(WorkAction::SelectRepo(repo.root.clone()));
                    }
                    if dialog_small_button(
                        ui,
                        "Open folder",
                        DialogButtonKind::Secondary,
                        !busy,
                        palette,
                    )
                    .clicked()
                    {
                        *action = Some(WorkAction::OpenFolder(repo.root.clone()));
                    }
                });
            }
            for warning in &wb.warnings {
                wb_text(ui, &format!("• {warning}"), palette.warning, 11.0);
            }
        },
    );
    wb_card(
        ui,
        palette,
        "WORKTREES",
        Some(&format!("{} worktree(s)", wb.worktrees.len())),
        |ui| {
            for worktree in wb.worktrees.clone() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(worktree.path.display().to_string())
                            .strong()
                            .size(11.5)
                            .color(palette.text),
                    );
                    if worktree.main {
                        wb_badge(ui, "MAIN", palette.accent);
                    }
                    if let Some(branch) = &worktree.branch {
                        wb_badge(ui, branch, palette.insert);
                    }
                    if worktree.detached {
                        wb_badge(ui, "DETACHED", palette.warning);
                    }
                    if let Some(locked) = &worktree.locked {
                        wb_badge(ui, &format!("LOCKED {locked}"), palette.warning);
                    }
                    if let Some(prunable) = &worktree.prunable {
                        wb_badge(ui, &format!("PRUNABLE {prunable}"), palette.error);
                    }
                    ui.label(
                        RichText::new(&worktree.head[..worktree.head.len().min(10)])
                            .monospace()
                            .size(10.5)
                            .color(palette.muted),
                    );
                    if dialog_small_button(
                        ui,
                        "Open",
                        DialogButtonKind::Secondary,
                        !busy && worktree.path.is_dir(),
                        palette,
                    )
                    .clicked()
                    {
                        *action = Some(WorkAction::OpenFolder(worktree.path.clone()));
                    }
                    if !worktree.main
                        && dialog_small_button(
                            ui,
                            "Remove",
                            DialogButtonKind::Danger,
                            !busy,
                            palette,
                        )
                        .clicked()
                    {
                        *action = Some(WorkAction::RemoveWorktree(worktree.path.clone()));
                    }
                });
            }
            ui.add_space(5.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("New path").size(11.0).color(palette.muted));
                wb_input(
                    ui,
                    &mut wb.worktree_path,
                    "C:\\worktree-path",
                    200.0,
                    palette,
                );
                ui.label(RichText::new("Branch").size(11.0).color(palette.muted));
                wb_input(ui, &mut wb.worktree_branch, "feature/worktree", 160.0, palette);
                ui.checkbox(&mut wb.worktree_create_branch, "New branch");
                if dialog_small_button(
                    ui,
                    "Create worktree",
                    DialogButtonKind::Primary,
                    !busy
                        && !wb.worktree_path.trim().is_empty()
                        && !wb.worktree_branch.trim().is_empty(),
                    palette,
                )
                .clicked()
                {
                    *action = Some(WorkAction::CreateWorktree {
                        path: PathBuf::from(wb.worktree_path.trim()),
                        branch: wb.worktree_branch.trim().to_owned(),
                        create_branch: wb.worktree_create_branch,
                    });
                }
            });
            wb_text(
                ui,
                "Removal never forces: Git refuses to remove a worktree with uncommitted or untracked changes, and the main worktree is protected.",
                palette.muted,
                11.0,
            );
        },
    );
    wb_card(
        ui,
        palette,
        "SUBMODULES",
        Some(&format!("{} submodule(s)", wb.submodules.len())),
        |ui| {
            if wb.submodules.is_empty() {
                wb_text(ui, "No submodules detected.", palette.muted, 11.5);
            }
            for module in wb.submodules.clone() {
                ui.horizontal_wrapped(|ui| {
                    wb_badge(
                        ui,
                        &format!("[{}]", module.status.trim()),
                        if module.status == " " {
                            palette.insert
                        } else {
                            palette.warning
                        },
                    );
                    ui.label(
                        RichText::new(&module.path)
                            .strong()
                            .size(11.5)
                            .color(palette.text),
                    );
                    ui.label(
                        RichText::new(&module.oid[..module.oid.len().min(10)])
                            .monospace()
                            .size(10.5)
                            .color(palette.muted),
                    );
                    if !module.describe.is_empty() {
                        ui.label(
                            RichText::new(&module.describe)
                                .size(10.5)
                                .color(palette.muted),
                        );
                    }
                    if dialog_small_button(
                        ui,
                        "Update",
                        DialogButtonKind::Secondary,
                        !busy,
                        palette,
                    )
                    .clicked()
                    {
                        *action = Some(WorkAction::UpdateSubmodule(Some(module.path.clone())));
                    }
                    if dialog_small_button(
                        ui,
                        "Open",
                        DialogButtonKind::Secondary,
                        !busy,
                        palette,
                    )
                    .clicked()
                    {
                        *action = Some(WorkAction::OpenSubmodule(module.path.clone()));
                    }
                });
            }
            if !wb.submodules.is_empty()
                && dialog_small_button(
                    ui,
                    "Update all submodules",
                    DialogButtonKind::Secondary,
                    !busy,
                    palette,
                )
                .clicked()
            {
                *action = Some(WorkAction::UpdateSubmodule(None));
            }
        },
    );
    wb_card(ui, palette, "GIT LFS", None, |ui| {
        ui.horizontal_wrapped(|ui| {
            wb_badge(
                ui,
                if wb.lfs.installed { "INSTALLED" } else { "NOT INSTALLED" },
                if wb.lfs.installed {
                    palette.insert
                } else {
                    palette.warning
                },
            );
            if !wb.lfs.version.is_empty() {
                ui.label(
                    RichText::new(&wb.lfs.version)
                        .monospace()
                        .size(11.0)
                        .color(palette.muted),
                );
            }
            wb_badge(
                ui,
                if wb.lfs.uses_lfs { "USES LFS" } else { "NO LFS" },
                if wb.lfs.uses_lfs {
                    palette.accent
                } else {
                    palette.muted
                },
            );
        });
        if wb.lfs.uses_lfs {
            wb_text(
                ui,
                &format!(
                    "Tracked LFS files: {} · pointer files detected: {} · LFS locks/smudge downloads are not supported by Nova.",
                    wb.lfs.files.len(),
                    wb.lfs.pointer_files.len()
                ),
                palette.text,
                11.5,
            );
        }
        if let Some(warning) = lfs_warning(&wb.lfs, "Checkout or pull") {
            wb_text(ui, &warning, palette.warning, 11.5);
        } else {
            wb_text(
                ui,
                "LFS status only inspects files and pointer content; Git LFS operations are delegated to the installed Git LFS extension.",
                palette.muted,
                11.0,
            );
        }
        for file in wb.lfs.files.iter().take(20) {
            wb_mono(ui, file, palette);
        }
        for file in wb.lfs.pointer_files.iter().take(10) {
            wb_text(ui, &format!("Unresolved LFS pointer: {file}"), palette.warning, 11.0);
        }
    });
    wb_card(ui, palette, "CREDENTIALS & SSH DIAGNOSTICS", None, |ui| {
        wb_text(
            ui,
            "Diagnostics never display passwords, tokens, or private key contents. Remote userinfo for HTTP(S) is redacted.",
            palette.muted,
            11.0,
        );
        if wb.auth.remotes.is_empty() {
            wb_text(ui, "No remotes configured.", palette.muted, 11.5);
        }
        for remote in &wb.auth.remotes {
            ui.horizontal_wrapped(|ui| {
                wb_badge(ui, &remote.name, palette.accent);
                wb_badge(ui, &remote.kind.to_uppercase(), palette.muted);
                ui.label(
                    RichText::new(&remote.url)
                        .monospace()
                        .size(11.0)
                        .color(palette.text),
                );
            });
        }
        wb_text(
            ui,
            &format!(
                "Credential helpers: {}",
                if wb.auth.credential_helpers.is_empty() {
                    "none configured".to_owned()
                } else {
                    wb.auth.credential_helpers.join(", ")
                }
            ),
            palette.text,
            11.5,
        );
        wb_text(
            ui,
            &format!(
                "SSH agent socket visible: {} · GIT_SSH_COMMAND: {}",
                if wb.auth.ssh_auth_sock_configured { "yes" } else { "no" },
                wb.auth.git_ssh_command.as_deref().unwrap_or("not set")
            ),
            palette.text,
            11.5,
        );
        for warning in &wb.auth.warnings {
            wb_text(ui, &format!("• {warning}"), palette.warning, 11.5);
        }
    });
    wb_card(
        ui,
        palette,
        "REPOSITORY OPERATION LOG",
        Some(&format!("{} recorded", wb.log.records.len())),
        |ui| {
            if wb.log.records.is_empty() {
                wb_text(ui, "No operations recorded yet.", palette.muted, 11.5);
            }
            let mut shown = VecDeque::new();
            for record in wb.log.records.iter().rev().take(30) {
                shown.push_back(record.clone());
            }
            for record in shown {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(record.time_label())
                            .monospace()
                            .size(10.5)
                            .color(palette.muted),
                    );
                    wb_badge(ui, &record.action, palette.accent);
                    wb_text(ui, &record.summary, palette.text, 11.5);
                    ui.label(
                        RichText::new(&record.repo)
                            .size(10.0)
                            .color(palette.muted),
                    );
                });
                if let Some(hint) = &record.undo_hint {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!("Undo hint: {hint}"))
                                .size(10.5)
                                .color(palette.warning),
                        );
                        if dialog_small_button(
                            ui,
                            "Copy hint",
                            DialogButtonKind::Secondary,
                            true,
                            palette,
                        )
                        .clicked()
                        {
                            *action = Some(WorkAction::CopyText(hint.clone()));
                        }
                    });
                }
                ui.add_space(3.0);
            }
        },
    );
}
