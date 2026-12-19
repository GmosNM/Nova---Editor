# Manual verification checklist

These checks complement the automated tests. Run them against a release build (`cargo build --release`) on Windows before publishing a release. Each section lists the automated coverage that backs it; the manual steps cover OS integration, prompts, and rendering that unit tests cannot fully exercise.

## 1. External changes and deletion

Automated reference: `external_watcher_reloads_prompts_keeps_and_handles_deletion`.

1. Open a file in Nova and modify it from another program while the Nova tab is clean. Expected: the tab reloads automatically and the status reports the reload.
2. Make an unsaved edit in Nova, then modify the file on disk. Expected: Nova shows an external-change prompt with **Reload** and **Keep** choices.
3. Choose **Keep**. Expected: the unsaved buffer is retained and remains modified.
4. Repeat and choose **Reload** (or press the prompt's reload action). Expected: the disk contents replace the buffer and the modified flag clears.
5. Delete the open file from another program. Expected: the tab stays open with an externally-deleted indicator; saving reports the error instead of silently recreating the file. Recreate the file on disk and use **File: Reload from disk** to recover.
6. Turn off **Auto-reload external changes** (or the file watcher) in Settings → Files and repeat an external edit. Expected: Nova does not silently replace the buffer; choose **File: Reload from disk** explicitly when ready.

## 2. Crash recovery journal

Automated reference: `crash_recovery_journal_restores_and_resolves_drafts`.

1. Disable autosave, open or create a file, type unsaved changes, and terminate Nova abnormally (Task Manager → End task, not normal close).
2. Start Nova again. Expected: a recovery prompt lists the unsaved draft(s) with file name/content preview.
3. Restore one draft. Expected: the buffer returns as modified with the recovered text; saving writes it to the original path or asks for a path for untitled drafts.
4. Discard another draft. Expected: it disappears from the journal and does not return on the next launch.
5. Delete the original file while Nova is closed, then restore its draft. Expected: Nova opens the draft as untitled/modified rather than failing.
6. Press `Esc` on the recovery prompt. Expected: the prompt closes and recovery can be revisited from the recovery flow on next launch if drafts remain.

## 3. Read-only files and permissions

Automated reference: `read_only_files_block_save_and_autosave_but_keep_recovery_draft`.

1. Set a file's Windows **Read-only** attribute, open it, edit, and press `Ctrl+S`. Expected: save is blocked with a clear read-only status; the buffer stays dirty.
2. Wait for an autosave interval with autosave enabled. Expected: the read-only file on disk is not overwritten; the recovery draft still exists.
3. Remove the read-only attribute and save again. Expected: save succeeds atomically and the modified flag clears.
4. Attempt to save into a directory you cannot write to (or open a file without write permission). Expected: a write-failure status is shown and the buffer stays dirty.

## 4. Backups, local history, and restore diff

Automated reference: `local_history_backups_restore_diff_and_limit`.

1. Enable **Backup history**, open a file, save version A, then edit and save versions B and C.
2. Run **File: Local history and backups**. Expected: entries for A and B appear with byte labels; entries beyond the configured limit are trimmed oldest-first.
3. Select an entry and inspect the restore diff. Expected: removed lines are shown as deletes, added lines as inserts, and unchanged lines as equal.
4. Restore the older entry. Expected: the buffer shows that version, is marked modified, and `Ctrl+Z` restores the previous buffer.
5. Save the restored version and confirm the file on disk matches it.

## 5. Encodings and line endings

Automated reference: `encodings_roundtrip_and_lossy_latin1_save_status`, `line_endings_detect_preserve_and_convert`.

1. Open UTF-8, UTF-8 with BOM, UTF-16 LE, UTF-16 BE, and Latin-1 files. Expected: the status bar shows the detected encoding; non-ASCII text renders correctly.
2. Convert encoding with **Encoding: Convert to …**, save, reopen externally, and verify the bytes/BOM.
3. Save a text containing characters not representable in Latin-1 after converting to ISO-8859-1. Expected: a clear lossy-save status appears.
4. Open files with LF, CRLF, CR, and mixed endings. Expected: the detected ending is shown and mixed endings produce a warning; status-bar marker toggles show the corresponding glyphs.
5. Convert **Line endings: Convert to LF/CRLF/CR**, save, and verify the resulting bytes.

## 6. Large-file mode

Automated reference: `large_document_threshold_switches_mode`, `large_documents_skip_syntax_refresh`, `hundred_mb_large_file_typing_budget`.

1. Open a file larger than the configured threshold (default 64 MB) or above the hard limits (50,000 lines / 4 MB effective byte cap). Expected: large-file mode activates, syntax highlighting/folding are skipped, warnings are not shown as blocking errors, and scrolling/typing remain responsive.
2. Type continuously at the top and middle of the file. Expected: visible lines update without multi-second stalls; switching lines does not freeze the UI.
3. Lower **Large file threshold (MB)** in Settings → Files and reopen a medium file. Expected: large-file mode activates at the new threshold.
4. Toggle word wrap in a large file. Expected: rendering remains usable; turning wrap off restores the virtualized fast path.

## 7. Drag-and-drop and paste image

Automated reference: `drag_drop_opens_files_and_folders`, `paste_image_converts_dib_and_inserts_markdown_or_plain_name`.

1. Drag one or more files from Explorer onto the Nova tab bar/editor. Expected: each file opens in a tab; dragging a folder opens the workspace.
2. Copy an image (snipping tool or browser) and press the paste-image command/action in a Markdown file. Expected: a BMP is saved next to the file and a Markdown image link is inserted.
3. Repeat in a plain-text/non-Markdown file. Expected: the BMP is saved and its file name/path is inserted as plain text rather than Markdown syntax.

## 8. Settings, theme, and customization

Automated reference: `settings_migration_keybindings_validation_and_conflicts`, `settings_import_export_theme_overrides_and_fonts`, `settings_window_renders_all_sections_and_search_finds_command_labels`, `three_step_chords_and_command_scopes_dispatch`.

1. Open Settings. Expected: all nine sections (Editor, Appearance, Files, Terminal, Languages, Git, AI, Keys, Advanced) are reachable; search filters sections and finds commands by label, id, or binding.
2. Enter invalid values (malformed ruler list, out-of-range language font size, bad color token, invalid LSP JSON, invalid shortcut). Expected: validation errors block Apply/Save with specific messages.
3. Export settings to JSON, reset/change values, then import the exported file. Expected: values restore; versioned migration upgrades older settings files and fills missing defaults.
4. Switch themes: Dark, Light, HighContrast. Expected: palette updates globally; token-level color overrides apply and invalid `#RRGGBB` values are rejected.
5. Set font fallbacks to comma-separated names, enable/disable ligatures, set a per-language font size, and change line height. Expected: the editor updates and malformed inputs are validated.
6. In Keys, bind a command to a chord such as `Ctrl+K Ctrl+S`, create a conflict with another command, and reset individual bindings and all bindings. Expected: conflicts are listed per normalized binding and reset restores defaults.

## 9. Editing engine visual checks

Automated reference: `selection_aware_undo_redo_groups_typing_and_restores_selection_metadata`, `surround_pair_parsing_and_selection_variants`, `bracket_jump_and_enclosing_scope`, `rainbow_brackets_bidi_safety_whitespace_and_line_markers`, `snippet_mirroring_maps_stops_and_wider_language_templates`, `randomized_editing_preserves_invariants_and_undo_redo_roundtrips`.

1. Select text and type to replace it; undo/redo. Expected: selection and multi-cursor/box metadata restore alongside text.
2. Surround selections with `()`, `[]`, `{}`, quotes, and typed pairs with spaces; test primary, multiple, and box selections. Expected: pairs wrap each range and undo restores the original selection layout.
3. Place the cursor on nested brackets and run **Jump to matching bracket**. Expected: cursor jumps to the matching pair; current-scope highlight shows enclosing scope.
4. Enable rainbow brackets, visible whitespace cycling, line-ending markers, and rulers. Expected: depth colors nest correctly, whitespace/line-ending glyphs render, and rulers draw at configured columns.
5. Insert a function/for/match snippet; type in the first stop and verify mirrors update, then jump forward/backward through stops including the final empty stop. Expected: mirrored placeholders stay synchronized and `Snippet finished` appears after the last jump.
6. Open a file containing RTL text, emoji, combining marks, and tabs. Expected: cursor movement/selection does not panic or corrupt text; saving and reopening round-trips exactly.

## 10. Sessions and split view

Automated reference: `session_restores_split_cursors_scroll_and_terminal_metadata`.

1. Open multiple tabs, split the editor, scroll tabs to different rows, place cursors, and open terminal sessions with different working directories. Close Nova normally and reopen. Expected: tabs, split layout, cursors, scroll positions, terminal shell/cwd metadata, and workspace restore.
2. Switch tabs and split panes while editing. Expected: syntax/large-mode state stays isolated per document and cursor scroll stays correct.

## 11. Workspace maturity

Automated reference: `workspace_file_roundtrip_multi_root_and_layered_settings`, `workspace_trust_prompt_gating_and_session_persistence`, `workspace_tabs_cycle_pin_recent_and_switcher`, `bookmarks_landmarks_jump_and_session_conversion`, `tab_pin_preview_group_reorder_sticky_and_reopen`, `outline_fallback_lsp_override_breadcrumbs_and_path_crumbs`, `search_editor_regex_replacement_decorations_apply_undo_and_stale_guard`, `quick_open_file_line_symbol_preview_and_split_picker_modes`, `split_presets_orientation_minimize_maximize_and_drop_tab`, `workspace_index_async_rebuild_incremental_symbols_and_root_reset`, `workspace_health_dialogs_and_project_templates`, `full_session_persistence_roundtrips_workspace_tabs_bookmarks_and_split`, and the Explorer/workspace model tests.

1. Open a folder and add a second folder. Save a `.nova-workspace`, reopen it, and confirm both roots and per-workspace overrides restore. Reopen an untrusted workspace and confirm the trust prompt blocks tasks and AI commands until approved.
2. Use the workspace switcher, recent workspaces, and pinning. Run **Workspace: Rebuild symbol index** and the workspace health check; create a project from each template.
3. Click breadcrumb path and symbol items to navigate. Open the outline, filter symbols, toggle follow-cursor and alphabetical sorting, and confirm LSP document symbols replace the fallback parser when available.
4. In Quick Open test fuzzy file matching, recent-file ranking, `:line`, `@` document symbols, `#` workspace symbols, preview on arrow navigation, and split picker mode.
5. Add, jump between, clear temporary landmarks, and remove bookmarks. Reopen them from the bookmarks panel and verify they restore with the session.
6. Create side-by-side and stacked splits, drop tabs between panes, minimize/maximize panes, and apply each layout preset. Pin and preview tabs, assign groups, reorder, close others/right/saved, and reopen a closed tab; editing a preview tab should promote it.
7. In the Explorer test hidden-file toggling, include/exclude filters, nesting rules, custom icons, multi-select, drag move/copy (including Ctrl-drag copy), duplicate, copy path/relative path, open in terminal, and reveal active file.
8. Run the search editor with multiline regex, capture-group replacement, selection/open-editor scopes, and include/exclude globs. Preview decorations, apply to tabs, undo the workspace replace, and confirm a stale disk edit blocks applying with a clear conflict message.
9. Verify `Ctrl+Shift+H` opens the search editor, `F9` toggles a bookmark, `F10`/`Shift+F10` jump bookmarks, and all 0.3 commands are searchable in the command palette.

## 12. Performance smoke check

Run the ignored release benchmarks:

```powershell
cargo test --release --offline ten_thousand_line_typing_budget -- --ignored --nocapture
cargo test --release --offline hundred_mb_large_file_typing_budget -- --ignored --nocapture
cargo test --release --offline large_file_typing_and_project_search -- --ignored --nocapture
```

Expected budgets on the reference machine: 10k-line typing median well under 16.7 ms (60 fps), and 100 MB large-file mode steady typing median under 16.7 ms. The first edit in a 100 MB buffer may take ~250 ms for the initial undo snapshot. Record current results in [BENCHMARKS.md](BENCHMARKS.md).

## 13. Terminal profiles, diagnostics, and tasks

Automated reference: `terminal_profiles_apply_env_cwd_remote_warning_and_startup_hints`, `profile_templates_expand_workspace_variables_for_cwd_and_env`, `bash_and_wsl_shell_integration_emit_command_start_marker`, `powershell_integration_starts_silently_without_echoing_setup`, `cmd_shell_integration_marks_prompt_boundaries_and_cwd_without_leaks`, `resolve_program_in_uses_path_pathext_and_direct_paths`, `terminal_environment_report_surfaces_profile_diagnostics`, `builtin_detection_covers_ecosystems`, `problem_matchers_parse_real_compiler_fixtures`, `variables_dependencies_and_process_commands`, and `task_center_editor_prompt_manager_and_status_bar_render_headless`.

1. Open **Settings → Terminal** and create profiles for PowerShell, cmd, Git Bash, WSL, and a custom shell. Set one profile's working directory to `${workspaceFolder}` or a subfolder, add environment variables using `${workspaceFolder}` and `%VAR%`, select a default profile, and save. Expected: profile validation reports bad or duplicate ids, and new terminals open with the expanded working directory and environment.
2. Open the Terminal Manager and confirm the profile list, default marker, create/launch actions, and **Environment diagnostics** button. Add a profile with a missing executable or missing working directory and check the diagnostics window. Expected: executable resolution, working-directory fallback, shell integration mode, profile env keys, PATH state, remote/WSL boundary warning, and startup hints are shown without leaking env values.
3. Run commands in PowerShell, cmd, Git Bash, and WSL terminals. Expected: prompts are clean (no shell-integration script echo), command records show success/failure and duration, cwd updates through `cd`/`Set-Location`, and full-screen programs such as editors or pagers render and exit normally.
4. Start and cancel long-running commands, then close a terminal with a running job. Expected: Nova asks for confirmation before terminating the process tree, and open tabs/panes restore after a normal restart.
5. Open a workspace containing `Cargo.toml`, `package.json`, `pom.xml`, `build.gradle`, `CMakeLists.txt`, or `Makefile`. Open the Task Center and use **Refresh detected**. Expected: ecosystem tasks appear with the right groups and problem matcher (`$rustc`, `$java`, `$cmake`, and so on).
6. Create a task with arguments, environment variables, a dependency, and a run configuration input, then run it from the Task Center. Expected: the task runs inside the embedded terminal, input prompts substitute `${input:...}`, dependencies run first, output and history are recorded, and unread completion state appears when the terminal is unfocused.
7. Run a task that emits compiler or linter errors for the configured matcher (for example Maven `[ERROR] path:[line,col]`, Gradle/javac `path:line: error`, CMake `CMake Error at file:line`, or gcc/tsc/MSBuild output). Expected: the **Problems** tab lists parsed diagnostics with path, line, column, severity, and message, and clicking a diagnostic opens the file at that location.

## 14. Debugger and testing

Automated reference: `dap_lifecycle_sends_breakpoints_conditions_and_configures_session`, `dap_stack_scopes_lazy_variables_watch_hover_console_and_variable_editing`, `dap_stepping_pause_continue_run_to_cursor_and_loaded_sources`, `dap_timeout_cancels_pending_request_and_session_keeps_responding`, `dap_adapter_crash_marks_error_and_restart_recovers`, `dap_source_map_paths_apply_to_breakpoints_and_breakpoint_events`, `manager_switches_between_multiple_sessions_and_reports_crashes`, `manager_breakpoints_persist_across_workspaces_and_gate_privileged_launches`, `path_mappings_translate_both_directions_and_drive_remote_stack_paths`, `adapter_discovery_finds_direct_paths_and_reports_hints_when_missing`, `builtin_launch_configs_cover_detected_ecosystems_and_merge_overrides`, `scoped_commands_target_file_folder_suite_and_framework`, `custom_suite_runs_in_background_records_results_coverage_and_exports_junit`, `watch_mode_reruns_after_debounced_workspace_change`, and the `testing::{coverage,parse,junit,model}` fixture tests.

1. Open a Cargo, Python, Node/TypeScript, Go, C/C++, or .NET workspace with an installed debug adapter, open the Debug sidebar, pick a generated launch configuration, and start it. Expected: the session connects, threads and call stack appear, and the sidebar shows the session in the picker. Remove the adapter from `PATH` and start again: expected an install prompt with the managed command, logs, and no UI hang.
2. Set a line breakpoint from the gutter (`Ctrl+F9`), edit it (`Alt+F9`) with a condition, hit count, and logpoint, and add function or exception breakpoints from the Breakpoints tab. Run again and verify verified/unverified markers, conditional stops, log output, and persisted breakpoints after reopening the workspace in `.nova/breakpoints.json`.
3. While paused, verify step over/into/out, pause/continue, restart/stop, run-to-cursor (`Shift+F9`), set-next-statement, lazy variable expansion, watch expressions, evaluate console, inline values, hover evaluation, variable editing, loaded sources, and adapter logs. Expected each control updates the paused frame or reports an adapter-unsupported error without blocking the UI.
4. Configure an attach or privileged launch configuration. Expected: a confirmation dialog describes the target before anything starts. Start two sessions and switch between them in the session picker; kill one adapter process externally. Expected: the crashed session shows an error state, restart recovers, and the other session remains usable.
5. Create a workspace with Cargo, pytest/unittest, Jest/Vitest, Go, .NET, and a custom command test suite. Open **Test Explorer**. Expected: the tree groups tests by framework, file, and suite; search and **Failed only** filter rows; selecting a test shows status, duration, failure diff, clickable stack frames, output, and coverage details.
6. Run/debug a single test, file, folder, suite, and framework using the tree buttons, editor code lens, and gutter markers. Expected: only the selected scope runs, status icons and duration update, and failed tests can be rerun with **Rerun Failed**. Verify the command lines target the selected scope for Cargo, unittest, Go, .NET, Jest/Vitest, and pytest.
7. Enable **Coverage** and run tests; open the Coverage tab and use uncovered-line navigation. Expected: line/branch heatmap colors appear in the editor and coverage view, and **Next uncovered** jumps to the next uncovered source line. Enable **Watch**, edit a test file, and verify a debounced rerun occurs. Click **Export JUnit** and confirm `.nova/test-results.xml` contains test cases, failures, and durations.
