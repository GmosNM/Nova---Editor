use super::*;
use crate::extensions::manifest::{
    ConfigPropertySchema, ExtensionManifest, LanguageContribution, StatusAlignment,
};
use crate::extensions::marketplace::{
    RemoteExtension, RemoteLanguage, RemoteSearchResult,
};
use crate::extensions::registry::{MarketplaceScan, PackageReview};
use crate::extensions::{LintDiagnostic, extension_templates};
use std::collections::{BTreeMap, BTreeSet};

const REMOTE_PAGE_SIZE: u32 = 24;

pub(super) enum RemoteJobMessage {
    Search {
        page: u32,
        result: Result<RemoteSearchResult, String>,
    },
    Download {
        extension_id: String,
        display_name: String,
        version: String,
        result: Result<PathBuf, String>,
    },
}

#[derive(Default)]
pub(super) struct ExtensionsUiState {
    pub open: bool,
    pub tab: usize,
    pub query: String,
    pub focus_search: bool,
    pub scan: Option<MarketplaceScan>,
    pub scan_revision: u64,
    pub review: Option<PackageReview>,
    pub trust_signer: bool,
    pub dev_path: String,
    pub log_extension: String,
    pub config_drafts: BTreeMap<(String, String), String>,
    pub config_errors: BTreeMap<(String, String), String>,
    pub template_extension: Option<String>,
    pub remote_results: Vec<RemoteExtension>,
    pub remote_total: u64,
    pub remote_page: u32,
    pub remote_query: String,
    pub remote_has_more: bool,
    pub remote_error: Option<String>,
    pub remote_job: Option<Receiver<RemoteJobMessage>>,
    pub remote_downloading: Option<String>,
    pub remote_staging: Option<PathBuf>,
    pub category_filter: String,
    pub remote_catalog_url: String,
    pub remote_warnings: Vec<String>,
    pub remote_media: extension_media::MarketplaceMedia,
    pub remote_show_media: bool,
    pub remote_review_source: String,
    pub language_catalog: Option<Vec<RemoteExtension>>,
    pub language_catalog_job: Option<Receiver<Result<Vec<RemoteExtension>, String>>>,
    pub language_catalog_source: String,
    pub language_catalog_error: Option<String>,
    pub language_prompt_dismissed: BTreeSet<String>,
}

#[derive(Clone, Debug)]
pub(super) struct LanguagePathTarget {
    pub file_name: String,
    pub extension: Option<String>,
    pub trigger: String,
}

impl LanguagePathTarget {
    pub(super) fn from_path(path: &Path) -> Option<Self> {
        let file_name = path.file_name()?.to_str()?.trim().to_string();
        if file_name.is_empty() {
            return None;
        }
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .map(|extension| extension.trim_start_matches('.').to_ascii_lowercase())
            .filter(|extension| !extension.is_empty());
        let trigger = extension
            .as_ref()
            .map(|extension| format!(".{extension}"))
            .unwrap_or_else(|| file_name.clone());
        Some(Self {
            file_name,
            extension,
            trigger,
        })
    }

    pub(super) fn is_plain_text(&self) -> bool {
        self.extension
            .as_deref()
            .is_some_and(|extension| matches!(extension, "txt" | "text" | "log"))
    }

    fn match_tier(&self, filenames: &[String], extensions: &[String]) -> Option<u8> {
        if filenames
            .iter()
            .any(|candidate| candidate.trim().eq_ignore_ascii_case(&self.file_name))
        {
            return Some(2);
        }
        let extension = self.extension.as_deref()?;
        extensions.iter().any(|candidate| {
            candidate
                .trim()
                .trim_start_matches('.')
                .eq_ignore_ascii_case(extension)
        }).then_some(1)
    }
}

#[derive(Clone, Debug)]
pub(super) enum LanguageExtensionAction {
    Enable {
        extension_id: String,
        display_name: String,
    },
    Download(RemoteExtension),
    Browse {
        query: String,
    },
}

#[derive(Clone, Debug)]
pub(super) struct LanguageExtensionSuggestion {
    pub key: String,
    pub language_label: String,
    pub trigger: String,
    pub action: LanguageExtensionAction,
}

struct DisabledLanguageMatch {
    tier: u8,
    key: String,
    extension_id: String,
    display_name: String,
    language_label: String,
}

struct CatalogLanguageCandidate<'a> {
    tier: u8,
    entry: &'a RemoteExtension,
    language: &'a RemoteLanguage,
}

#[derive(Clone, Debug)]
pub(super) struct ExtensionStatusItem {
    pub extension_id: String,
    pub id: String,
    pub text: String,
    pub tooltip: String,
    pub alignment: StatusAlignment,
    pub command: String,
    pub priority: i32,
}

#[derive(Clone, Debug)]
pub(super) struct ExtensionMenuItem {
    pub extension_id: String,
    pub command: String,
    pub label: String,
    pub group: String,
}

impl EditorApp {
    pub(super) fn open_extension_manager(&mut self, tab: Option<usize>) {
        self.extensions_ui.open = true;
        if let Some(tab) = tab {
            self.extensions_ui.tab = tab.min(3);
        }
        if self.extensions_ui.tab == 0 {
            self.extensions_ui.focus_search = true;
        }
        self.refresh_extensions_scan();
    }

    pub(super) fn active_extension_manifests(&self) -> Vec<&ExtensionManifest> {
        self.extensions
            .registry()
            .active_manifests(self.workspace_trusted())
    }

    pub(super) fn refresh_extensions_scan(&mut self) {
        let revision = self.extensions.revision;
        self.extensions_ui.scan = Some(self.extensions.scan_marketplace());
        self.extensions_ui.scan_revision = revision;
    }

    pub(super) fn poll_extensions(&mut self, ctx: &egui::Context) {
        if !self.extensions.dev_links().is_empty() {
            let changed = self.extensions.poll_dev_reload();
            if !changed.is_empty() {
                self.on_extensions_changed();
                if let Some(message) = self.extensions.status_message.clone() {
                    self.status = message;
                }
            }
            ctx.request_repaint_after(Duration::from_millis(750));
        }
        let workspace_root = self.workspace.root().map(Path::to_path_buf);
        let workspace_trusted = self.workspace_trusted();
        let focused = ctx.input(|input| input.viewport().focused != Some(false));
        self.sync_extension_bridge(focused);
        let extensions = &mut self.extensions;
        let terminal = &mut self.terminal;
        let extensions_bridge = &mut self.extensions_bridge;
        extensions.poll_js_hosts_with_pump(
            workspace_root.as_deref(),
            workspace_trusted,
            &mut |manager| {
                EditorApp::pump_js_terminal(manager, terminal, extensions_bridge);
            },
        );
        self.drain_extension_command_results();
        self.sync_extension_bridge_diagnostics();
        self.process_extension_bridge_requests();
        self.apply_extension_reveals_and_selections();
        self.drain_extension_notifications();
        if self.extensions.has_js_hosts() {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
        self.extensions_ui.remote_media.poll(ctx);
        if self.extensions_ui.remote_media.has_pending() {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
        if self.extensions_ui.remote_job.is_some() {
            let outcome = self
                .extensions_ui
                .remote_job
                .as_ref()
                .and_then(|receiver| match receiver.try_recv() {
                    Ok(message) => Some(Ok(message)),
                    Err(mpsc::TryRecvError::Disconnected) => Some(Err(
                        "Extension marketplace background task stopped unexpectedly".to_string(),
                    )),
                    Err(mpsc::TryRecvError::Empty) => None,
                });
            match outcome {
                Some(Ok(message)) => {
                    self.extensions_ui.remote_job = None;
                    self.handle_remote_job_message(message);
                }
                Some(Err(error)) => {
                    self.extensions_ui.remote_job = None;
                    self.extensions_ui.remote_downloading = None;
                    self.extensions_ui.remote_error = Some(error.clone());
                    self.status = format!("Extension marketplace task failed: {error}");
                }
                None => ctx.request_repaint_after(Duration::from_millis(80)),
            }
        }
        if self.extensions_ui.open {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        self.poll_language_catalog(ctx);
        if self.extension_revision_seen != self.extensions.revision {
            self.on_extensions_changed();
        }
    }

    fn effective_catalog_url(&self) -> String {
        let configured_url = self.extensions_ui.remote_catalog_url.trim().to_string();
        if configured_url.is_empty() {
            crate::extensions::catalog::configured_catalog_url()
        } else {
            configured_url
        }
    }

    fn poll_language_catalog(&mut self, ctx: &egui::Context) {
        let catalog_url = self.effective_catalog_url();
        if !self.extensions_ui.language_catalog_source.is_empty()
            && self.extensions_ui.language_catalog_source != catalog_url
        {
            self.extensions_ui.language_catalog = None;
            self.extensions_ui.language_catalog_error = None;
            self.extensions_ui.language_catalog_job = None;
            self.extensions_ui.language_catalog_source.clear();
        }
        if self.extensions_ui.language_catalog_job.is_some() {
            let outcome = self
                .extensions_ui
                .language_catalog_job
                .as_ref()
                .and_then(|receiver| match receiver.try_recv() {
                    Ok(result) => Some(Ok(result)),
                    Err(mpsc::TryRecvError::Disconnected) => Some(Err(
                        "Language extension catalog task stopped unexpectedly".to_string(),
                    )),
                    Err(mpsc::TryRecvError::Empty) => None,
                });
            match outcome {
                Some(Ok(Ok(entries))) => {
                    self.extensions_ui.language_catalog_job = None;
                    self.extensions_ui.language_catalog = Some(entries);
                    self.extensions_ui.language_catalog_error = None;
                }
                Some(Ok(Err(error))) | Some(Err(error)) => {
                    self.extensions_ui.language_catalog_job = None;
                    self.extensions_ui.language_catalog_error = Some(error);
                }
                None => ctx.request_repaint_after(Duration::from_millis(80)),
            }
        }
        if self.extensions_ui.language_catalog.is_some()
            || self.extensions_ui.language_catalog_error.is_some()
            || self.extensions_ui.language_catalog_job.is_some()
        {
            return;
        }
        let Some(path) = self.file.as_deref() else {
            return;
        };
        if self.extension_language_contribution_for_path(path).is_some() {
            return;
        }
        let Some(target) = LanguagePathTarget::from_path(path) else {
            return;
        };
        if target.is_plain_text() {
            return;
        }
        if let Some(installed) = self.disabled_language_match(&target)
            && !self
                .extensions_ui
                .language_prompt_dismissed
                .contains(&installed.key)
        {
            return;
        }
        let (sender, receiver) = mpsc::channel();
        let thread_url = catalog_url.clone();
        std::thread::spawn(move || {
            let result = crate::extensions::catalog::fetch_catalog(&thread_url)
                .map(|document| document.entries);
            let _ = sender.send(result);
        });
        self.extensions_ui.language_catalog_source = catalog_url;
        self.extensions_ui.language_catalog_job = Some(receiver);
        ctx.request_repaint();
    }

    fn disabled_language_match(&self, target: &LanguagePathTarget) -> Option<DisabledLanguageMatch> {
        let mut best: Option<DisabledLanguageMatch> = None;
        for installed in self.extensions.registry().installed() {
            if installed.enabled {
                continue;
            }
            let extension_id = installed.manifest.id();
            let display_name = installed.manifest.display_name();
            for language in &installed.manifest.contributes.languages {
                if language.id.trim().is_empty() {
                    continue;
                }
                let Some(tier) = target.match_tier(&language.filenames, &language.extensions)
                else {
                    continue;
                };
                let replace = best
                    .as_ref()
                    .is_none_or(|current| tier > current.tier);
                if replace {
                    let language_label = if language.label.trim().is_empty() {
                        language.id.clone()
                    } else {
                        language.label.trim().to_string()
                    };
                    best = Some(DisabledLanguageMatch {
                        tier,
                        key: format!("enable:{extension_id}"),
                        extension_id: extension_id.clone(),
                        display_name: display_name.clone(),
                        language_label,
                    });
                }
            }
        }
        best
    }

    fn catalog_language_candidates<'a>(
        &self,
        entries: &'a [RemoteExtension],
        target: &LanguagePathTarget,
    ) -> Vec<CatalogLanguageCandidate<'a>> {
        let mut candidates = Vec::new();
        for entry in entries {
            let mut best: Option<(u8, &RemoteLanguage)> = None;
            for language in &entry.languages {
                let Some(tier) = target.match_tier(&language.filenames, &language.extensions)
                else {
                    continue;
                };
                if best.is_none_or(|(current, _)| tier > current) {
                    best = Some((tier, language));
                }
            }
            if let Some((tier, language)) = best {
                candidates.push(CatalogLanguageCandidate {
                    tier,
                    entry,
                    language,
                });
            }
        }
        candidates.sort_by(|left, right| {
            right
                .tier
                .cmp(&left.tier)
                .then_with(|| right.entry.verified.cmp(&left.entry.verified))
                .then_with(|| right.entry.downloads.cmp(&left.entry.downloads))
                .then_with(|| right.entry.rating.total_cmp(&left.entry.rating))
                .then_with(|| left.entry.id.cmp(&right.entry.id))
        });
        candidates
    }

    pub(super) fn language_extension_suggestion(
        &self,
    ) -> Option<LanguageExtensionSuggestion> {
        let path = self.file.as_deref()?;
        if self.extension_language_contribution_for_path(path).is_some() {
            return None;
        }
        let target = LanguagePathTarget::from_path(path)?;
        if target.is_plain_text() {
            return None;
        }
        let dismissed = &self.extensions_ui.language_prompt_dismissed;
        if let Some(installed) = self.disabled_language_match(&target)
            && !dismissed.contains(&installed.key)
        {
            return Some(LanguageExtensionSuggestion {
                key: installed.key,
                language_label: installed.language_label,
                trigger: target.trigger,
                action: LanguageExtensionAction::Enable {
                    extension_id: installed.extension_id,
                    display_name: installed.display_name,
                },
            });
        }
        if let Some(entries) = &self.extensions_ui.language_catalog {
            let candidates = self.catalog_language_candidates(entries, &target);
            if let Some(candidate) = candidates.first() {
                let key = format!("download:{}", candidate.entry.id);
                if dismissed.contains(&key) {
                    return None;
                }
                let language_label = if candidate.language.label.trim().is_empty() {
                    candidate.language.id.clone()
                } else {
                    candidate.language.label.trim().to_string()
                };
                return Some(LanguageExtensionSuggestion {
                    key,
                    language_label,
                    trigger: target.trigger,
                    action: LanguageExtensionAction::Download(candidate.entry.clone()),
                });
            }
        } else if self.extensions_ui.language_catalog_error.is_none() {
            return None;
        }
        let extension = target.extension.as_deref()?;
        let key = format!("browse:{extension}");
        if dismissed.contains(&key) {
            return None;
        }
        Some(LanguageExtensionSuggestion {
            key,
            language_label: extension.to_ascii_uppercase(),
            trigger: target.trigger,
            action: LanguageExtensionAction::Browse {
                query: extension.to_string(),
            },
        })
    }

    pub(super) fn show_language_extension_banner(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
    ) {
        let Some(suggestion) = self.language_extension_suggestion() else {
            return;
        };
        let mut clicked_action: Option<LanguageExtensionAction> = None;
        let mut dismissed = false;
        egui::Frame::NONE
            .fill(self.palette.surface)
            .stroke(Stroke::new(1.0, self.palette.accent))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    let detected = match &suggestion.action {
                        LanguageExtensionAction::Enable { .. }
                        | LanguageExtensionAction::Download(_) => format!(
                            "Detected {} ({}) - no active extension provides language support.",
                            suggestion.language_label, suggestion.trigger
                        ),
                        LanguageExtensionAction::Browse { .. } => format!(
                            "No catalog language extension was found for {} files.",
                            suggestion.trigger
                        ),
                    };
                    ui.label(RichText::new(detected).strong().color(self.palette.text));
                    match &suggestion.action {
                        LanguageExtensionAction::Enable {
                            extension_id: _,
                            display_name,
                        } => {
                            ui.label(
                                RichText::new(format!(
                                    "{display_name} is installed but disabled."
                                ))
                                .color(self.palette.muted),
                            );
                            if ui.button(format!("Enable {display_name}")).clicked() {
                                clicked_action = Some(suggestion.action.clone());
                            }
                        }
                        LanguageExtensionAction::Download(entry) => {
                            ui.label(
                                RichText::new(format!(
                                    "Install {} v{} to add it.",
                                    entry.display_name, entry.version
                                ))
                                .color(self.palette.muted),
                            );
                            if ui
                                .button(format!("Download {}", entry.display_name))
                                .clicked()
                            {
                                clicked_action = Some(suggestion.action.clone());
                            }
                        }
                        LanguageExtensionAction::Browse { .. } => {
                            if ui.button("Search marketplace").clicked() {
                                clicked_action = Some(suggestion.action.clone());
                            }
                        }
                    }
                    if ui
                        .button("Dismiss")
                        .on_hover_text("Hide this language suggestion for this session.")
                        .clicked()
                    {
                        dismissed = true;
                    }
                });
            });
        ui.add_space(6.0);
        if dismissed {
            self.extensions_ui
                .language_prompt_dismissed
                .insert(suggestion.key.clone());
            return;
        }
        let Some(action) = clicked_action else {
            return;
        };
        match action {
            LanguageExtensionAction::Enable {
                extension_id,
                display_name,
            } => match self.extensions.set_enabled(&extension_id, true) {
                Ok(()) => {
                    self.on_extensions_changed();
                    self.status = format!("Enabled {display_name} for language support");
                }
                Err(error) => {
                    self.status = format!("Could not enable {display_name}: {error}");
                }
            },
            LanguageExtensionAction::Download(entry) => {
                self.start_remote_download(ctx, entry);
            }
            LanguageExtensionAction::Browse { query } => {
                self.open_extension_manager(Some(0));
                self.extensions_ui.query = query.clone();
                self.extensions_ui.focus_search = true;
                self.start_remote_search(ctx, query, 1, false);
            }
        }
    }

    fn cleanup_remote_staging(&mut self) {
        if let Some(staging) = self.extensions_ui.remote_staging.take() {
            let _ = fs::remove_dir_all(staging);
        }
    }

    fn start_remote_search(
        &mut self,
        ctx: &egui::Context,
        query: String,
        page: u32,
        append: bool,
    ) {
        if self.extensions_ui.remote_job.is_some() {
            return;
        }
        let query = query.trim().to_string();
        let thread_query = query.clone();
        let configured_url = self.extensions_ui.remote_catalog_url.trim().to_string();
        let catalog_url = if configured_url.is_empty() {
            crate::extensions::catalog::configured_catalog_url()
        } else {
            configured_url
        };
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let result = crate::extensions::catalog::search(
                &catalog_url,
                &thread_query,
                page,
                REMOTE_PAGE_SIZE,
            );
            let _ = sender.send(RemoteJobMessage::Search { page, result });
        });
        self.extensions_ui.remote_job = Some(receiver);
        self.extensions_ui.remote_downloading = None;
        self.extensions_ui.remote_error = None;
        if !append {
            self.extensions_ui.remote_query = query.clone();
            self.extensions_ui.remote_results.clear();
            self.extensions_ui.remote_total = 0;
            self.extensions_ui.remote_page = 0;
            self.extensions_ui.remote_has_more = false;
            self.extensions_ui.remote_warnings.clear();
        }
        self.status = if append {
            "Loading more Nova catalog extensions...".to_string()
        } else if query.is_empty() {
            "Loading Nova catalog extensions...".to_string()
        } else {
            format!("Searching Nova catalog for \"{query}\"...")
        };
        ctx.request_repaint();
    }

    fn start_remote_download(&mut self, ctx: &egui::Context, entry: RemoteExtension) {
        if self.extensions_ui.remote_job.is_some() {
            return;
        }
        if self.extensions_ui.review.is_some() {
            self.extensions_ui.remote_error =
                Some("Close the current extension review before downloading another package.".to_string());
            return;
        }
        self.cleanup_remote_staging();
        let root = self.extensions.registry().root().to_path_buf();
        let extension_id = entry.id.clone();
        let display_name = entry.display_name.clone();
        let version = entry.version.clone();
        let thread_entry = entry.clone();
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let result =
                crate::extensions::marketplace::download_and_extract(&thread_entry, &root);
            let _ = sender.send(RemoteJobMessage::Download {
                extension_id,
                display_name,
                version,
                result,
            });
        });
        self.extensions_ui.remote_job = Some(receiver);
        self.extensions_ui.remote_downloading = Some(entry.id.clone());
        self.extensions_ui.remote_error = None;
        self.extensions_ui.remote_review_source = entry.source_label().to_string();
        self.status = format!(
            "Downloading {} v{} from {}...",
            entry.display_name,
            entry.version,
            entry.source_label()
        );
        ctx.request_repaint();
    }

    fn handle_remote_job_message(&mut self, message: RemoteJobMessage) {
        match message {
            RemoteJobMessage::Search { page, result } => match result {
                Ok(result) => {
                    let RemoteSearchResult {
                        total,
                        entries,
                        has_more,
                        warnings,
                    } = result;
                    let page_nonempty = !entries.is_empty();
                    if page <= 1 {
                        self.extensions_ui.remote_results = entries;
                    } else {
                        for entry in entries {
                            if !self
                                .extensions_ui
                                .remote_results
                                .iter()
                                .any(|existing| existing.id == entry.id)
                            {
                                self.extensions_ui.remote_results.push(entry);
                            }
                        }
                    }
                    let total = total.max(self.extensions_ui.remote_results.len() as u64);
                    self.extensions_ui.remote_total = total;
                    self.extensions_ui.remote_page = page;
                    self.extensions_ui.remote_has_more = has_more && page_nonempty;
                    self.extensions_ui.remote_warnings = warnings;
                    self.extensions_ui.remote_error = None;
                    let count = self.extensions_ui.remote_results.len();
                    self.status = if count == 0 {
                        "Nova catalog search returned no compatible packages.".to_string()
                    } else {
                        format!(
                            "Nova catalog: {count} extension(s) shown ({} total)",
                            self.extensions_ui.remote_total
                        )
                    };
                }
                Err(error) => {
                    self.extensions_ui.remote_error = Some(error.clone());
                    self.status = format!("Marketplace search failed: {error}");
                }
            },
            RemoteJobMessage::Download {
                extension_id,
                display_name,
                version,
                result,
            } => {
                self.extensions_ui.remote_downloading = None;
                match result {
                    Ok(path) => match self.extensions.registry().review_package(&path) {
                        Ok(review) => {
                            self.extensions_ui.review = Some(review);
                            self.extensions_ui.trust_signer = false;
                            self.extensions_ui.remote_staging = Some(path);
                            self.extensions_ui.remote_error = None;
                            let origin = if self
                                .extensions_ui
                                .remote_review_source
                                .trim()
                                .is_empty()
                            {
                                "the remote catalog".to_string()
                            } else {
                                self.extensions_ui.remote_review_source.clone()
                            };
                            self.status = format!(
                                "Downloaded {display_name} v{version} from {origin}. Review before installing."
                            );
                        }
                        Err(error) => {
                            let _ = fs::remove_dir_all(&path);
                            let message = format!("Downloaded package could not be reviewed: {error}");
                            self.extensions_ui.remote_error = Some(message.clone());
                            self.status = format!("Extension import failed: {error}");
                        }
                    },
                    Err(error) => {
                        let message = if error.contains(&extension_id) {
                            error
                        } else {
                            format!("{extension_id}: {error}")
                        };
                        self.extensions_ui.remote_error = Some(message.clone());
                        self.status = format!("Extension download failed: {message}");
                    }
                }
            }
        }
    }

    pub(super) fn on_extensions_changed(&mut self) {
        self.extension_revision_seen = self.extensions.revision;
        let manifests = self.active_extension_manifests();
        self.palette = palette_with_extension_theme(
            self.config.theme,
            &self.config.theme_overrides,
            &self.config.ui,
            &manifests,
        );
        if !self.extensions_ui.open {
            self.refresh_extensions_scan();
        }
        self.extension_lint_dirty = true;
        self.extension_lint_ready = Some(Instant::now() + Duration::from_millis(350));
        self.lsp_document_sync_needed = true;
        self.invalidate_wrapped_lines_cache();
        let grammars = self.extensions.loaded_grammars(self.workspace_trusted());
        self.syntax_highlighter.set_extension_grammars(grammars);
        if self.syntax_cache_in_flight {
            self.syntax_stats.in_flight = self.syntax_stats.in_flight.saturating_sub(1);
            self.syntax_cache_in_flight = false;
            self.syntax_cache_receiver = None;
        }
        self.tab_syntax.clear();
        self.syntax_dirty = true;
        let adapters = self.extensions.debug_adapters(self.workspace_trusted());
        self.debug.set_extension_adapters(adapters);
    }

    pub(super) fn extension_context_state(
        &self,
        editor_focused: bool,
        explorer_focused: bool,
        terminal_focused: bool,
    ) -> crate::extensions::context::ContextState {
        let mut context = crate::extensions::context::ContextState::platform_default();
        context.editor_focused = editor_focused;
        context.editor_text_focus = editor_focused;
        context.explorer_focused = explorer_focused;
        context.terminal_focused = terminal_focused;
        context.debug_active = self.debug.active().is_some();
        context.has_workspace = !self.workspace.roots().is_empty();
        context.workspace_trusted = self.workspace_trusted();
        context.is_untitled = self.file.is_none();
        if let Some(path) = self.file.as_deref() {
            context.in_workspace = self
                .workspace
                .roots()
                .iter()
                .any(|root| path.starts_with(root));
            context.resource_scheme = Some("file".to_owned());
            context.resource_extname = path
                .extension()
                .and_then(|extension| extension.to_str())
                .map(|extension| format!(".{}", extension.to_ascii_lowercase()));
            context.resource_language = self.editor_language_id();
            context.resource_filename = path
                .file_name()
                .and_then(|name| name.to_str())
                .map(str::to_owned);
            context.resource_dirname = path
                .parent()
                .map(|parent| parent.display().to_string());
        }
        context
    }

    pub(super) fn enabled_language_contributions(&self) -> Vec<LanguageContribution> {
        let manifests = self.extensions.enabled_manifests();
        crate::extensions::language_contributions(&manifests)
            .into_iter()
            .map(|(_, language)| language)
            .collect()
    }

    pub(super) fn language_profile_for_path(&self, path: Option<&Path>) -> language::LanguageProfile {
        let contributions = self.enabled_language_contributions();
        language::profile_for_path_from_contributions(path, &contributions)
    }

    pub(super) fn language_profile_count(&self) -> usize {
        self.enabled_language_contributions().len()
    }

    pub(super) fn extension_language_contribution_for_path(
        &self,
        path: &Path,
    ) -> Option<LanguageContribution> {
        let contributions = self.enabled_language_contributions();
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_ascii_lowercase);
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .map(|extension| extension.trim_start_matches('.').to_ascii_lowercase());
        for language in &contributions {
            if language.id.trim().is_empty() {
                continue;
            }
            if let Some(file_name) = &file_name
                && language
                    .filenames
                    .iter()
                    .any(|candidate| candidate.eq_ignore_ascii_case(file_name))
            {
                return Some(language.clone());
            }
            if let Some(extension) = &extension
                && language.extensions.iter().any(|candidate| {
                    candidate.trim_start_matches('.').eq_ignore_ascii_case(extension)
                })
            {
                return Some(language.clone());
            }
        }
        None
    }

    pub(super) fn active_extension_language(&self) -> Option<LanguageContribution> {
        let path = self.file.as_deref()?;
        self.extension_language_contribution_for_path(path)
    }

    pub(super) fn extension_language_for_path(&self, path: &Path) -> Option<String> {
        self.extension_language_contribution_for_path(path)
            .map(|language| language.id)
    }

    pub(super) fn extension_menu_items(&self, menu_name: &str) -> Vec<ExtensionMenuItem> {
        let mut items = Vec::new();
        let lower_menu = menu_name.to_ascii_lowercase();
        let editor_focused = lower_menu.starts_with("editor");
        let explorer_focused = lower_menu.starts_with("explorer");
        let terminal_focused = lower_menu.starts_with("terminal");
        let context =
            self.extension_context_state(editor_focused, explorer_focused, terminal_focused);
        for manifest in self.active_extension_manifests() {
            let extension_id = manifest.id();
            for menu in &manifest.contributes.menus {
                if !menu.menu.eq_ignore_ascii_case(menu_name) {
                    continue;
                }
                if !crate::extensions::context::evaluate_when(&menu.when, &context) {
                    continue;
                }
                let command = menu.command.trim();
                if command.is_empty() {
                    continue;
                }
                let label = manifest
                    .contributes
                    .commands
                    .iter()
                    .find(|contribution| contribution.command == command)
                    .map(|contribution| {
                        if contribution.category.trim().is_empty() {
                            contribution.title.trim().to_owned()
                        } else {
                            format!(
                                "{}: {}",
                                contribution.category.trim(),
                                contribution.title.trim()
                            )
                        }
                    })
                    .filter(|label| !label.is_empty())
                    .unwrap_or_else(|| command.to_owned());
                items.push(ExtensionMenuItem {
                    extension_id: extension_id.clone(),
                    command: command.to_owned(),
                    label,
                    group: menu.group.clone(),
                });
            }
        }
        items.sort_by(|left, right| {
            left.group.cmp(&right.group).then_with(|| {
                left.label
                    .to_ascii_lowercase()
                    .cmp(&right.label.to_ascii_lowercase())
            })
        });
        items.dedup_by(|left, right| {
            left.extension_id == right.extension_id && left.command == right.command
        });
        items
    }

    pub(super) fn editor_language_id(&self) -> Option<String> {
        let path = self.file.as_deref()?;
        Some(self.language_id_for_path(path))
    }

    pub(super) fn extension_status_items(&self) -> Vec<ExtensionStatusItem> {
        let hidden = &self.config.ui.status_bar.hidden_extension_items;
        let mut items = Vec::new();
        for manifest in self.active_extension_manifests() {
            let extension_id = manifest.id();
            for item in &manifest.contributes.status_bar {
                let qualified = format!("{extension_id}:{}", item.id);
                if item.text.trim().is_empty()
                    || hidden.contains(&item.id)
                    || hidden.contains(&qualified)
                {
                    continue;
                }
                items.push(ExtensionStatusItem {
                    extension_id: extension_id.clone(),
                    id: item.id.clone(),
                    text: item.text.clone(),
                    tooltip: item.tooltip.clone(),
                    alignment: item.alignment,
                    command: item.command.clone(),
                    priority: item.priority,
                });
            }
        }
        for item in self.extensions.dynamic_status_items() {
            let qualified = format!("{}:{}", item.extension_id, item.id);
            if item.text.trim().is_empty()
                || hidden.contains(&item.id)
                || hidden.contains(&qualified)
            {
                continue;
            }
            items.push(ExtensionStatusItem {
                extension_id: item.extension_id,
                id: item.id,
                text: item.text,
                tooltip: item.tooltip,
                alignment: item.alignment,
                command: item.command,
                priority: item.priority,
            });
        }
        items.sort_by(|a, b| b.priority.cmp(&a.priority).then(a.id.cmp(&b.id)));
        items
    }

    pub(super) fn drain_extension_notifications(&mut self) {
        let notifications = self.extensions.take_js_notifications();
        for notification in notifications {
            let text = match notification.level.as_str() {
                "warning" | "error" => format!("{}: {}", notification.extension_id, notification.message),
                _ => notification.message,
            };
            self.status = text.clone();
            self.announce(text);
        }
    }

    pub(super) fn dispatch_extension_command(&mut self, extension_id: &str, command: &str) {
        let root = self.workspace.root().map(Path::to_path_buf);
        let trusted = self.workspace_trusted();
        match self.extensions.start_js_command(
            extension_id,
            command,
            root.as_deref(),
            trusted,
        ) {
            Ok(true) => {
                self.status = format!("Running {command}");
                self.extensions.status_message = Some(self.status.clone());
                self.extensions.last_error = None;
            }
            Ok(false) => {
                let _ = self.run_extension_command(extension_id, command);
            }
            Err(error) => {
                self.status = format!("Extension command failed: {error}");
                self.extensions.last_error = Some(error);
            }
        }
    }

    pub(super) fn drain_extension_command_results(&mut self) {
        for (_extension_id, _command, result) in self.extensions.take_js_command_results() {
            match result {
                Ok(output) => {
                    let trimmed = output.trim();
                    if !trimmed.is_empty() {
                        self.status = trimmed.lines().next().unwrap_or(trimmed).to_owned();
                        self.extensions.status_message = Some(self.status.clone());
                    }
                    self.extensions.last_error = None;
                }
                Err(error) => {
                    self.status = format!("Extension command failed: {error}");
                    self.extensions.last_error = Some(error);
                }
            }
        }
        self.drain_extension_notifications();
    }

    pub(super) fn run_extension_command(
        &mut self,
        extension_id: &str,
        command: &str,
    ) -> Result<String, String> {
        let root = self.workspace.root().map(Path::to_path_buf);
        let trusted = self.workspace_trusted();
        let result = self
            .extensions
            .run_command(extension_id, command, root.as_deref(), trusted);
        match &result {
            Ok(output) => {
                let trimmed = output.trim();
                self.status = if trimmed.is_empty() {
                    format!("Ran {command}")
                } else {
                    trimmed.lines().next().unwrap_or(trimmed).to_owned()
                };
                self.extensions.status_message = Some(self.status.clone());
                self.extensions.last_error = None;
            }
            Err(error) => {
                self.status = format!("Extension command failed: {error}");
                self.extensions.last_error = Some(error.clone());
            }
        }
        self.drain_extension_notifications();
        result
    }

    pub(super) fn run_extension_status_item(&mut self, item: &ExtensionStatusItem) {
        if item.command.trim().is_empty() {
            self.status = if item.tooltip.trim().is_empty() {
                format!("{}: {}", item.extension_id, item.text)
            } else {
                item.tooltip.clone()
            };
            return;
        }
        self.dispatch_extension_command(&item.extension_id, &item.command);
    }

    pub(super) fn extension_templates(&self) -> Vec<(String, String, String, String)> {
        let manifests = self.active_extension_manifests();
        extension_templates(&manifests)
            .into_iter()
            .map(|(extension_id, template)| {
                (
                    format!("{extension_id}:{}", template.id),
                    template.label.clone(),
                    template.description.clone(),
                    extension_id,
                )
            })
            .collect()
    }

    pub(super) fn extension_template_contribution(
        &self,
        key: &str,
    ) -> Option<crate::extensions::manifest::WorkspaceTemplateContribution> {
        let manifests = self.active_extension_manifests();
        extension_templates(&manifests)
            .into_iter()
            .find(|(extension_id, template)| format!("{extension_id}:{}", template.id) == key)
            .map(|(_, template)| template)
    }

    pub(super) fn apply_extension_format(
        &mut self,
        source: &str,
        only_extension: Option<&str>,
    ) -> Result<Option<(String, String)>, String> {
        let Some(language) = self.editor_language_id() else {
            return Ok(None);
        };
        let root = self.workspace.root().map(Path::to_path_buf);
        let trusted = self.workspace_trusted();
        let file = self.file.clone();
        self.extensions.format_document(
            &language,
            source,
            file.as_deref(),
            root.as_deref(),
            trusted,
            only_extension,
        )
    }

    pub(super) fn replace_active_document_text(&mut self, text: &str) -> bool {
        let normalized: Vec<String> = text
            .replace("\r\n", "\n")
            .replace('\r', "\n")
            .split('\n')
            .map(str::to_owned)
            .collect();
        if normalized == self.lines {
            return false;
        }
        self.record_undo();
        self.lines = normalized;
        self.row = self.row.min(self.lines.len().saturating_sub(1));
        self.col = self.col.min(self.lines[self.row].len());
        self.selection_anchor = None;
        self.extra_cursors.clear();
        self.extra_selections.clear();
        self.box_selection = None;
        self.changed();
        self.sync_lsp_document();
        true
    }

    fn extension_lint_due(&mut self) -> bool {
        if !self.extension_lint_dirty {
            return false;
        }
        if let Some(ready) = self.extension_lint_ready
            && Instant::now() < ready
        {
            return false;
        }
        self.extension_lint_dirty = false;
        self.extension_lint_ready = None;
        true
    }

    pub(super) fn run_extension_linter_if_due(&mut self) {
        if !self.extension_lint_due() {
            return;
        }
        let Some(path) = self.file.clone() else {
            self.lsp.set_extension_diagnostics(None, Vec::new());
            self.extension_lint_key = None;
            return;
        };
        if !self.config.diagnostics_enabled_for_path(Some(&path)) {
            self.lsp.set_extension_diagnostics(Some(&path), Vec::new());
            self.extension_lint_key = None;
            return;
        }
        let Some(language) = self.editor_language_id() else {
            return;
        };
        let trusted = self.workspace_trusted();
        let has_linter = self
            .active_extension_manifests()
            .into_iter()
            .any(|manifest| {
                manifest
                    .contributes
                    .linters
                    .iter()
                    .any(|linter| linter.language.eq_ignore_ascii_case(&language))
            });
        if !has_linter {
            self.lsp.set_extension_diagnostics(Some(&path), Vec::new());
            self.extension_lint_key = None;
            return;
        }
        let source = self.lines.join("\n");
        let key = format!(
            "{}:{}:{}",
            path.display(),
            self.language_version_for_lint(),
            source.len()
        );
        let root = self.workspace.root().map(Path::to_path_buf);
        let (parsed, errors) = self
            .extensions
            .lint_document(&language, &source, root.as_deref(), trusted);
        let diagnostics: Vec<Diagnostic> = parsed
            .into_iter()
            .map(|item| {
                let mut diagnostic = lint_to_diagnostic(&item);
                diagnostic.raw = serde_json::json!({ "source": "extension" });
                diagnostic
            })
            .collect();
        self.lsp.set_extension_diagnostics(Some(&path), diagnostics);
        self.extension_lint_key = Some(key);
        if !errors.is_empty() {
            self.status = format!("Extension linter: {}", errors.join("; "));
        }
    }

    fn language_version_for_lint(&self) -> usize {
        self.lines.len()
    }

    pub(super) fn show_extensions_window(&mut self, ctx: &egui::Context) {
        if !self.extensions_ui.open {
            return;
        }
        if self.extensions_ui.scan.is_none()
            || self.extensions_ui.scan_revision != self.extensions.revision
        {
            self.refresh_extensions_scan();
        }
        let mut open = self.extensions_ui.open;
        egui::Window::new("Extensions")
            .open(&mut open)
            .default_size([880.0, 620.0])
            .min_width(680.0)
            .frame(
                egui::Frame::NONE
                    .fill(self.palette.panel)
                    .stroke(Stroke::new(1.0, self.palette.border))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(egui::Margin::same(14)),
            )
            .show(ctx, |ui| {
                self.show_extensions_contents(ui);
            });
        self.extensions_ui.open = open;
    }

    fn show_extensions_contents(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            for (index, label) in ["Marketplace", "Installed", "Logs", "Developer"].iter().enumerate()
            {
                if ui
                    .selectable_label(self.extensions_ui.tab == index, *label)
                    .clicked()
                {
                    self.extensions_ui.tab = index;
                    if index == 0 {
                        self.extensions_ui.focus_search = true;
                    }
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Refresh").clicked() {
                    self.extensions.reload();
                    self.refresh_extensions_scan();
                }
                let mut allow = self.extensions.allow_unsigned();
                if ui
                    .checkbox(&mut allow, "Allow unsigned packages")
                    .on_hover_text(
                        "Unsigned packages run sandboxed but are not authenticated. Invalid or untrusted signatures are always rejected.",
                    )
                    .changed()
                {
                    self.extensions.set_allow_unsigned(allow);
                }
            });
        });
        if !self.workspace_trusted() {
            ui.label(
                RichText::new(
                    "Workspace is untrusted: extensions requesting workspace or process capabilities are restricted until you trust the workspace.",
                )
                .color(self.palette.warning),
            );
        }
        if let Some(error) = self.extensions.last_error.clone() {
            ui.label(RichText::new(error).color(self.palette.error));
        }
        if let Some(message) = self.extensions.status_message.clone() {
            ui.label(RichText::new(message).color(self.palette.muted));
        }
        ui.separator();
        match self.extensions_ui.tab {
            0 => self.show_marketplace_tab(ui),
            1 => self.show_installed_tab(ui),
            2 => self.show_extension_logs_tab(ui),
            _ => self.show_extension_developer_tab(ui),
        }
    }

    fn show_marketplace_tab(&mut self, ui: &mut egui::Ui) {
        let job_active = self.extensions_ui.remote_job.is_some();
        let remote_downloading = self.extensions_ui.remote_downloading.clone();
        let registry_root = self.extensions.registry().root().to_path_buf();
        let mut start_search = false;
        ui.horizontal(|ui| {
            ui.label("Search");
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.extensions_ui.query)
                    .id(egui::Id::unique("extensions_marketplace_search")),
            );
            if self.extensions_ui.focus_search {
                edit.request_focus();
                self.extensions_ui.focus_search = false;
            }
            let enter = edit.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
            let button_label = if remote_downloading.is_some() {
                "Downloading..."
            } else if job_active {
                "Searching..."
            } else {
                "Search marketplace"
            };
            let button = ui.add_enabled(!job_active, egui::Button::new(button_label));
            if button
                .on_hover_text(
                    "Search the configured Nova extension catalog. Leave the search box empty to browse available extensions.",
                )
                .clicked()
                || (enter && !job_active)
            {
                start_search = true;
            }
            ui.label(
                RichText::new(format!("Registry: {}", registry_root.display()))
                    .color(self.palette.muted),
            );
        });
        ui.horizontal(|ui| {
            ui.label("Catalog URL");
            let edit = ui
                .add(
                    egui::TextEdit::singleline(&mut self.extensions_ui.remote_catalog_url)
                        .id(egui::Id::unique("extensions_catalog_url"))
                        .desired_width(380.0),
                )
                .on_hover_text(
                    "HTTPS JSON catalog hosted on GitHub Pages. Override with NOVA_EXTENSION_CATALOG_URL.",
                );
            if edit.changed() {
                self.base_config.extensions.catalog_url =
                    self.extensions_ui.remote_catalog_url.trim().to_string();
            }
            if edit.lost_focus() {
                self.save_base_config();
            }
            if ui.button("Use default").clicked() {
                self.extensions_ui.remote_catalog_url =
                    crate::settings::DEFAULT_EXTENSION_CATALOG_URL.to_string();
                self.base_config.extensions.catalog_url =
                    self.extensions_ui.remote_catalog_url.clone();
                self.save_base_config();
            }
            let mut show_media = self.extensions_ui.remote_show_media;
            if ui.checkbox(&mut show_media, "Show images").changed() {
                self.extensions_ui.remote_show_media = show_media;
                self.base_config.extensions.show_media = show_media;
                self.save_base_config();
            }
        });
        let mut offline_pick = false;
        let mut categories: Vec<String> = Vec::new();
        if let Some(scan) = &self.extensions_ui.scan {
            for entry in &scan.entries {
                for category in &entry.manifest.categories {
                    if !categories
                        .iter()
                        .any(|existing| existing.eq_ignore_ascii_case(category))
                    {
                        categories.push(category.clone());
                    }
                }
            }
        }
        for entry in &self.extensions_ui.remote_results {
            for category in &entry.categories {
                if !categories
                    .iter()
                    .any(|existing| existing.eq_ignore_ascii_case(category))
                {
                    categories.push(category.clone());
                }
            }
        }
        categories.sort_by_key(|category| category.to_ascii_lowercase());
        ui.horizontal(|ui| {
            ui.label("Category");
            let selected_label = if self.extensions_ui.category_filter.is_empty() {
                "All categories".to_owned()
            } else {
                self.extensions_ui.category_filter.clone()
            };
            egui::ComboBox::from_id_salt("extensions_category_filter")
                .selected_text(selected_label)
                .width(190.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut self.extensions_ui.category_filter,
                        String::new(),
                        "All categories",
                    );
                    for category in &categories {
                        let selected = self
                            .extensions_ui
                            .category_filter
                            .eq_ignore_ascii_case(category);
                        if ui.selectable_label(selected, category).clicked() {
                            self.extensions_ui.category_filter = category.clone();
                        }
                    }
                });
            if ui
                .button("Install from folder (offline)...")
                .on_hover_text(
                    "Review and install a package folder copied to disk without using the marketplace or network.",
                )
                .clicked()
            {
                offline_pick = true;
            }
            if !self.extensions_ui.category_filter.is_empty() {
                if ui.button("Clear filter").clicked() {
                    self.extensions_ui.category_filter.clear();
                }
                ui.label(
                    RichText::new(format!(
                        "Filtering by {} across {} categories",
                        self.extensions_ui.category_filter,
                        categories.len()
                    ))
                    .size(11.0)
                    .color(self.palette.muted),
                );
            }
        });
        let query = self.extensions_ui.query.trim().to_ascii_lowercase();
        let selected_category = self.extensions_ui.category_filter.clone();
        let scan = self.extensions_ui.scan.clone();
        let remote_entries = self.extensions_ui.remote_results.clone();
        let remote_error = self.extensions_ui.remote_error.clone();
        let remote_query = self.extensions_ui.remote_query.clone();
        let remote_total = self.extensions_ui.remote_total;
        let remote_has_more = self.extensions_ui.remote_has_more;
        let remote_warnings = self.extensions_ui.remote_warnings.clone();
        let remote_show_media = self.extensions_ui.remote_show_media;
        let remote_catalog_url = {
            let configured = self.extensions_ui.remote_catalog_url.trim();
            if configured.is_empty() {
                crate::extensions::catalog::configured_catalog_url()
            } else {
                configured.to_string()
            }
        };
        let mut review_request: Option<PackageReview> = None;
        let mut install_request: Option<(PathBuf, bool)> = None;
        let mut remote_download_request: Option<RemoteExtension> = None;
        let mut load_more_request = false;
        egui::ScrollArea::vertical().show(ui, |ui| {
            if let Some(scan) = &scan {
                for error in &scan.errors {
                    ui.label(RichText::new(error).color(self.palette.error));
                }
                ui.label(RichText::new("Local marketplace packages").strong());
                let mut shown = 0usize;
                for entry in &scan.entries {
                    if !selected_category.is_empty()
                        && !entry
                            .manifest
                            .categories
                            .iter()
                            .any(|category| category.eq_ignore_ascii_case(&selected_category))
                    {
                        continue;
                    }
                    let haystack = format!(
                        "{} {} {} {} {}",
                        entry.id(),
                        entry.manifest.display_name(),
                        entry.manifest.description,
                        entry.manifest.publisher,
                        entry.manifest.categories.join(" ")
                    )
                    .to_ascii_lowercase();
                    if !query.is_empty() && !haystack.contains(&query) {
                        continue;
                    }
                    shown += 1;
                    egui::Frame::NONE
                        .fill(self.palette.surface)
                        .stroke(Stroke::new(1.0, self.palette.border))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            let local_icon = if remote_show_media {
                                extension_media::package_asset_path(
                                    &entry.path,
                                    &entry.manifest.icon,
                                )
                                .and_then(|path| {
                                    self.extensions_ui.remote_media.local_texture(
                                        ui.ctx(),
                                        &path,
                                        64,
                                    )
                                })
                            } else {
                                None
                            };
                            ui.horizontal(|ui| {
                                if let Some(texture) = &local_icon {
                                    let size = egui::vec2(32.0, 32.0);
                                    ui.add(
                                        egui::Image::new(egui::load::SizedTexture::new(
                                            texture.id(),
                                            size,
                                        ))
                                        .corner_radius(CornerRadius::same(6)),
                                    );
                                }
                                ui.label(
                                    RichText::new(format!(
                                        "{} v{}",
                                        entry.manifest.display_name(),
                                        entry.manifest.version
                                    ))
                                    .strong(),
                                );
                                ui.label(
                                    RichText::new(format!("by {}", entry.manifest.publisher))
                                        .color(self.palette.muted),
                                );
                                ui.label(RichText::new("Nova extension").color(self.palette.accent));
                                if self.extensions.registry().update_available(entry) {
                                    ui.label(
                                        RichText::new("Update available").color(self.palette.warning),
                                    );
                                } else if self.extensions.registry().get(&entry.id()).is_some() {
                                    ui.label(RichText::new("Installed").color(self.palette.insert));
                                }
                            });
                            if !entry.manifest.description.trim().is_empty() {
                                ui.label(&entry.manifest.description);
                            }
                            if remote_show_media && !entry.manifest.screenshots.is_empty() {
                                ui.horizontal(|ui| {
                                    for shot in entry.manifest.screenshots.iter().take(3) {
                                        if let Some(path) = extension_media::package_asset_path(
                                            &entry.path,
                                            shot,
                                        ) && let Some(texture) =
                                            self.extensions_ui.remote_media.local_texture(
                                                ui.ctx(),
                                                &path,
                                                512,
                                            )
                                        {
                                            let [width, height] = texture.resolution();
                                            let scale = 96.0 / height.max(1) as f32;
                                            let size = egui::vec2(
                                                (width as f32 * scale).min(260.0).max(1.0),
                                                96.0,
                                            );
                                            ui.add(
                                                egui::Image::new(
                                                    egui::load::SizedTexture::new(
                                                        texture.id(),
                                                        size,
                                                    ),
                                                )
                                                .corner_radius(CornerRadius::same(6)),
                                            );
                                        }
                                    }
                                });
                            }
                            if !entry.manifest.categories.is_empty() {
                                ui.label(
                                    RichText::new(format!(
                                        "Categories: {}",
                                        entry.manifest.categories.join(", ")
                                    ))
                                    .size(11.0)
                                    .color(self.palette.muted),
                                );
                            }
                            let signature = entry.signature.label();
                            let signature_color = if entry.signature.installable(false) {
                                self.palette.insert
                            } else if matches!(
                                entry.signature,
                                crate::extensions::signature::SignatureStatus::Invalid(_)
                            ) {
                                self.palette.error
                            } else {
                                self.palette.warning
                            };
                            ui.label(
                                RichText::new(signature)
                                    .size(11.0)
                                    .color(signature_color),
                            );
                            if !entry.capabilities.is_empty() {
                                let caps = entry
                                    .capabilities
                                    .iter()
                                    .map(|capability| capability.label())
                                    .collect::<Vec<_>>()
                                    .join(", ");
                                ui.label(
                                    RichText::new(format!("Capabilities: {caps}"))
                                        .size(11.0)
                                        .color(self.palette.muted),
                                );
                            }
                            ui.horizontal(|ui| {
                                if ui.button("Review").clicked() {
                                    review_request = Some(entry.clone());
                                }
                                let can_install =
                                    entry.installable(self.extensions.allow_unsigned());
                                let response =
                                    ui.add_enabled(can_install, egui::Button::new("Install"));
                                if !can_install {
                                    response.on_hover_text(
                                        "Installation is blocked by signature policy. Review the package to inspect its signature.",
                                    );
                                } else if response.clicked() {
                                    install_request = Some((
                                        entry.path.clone(),
                                        self.extensions.allow_unsigned(),
                                    ));
                                }
                            });
                        });
                    ui.add_space(6.0);
                }
                if shown == 0 {
                    ui.label(
                        RichText::new("No matching extensions in local marketplace packages.")
                            .color(self.palette.muted),
                    );
                }
            }
            ui.add_space(10.0);
            ui.separator();
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Remote catalog").strong().size(14.0));
                ui.label(
                    RichText::new("Nova catalog")
                        .size(11.0)
                        .color(self.palette.accent),
                );
                if job_active && remote_downloading.is_none() {
                    ui.label(RichText::new("Searching...").color(self.palette.accent));
                } else if remote_total > 0 {
                    ui.label(
                        RichText::new(format!("{remote_total} results")).color(self.palette.muted),
                    );
                }
            });
            ui.label(
                RichText::new(
                    "Remote catalog: downloads Nova extension packages on demand from the Nova catalog (GitHub Pages + GitHub Releases, SHA256 verified). Nova installs declarative contributions, sandboxed WASM extensions, and runs JavaScript entry points through the @nova/api host (Node.js and workspace trust required).",
                )
                .size(11.0)
                .color(self.palette.muted),
            );
            ui.label(
                RichText::new(format!("Catalog: {remote_catalog_url}"))
                    .size(11.0)
                    .color(self.palette.muted),
            );
            for warning in &remote_warnings {
                ui.label(
                    RichText::new(format!("Warning: {warning}"))
                        .size(11.0)
                        .color(self.palette.warning),
                );
            }
            if let Some(error) = &remote_error {
                ui.label(RichText::new(error).color(self.palette.error));
            }
            if let Some(downloading) = &remote_downloading {
                ui.label(
                    RichText::new(format!("Downloading {downloading}..."))
                        .size(11.0)
                        .color(self.palette.accent),
                );
            }
            if remote_entries.is_empty() {
                if job_active {
                    ui.label(
                        RichText::new("Loading remote marketplace...")
                            .color(self.palette.muted),
                    );
                } else if !remote_query.is_empty() && remote_error.is_none() {
                    ui.label(
                        RichText::new(format!(
                            "No Nova catalog results for \"{remote_query}\"."
                        ))
                        .color(self.palette.muted),
                    );
                } else if remote_error.is_none() {
                    ui.label(
                        RichText::new(
                            "Search the Nova catalog, or leave the search box empty to browse available extensions.",
                        )
                        .color(self.palette.muted),
                    );
                }
            }
            for entry in &remote_entries {
                if !selected_category.is_empty()
                    && !entry
                        .categories
                        .iter()
                        .any(|category| category.eq_ignore_ascii_case(&selected_category))
                {
                    continue;
                }
                let installed = self.extensions.registry().get(&entry.id);
                let update_available = installed.is_some_and(|extension| {
                    crate::extensions::manifest::version_is_newer(
                        &entry.version,
                        extension.version(),
                    )
                });
                egui::Frame::NONE
                    .fill(self.palette.surface)
                    .stroke(Stroke::new(1.0, self.palette.border))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        let icon_texture = if remote_show_media {
                            entry.icon_url.as_deref().and_then(|url| {
                                self.extensions_ui.remote_media.remote_texture(
                                    ui.ctx(),
                                    url,
                                    &remote_catalog_url,
                                )
                            })
                        } else {
                            None
                        };
                        ui.horizontal(|ui| {
                            if remote_show_media {
                                if let Some(texture) = &icon_texture {
                                    let size = egui::vec2(40.0, 40.0);
                                    ui.add(
                                        egui::Image::new(egui::load::SizedTexture::new(
                                            texture.id(),
                                            size,
                                        ))
                                        .corner_radius(CornerRadius::same(6)),
                                    );
                                } else {
                                    let (rect, _) = ui.allocate_exact_size(
                                        egui::vec2(40.0, 40.0),
                                        Sense::hover(),
                                    );
                                    ui.painter().rect_filled(
                                        rect,
                                        CornerRadius::same(6),
                                        self.palette.border,
                                    );
                                    ui.painter().text(
                                        rect.center(),
                                        Align2::CENTER_CENTER,
                                        entry
                                            .display_name
                                            .chars()
                                            .next()
                                            .unwrap_or('?')
                                            .to_ascii_uppercase()
                                            .to_string(),
                                        FontId::proportional(18.0),
                                        self.palette.muted,
                                    );
                                }
                            }
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "{} v{}",
                                            entry.display_name, entry.version
                                        ))
                                        .strong(),
                                    );
                                    ui.label(
                                        RichText::new(format!("by {}", entry.publisher_display))
                                            .color(self.palette.muted),
                                    );
                                    ui.label(
                                        RichText::new(entry.source_label())
                                            .size(11.0)
                                            .color(self.palette.accent),
                                    );
                                    if entry.community {
                                        ui.label(
                                            RichText::new("Community")
                                                .color(self.palette.muted),
                                        );
                                    }
                                    if entry.verified {
                                        ui.label(
                                            RichText::new("Verified").color(self.palette.accent),
                                        );
                                    }
                                    if update_available {
                                        ui.label(
                                            RichText::new("Update available")
                                                .color(self.palette.warning),
                                        );
                                    } else if installed.is_some() {
                                        ui.label(
                                            RichText::new("Installed").color(self.palette.insert),
                                        );
                                    }
                                });
                                if !entry.description.is_empty() {
                                    ui.label(RichText::new(&entry.description).size(12.0));
                                }
                            });
                        });
                        let mut metadata = Vec::new();
                        if entry.downloads > 0 {
                            metadata.push(format!(
                                "{} downloads",
                                format_marketplace_count(entry.downloads)
                            ));
                        }
                        if entry.installs > 0 {
                            metadata.push(format!(
                                "{} installs",
                                format_marketplace_count(entry.installs)
                            ));
                        }
                        if entry.rating_count > 0 {
                            metadata.push(format!(
                                "{:.1} rating ({})",
                                entry.rating,
                                format_marketplace_count(entry.rating_count)
                            ));
                        }
                        metadata.push(if entry.community {
                            "Community extension · Nova catalog".to_string()
                        } else {
                            format!("Nova extension · {}", entry.source_label())
                        });
                        if !entry.categories.is_empty() {
                            metadata.push(entry.categories.join(", "));
                        }
                        ui.label(
                            RichText::new(metadata.join(" · "))
                                .size(11.0)
                                .color(self.palette.muted),
                        );
                        if remote_show_media && !entry.screenshots.is_empty() {
                            egui::ScrollArea::horizontal()
                                .id_salt(("extensions_remote_shots", &entry.id))
                                .max_height(112.0)
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        for url in &entry.screenshots {
                                            if let Some(texture) = self
                                                .extensions_ui
                                                .remote_media
                                                .remote_texture(
                                                    ui.ctx(),
                                                    url,
                                                    &remote_catalog_url,
                                                )
                                            {
                                                let [width, height] = texture.resolution();
                                                let scale = 100.0 / height.max(1) as f32;
                                                let size = egui::vec2(
                                                    (width as f32 * scale)
                                                        .clamp(20.0, 260.0),
                                                    100.0,
                                                );
                                                ui.add(
                                                    egui::Image::new(
                                                        egui::load::SizedTexture::new(
                                                            texture.id(),
                                                            size,
                                                        ),
                                                    )
                                                    .corner_radius(CornerRadius::same(6)),
                                                );
                                            }
                                        }
                                    });
                                });
                        }
                        ui.horizontal(|ui| {
                            let is_downloading =
                                remote_downloading.as_deref() == Some(entry.id.as_str());
                            let label = if is_downloading {
                                "Downloading..."
                            } else if update_available {
                                "Download update & Review"
                            } else {
                                "Download & Review"
                            };
                            let response =
                                ui.add_enabled(!job_active, egui::Button::new(label));
                            if response.clicked() {
                                remote_download_request = Some(entry.clone());
                            }
                            if let Some(extension) = installed {
                                ui.label(
                                    RichText::new(format!(
                                        "Installed v{}",
                                        extension.version()
                                    ))
                                    .size(11.0)
                                    .color(self.palette.insert),
                                );
                            }
                        });
                    });
                ui.add_space(6.0);
            }
            if remote_has_more && !job_active {
                if ui.button("Load more results").clicked() {
                    load_more_request = true;
                }
            }
        });
        if offline_pick {
            match workspace::pick_folder() {
                Ok(Some(path)) => match self.extensions.registry().review_package(&path) {
                    Ok(review) => {
                        self.extensions_ui.review = Some(review);
                        self.extensions_ui.trust_signer = false;
                        self.extensions_ui.remote_staging = None;
                        self.extensions_ui.remote_error = None;
                    }
                    Err(error) => {
                        let message = format!("Offline package review failed: {error}");
                        self.extensions.last_error = Some(message.clone());
                        self.status = message;
                    }
                },
                Ok(None) => {}
                Err(error) => {
                    let message = format!("Folder picker failed: {error}");
                    self.extensions.last_error = Some(message.clone());
                    self.status = message;
                }
            }
        }
        let ctx = ui.ctx().clone();
        if start_search {
            let query = self.extensions_ui.query.clone();
            self.start_remote_search(&ctx, query, 1, false);
            self.extensions_ui.focus_search = true;
        }
        if load_more_request {
            let query = self.extensions_ui.remote_query.clone();
            let page = self.extensions_ui.remote_page.saturating_add(1);
            self.start_remote_search(&ctx, query, page, true);
        }
        if let Some(review) = review_request {
            self.extensions_ui.review = Some(review);
            self.extensions_ui.trust_signer = false;
        }
        if let Some((path, allow)) = install_request {
            match self.extensions.install(&path, allow, false) {
                Ok(message) => {
                    self.status = message;
                    self.on_extensions_changed();
                }
                Err(error) => {
                    self.status = format!("Extension install failed: {error}");
                }
            }
            self.refresh_extensions_scan();
        }
        if let Some(entry) = remote_download_request {
            self.start_remote_download(&ctx, entry);
        }
    }

    pub(super) fn show_extension_review_window(&mut self, ctx: &egui::Context) {
        let Some(review) = self.extensions_ui.review.clone() else {
            return;
        };
        let remote_review = self.extensions_ui.remote_staging.is_some();
        let dependency_rows = self.extensions.dependency_status(&review.manifest);
        let mut review_open = self.extensions_ui.review.is_some();
        let mut install = false;
        let mut close = false;
        egui::Window::new("Extension review")
            .open(&mut review_open)
            .collapsible(false)
            .default_width(520.0)
            .frame(
                egui::Frame::NONE
                    .fill(self.palette.panel)
                    .stroke(Stroke::new(1.0, self.palette.border))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(egui::Margin::same(14)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(460.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.label(RichText::new(crate::extensions::package_summary(&review)).strong());
                        if self.extensions_ui.remote_show_media {
                            if let Some(icon) = extension_media::package_asset_path(
                                &review.path,
                                &review.manifest.icon,
                            )
                            .and_then(|path| {
                                self.extensions_ui
                                    .remote_media
                                    .local_texture(ui.ctx(), &path, 96)
                            }) {
                                let size = egui::vec2(56.0, 56.0);
                                ui.add(
                                    egui::Image::new(egui::load::SizedTexture::new(
                                        icon.id(),
                                        size,
                                    ))
                                    .corner_radius(CornerRadius::same(8)),
                                );
                            }
                        }
                        ui.label(review.path.display().to_string());
                        if !review.manifest.categories.is_empty() {
                            ui.label(
                                RichText::new(format!(
                                    "Categories: {}",
                                    review.manifest.categories.join(", ")
                                ))
                                .size(11.0)
                                .color(self.palette.muted),
                            );
                        }
                        if remote_review {
                            let origin = if self
                                .extensions_ui
                                .remote_review_source
                                .trim()
                                .is_empty()
                            {
                                "the remote catalog"
                            } else {
                                self.extensions_ui.remote_review_source.as_str()
                            };
                            ui.label(
                                RichText::new(format!(
                                    "Downloaded from {origin}. Declarative contributions and explicit Nova/WASM hooks are imported, and present JavaScript entry points run in the Node.js extension host when Node.js is available and the workspace is trusted."
                                ))
                                .size(11.0)
                                .color(self.palette.accent),
                            );
                        }
                        if self.extensions_ui.remote_show_media
                            && !review.manifest.screenshots.is_empty()
                        {
                            egui::ScrollArea::horizontal()
                                .id_salt("extensions_review_shots")
                                .max_height(140.0)
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        for shot in &review.manifest.screenshots {
                                            if let Some(path) = extension_media::package_asset_path(
                                                &review.path,
                                                shot,
                                            ) && let Some(texture) = self
                                                .extensions_ui
                                                .remote_media
                                                .local_texture(ui.ctx(), &path, 512)
                                            {
                                                let [width, height] = texture.resolution();
                                                let scale = 120.0 / height.max(1) as f32;
                                                let size = egui::vec2(
                                                    (width as f32 * scale).clamp(20.0, 300.0),
                                                    120.0,
                                                );
                                                ui.add(
                                                    egui::Image::new(
                                                        egui::load::SizedTexture::new(
                                                            texture.id(),
                                                            size,
                                                        ),
                                                    )
                                                    .corner_radius(CornerRadius::same(6)),
                                                );
                                            }
                                        }
                                    });
                                });
                        }
                        ui.add_space(4.0);
                        ui.label(RichText::new("Signature").strong());
                        ui.label(review.signature.label());
                        ui.add_space(4.0);
                        ui.label(RichText::new("Requested capabilities").strong());
                        for line in crate::extensions::capability_review_lines(&review) {
                            ui.label(format!("- {line}"));
                        }
                        if !review.capabilities.is_empty() {
                            ui.label(
                                RichText::new(
                                    "Workspace/process capabilities require an explicitly trusted workspace and are stripped while it is untrusted.",
                                )
                                .size(11.0)
                                .color(self.palette.muted),
                            );
                        }
                        if !review.manifest.network_allowlist.is_empty() {
                            ui.label(
                                RichText::new(format!(
                                    "Network allowlist: {}",
                                    review.manifest.network_allowlist.join(", ")
                                ))
                                .size(11.0),
                            );
                        }
                        if !dependency_rows.is_empty() {
                            ui.add_space(4.0);
                            ui.label(RichText::new("Dependencies").strong());
                            for (_, _, satisfied, detail) in &dependency_rows {
                                ui.label(
                                    RichText::new(format!("- {detail}"))
                                        .size(11.5)
                                        .color(if *satisfied {
                                            self.palette.insert
                                        } else {
                                            self.palette.warning
                                        }),
                                );
                            }
                            if dependency_rows.iter().any(|(_, _, satisfied, _)| !satisfied) {
                                ui.label(
                                    RichText::new(
                                        "Unsatisfied dependencies keep this extension inactive after install until they are installed and enabled.",
                                    )
                                    .size(11.0)
                                    .color(self.palette.warning),
                                );
                            }
                        }
                        ui.add_space(4.0);
                        ui.label(RichText::new("Contributions").strong());
                        for line in crate::extensions::contribution_list(&review.manifest) {
                            ui.label(format!("- {line}"));
                        }
                        if !review.warnings.is_empty() {
                            ui.add_space(4.0);
                            ui.label(RichText::new("Warnings").strong().color(self.palette.warning));
                            for warning in &review.warnings {
                                ui.label(
                                    RichText::new(format!("- {warning}"))
                                        .color(self.palette.warning),
                                );
                            }
                        }
                        if !review.manifest.contributes.configuration.properties.is_empty() {
                            ui.add_space(4.0);
                            ui.label(RichText::new("Configuration schema").strong());
                            for (key, schema) in &review.manifest.contributes.configuration.properties {
                                let mut line = format!("- {key}: {}", schema.kind);
                                if let Some(default) = &schema.default {
                                    line.push_str(&format!(" (default {default})"));
                                }
                                if !schema.enum_values.is_empty() {
                                    line.push_str(&format!(" (allowed: {:?})", schema.enum_values));
                                }
                                if !schema.description.trim().is_empty() {
                                    line.push_str(&format!(" - {}", schema.description));
                                }
                                ui.label(line);
                            }
                        }
                        if let Some(theme) = review.manifest.contributes.themes.first() {
                            ui.add_space(4.0);
                            ui.label(RichText::new(format!("Theme preview: {}", theme.label)).strong());
                            let mut manifest = review.manifest.clone();
                            manifest.contributes.themes = vec![theme.clone()];
                            let preview = palette_with_extension_theme(
                                theme.base,
                                &theme.colors,
                                &settings::UiCustomization::default(),
                                &[&manifest],
                            );
                            show_palette_preview(ui, &preview);
                        }
                        if review.manifest.contributes.themes.len() > 1 {
                            ui.label(
                                RichText::new(format!(
                                    "{} color themes included.",
                                    review.manifest.contributes.themes.len()
                                ))
                                .size(11.0)
                                .color(self.palette.muted),
                            );
                        }
                        if remote_review {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(
                                    "Theme packages become available in Settings only after you click Install extension: color themes under Appearance > Extension color theme, icon themes under UI & icons > File icons > Icon theme. Closing this review discards the downloaded package.",
                                )
                                .size(11.0)
                                .color(self.palette.muted),
                            );
                        }
                    });
                ui.add_space(6.0);
                if matches!(
                    review.signature,
                    crate::extensions::signature::SignatureStatus::SignedUntrusted { .. }
                ) {
                    ui.checkbox(
                        &mut self.extensions_ui.trust_signer,
                        "Trust this signer key before installing",
                    );
                }
                if matches!(
                    review.signature,
                    crate::extensions::signature::SignatureStatus::Unsigned
                ) {
                    let mut allow_unsigned = self.extensions.allow_unsigned();
                    if ui
                        .checkbox(&mut allow_unsigned, "Allow unsigned packages")
                        .on_hover_text(
                            "Unsigned packages are not authenticated. They still run sandboxed with declared capabilities and workspace confinement.",
                        )
                        .changed()
                    {
                        self.extensions.set_allow_unsigned(allow_unsigned);
                    }
                }
                let trust_signer = self.extensions_ui.trust_signer;
                let allow_unsigned = self.extensions.allow_unsigned();
                let effective_signature_ok = review.signature.installable(allow_unsigned)
                    || (trust_signer
                        && matches!(
                            review.signature,
                            crate::extensions::signature::SignatureStatus::SignedUntrusted { .. }
                        ));
                ui.horizontal(|ui| {
                    let response = ui.add_enabled(
                        effective_signature_ok,
                        egui::Button::new("Install extension"),
                    );
                    if !effective_signature_ok {
                        response.on_hover_text(
                            "Signature policy blocks this package. Trust the signer, or allow unsigned packages for unsigned packages.",
                        );
                    } else if response.clicked() {
                        install = true;
                    }
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
            });
        if install {
            match self.extensions.install(
                &review.path,
                self.extensions.allow_unsigned(),
                self.extensions_ui.trust_signer,
            ) {
                Ok(message) => {
                    self.status = message;
                    self.on_extensions_changed();
                }
                Err(error) => {
                    self.status = format!("Extension install failed: {error}");
                }
            }
            if remote_review {
                self.cleanup_remote_staging();
            }
            self.extensions_ui.review = None;
            self.refresh_extensions_scan();
            return;
        }
        if close || !review_open {
            if remote_review {
                self.cleanup_remote_staging();
            }
            self.extensions_ui.review = None;
        }
    }

    fn show_installed_tab(&mut self, ui: &mut egui::Ui) {
        let installed: Vec<crate::extensions::registry::InstalledExtension> =
            self.extensions.registry().installed().cloned().collect();
        let query = self.extensions_ui.query.trim().to_ascii_lowercase();
        let mut set_enabled: Option<(String, bool)> = None;
        let mut uninstall: Option<String> = None;
        let mut config_update: Option<(String, String, serde_json::Value)> = None;
        let mut config_reset: Option<String> = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            if installed.is_empty() {
                ui.label(
                    RichText::new("No extensions installed. Use the Marketplace tab or Developer tab to install or link one.")
                        .color(self.palette.muted),
                );
                return;
            }
            for ext in &installed {
                let id = ext.id();
                let haystack = format!(
                    "{} {} {}",
                    id,
                    ext.manifest.display_name(),
                    ext.manifest.description
                )
                .to_ascii_lowercase();
                if !query.is_empty() && !haystack.contains(&query) {
                    continue;
                }
                egui::Frame::NONE
                    .fill(self.palette.surface)
                    .stroke(Stroke::new(1.0, self.palette.border))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{} v{}",
                                    ext.manifest.display_name(),
                                    ext.version()
                                ))
                                .strong(),
                            );
                            ui.label(RichText::new(&id).color(self.palette.muted));
                            if ext.dev {
                                ui.label(RichText::new("dev link").color(self.palette.accent));
                            }
                            if self.workspace_trusted() {
                                if ext.enabled {
                                    ui.label(RichText::new("enabled").color(self.palette.insert));
                                } else {
                                    ui.label(RichText::new("disabled").color(self.palette.muted));
                                }
                            } else if ext.enabled && !ext.manifest.activation_allowed(false) {
                                ui.label(
                                    RichText::new("restricted: workspace untrusted")
                                        .color(self.palette.warning),
                                );
                            } else if ext.enabled {
                                ui.label(RichText::new("enabled").color(self.palette.insert));
                            } else {
                                ui.label(RichText::new("disabled").color(self.palette.muted));
                            }
                        });
                        if !ext.manifest.description.trim().is_empty() {
                            ui.label(&ext.manifest.description);
                        }
                        ui.label(
                            RichText::new(ext.signature.label())
                                .size(11.0)
                                .color(self.palette.muted),
                        );
                        if !ext.warnings.is_empty() {
                            for warning in &ext.warnings {
                                ui.label(
                                    RichText::new(format!("warning: {warning}"))
                                        .size(11.0)
                                        .color(self.palette.warning),
                                );
                            }
                        }
                        ui.horizontal(|ui| {
                            let label = if ext.enabled { "Disable" } else { "Enable" };
                            if ui.button(label).clicked() {
                                set_enabled = Some((id.clone(), !ext.enabled));
                            }
                            if ui.button("Uninstall").clicked() {
                                uninstall = Some(id.clone());
                            }
                        });
                        if !ext.manifest.contributes.configuration.properties.is_empty() {
                            ui.separator();
                            ui.label(RichText::new("Settings").strong());
                            let values = self.extensions.configuration_values(&id);
                            for (key, schema) in &ext.manifest.contributes.configuration.properties {
                                let value = values.get(key).cloned().unwrap_or(serde_json::Value::Null);
                                let draft_key = (id.clone(), key.clone());
                                let initial = config_draft_text(schema, &value);
                                let draft = self
                                    .extensions_ui
                                    .config_drafts
                                    .entry(draft_key.clone())
                                    .or_insert(initial);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(key)
                                            .size(12.0)
                                            .color(self.palette.text),
                                    );
                                    if schema.kind == "boolean" {
                                        let mut checked = value.as_bool().unwrap_or(false);
                                        if ui.checkbox(&mut checked, "").changed() {
                                            config_update = Some((
                                                id.clone(),
                                                key.clone(),
                                                serde_json::Value::Bool(checked),
                                            ));
                                        }
                                    } else if !schema.enum_values.is_empty() {
                                        let current_text =
                                            draft.trim_matches('"').to_string();
                                        egui::ComboBox::from_id_salt((
                                            "ext-config-enum",
                                            id.clone(),
                                            key.clone(),
                                        ))
                                        .selected_text(current_text)
                                        .show_ui(ui, |ui| {
                                            for option in &schema.enum_values {
                                                let option_text = match option {
                                                    serde_json::Value::String(text) => {
                                                        text.clone()
                                                    }
                                                    other => other.to_string(),
                                                };
                                                if ui
                                                    .selectable_label(
                                                        draft.trim_matches('"') == option_text,
                                                        &option_text,
                                                    )
                                                    .clicked()
                                                {
                                                    *draft = option_text.clone();
                                                    config_update = Some((
                                                        id.clone(),
                                                        key.clone(),
                                                        option.clone(),
                                                    ));
                                                }
                                            }
                                        });
                                    } else {
                                        ui.add(egui::TextEdit::singleline(draft).desired_width(220.0));
                                        if ui.button("Apply").clicked() {
                                            match parse_config_draft(schema, draft) {
                                                Ok(value) => {
                                                    self.extensions_ui
                                                        .config_errors
                                                        .remove(&draft_key);
                                                    config_update =
                                                        Some((id.clone(), key.clone(), value));
                                                }
                                                Err(error) => {
                                                    self.extensions_ui
                                                        .config_errors
                                                        .insert(draft_key.clone(), error);
                                                }
                                            }
                                        }
                                    }
                                    if !schema.description.trim().is_empty() {
                                        ui.label(
                                            RichText::new(&schema.description)
                                                .size(11.0)
                                                .color(self.palette.muted),
                                        );
                                    }
                                });
                                if let Some(error) =
                                    self.extensions_ui.config_errors.get(&draft_key)
                                {
                                    ui.label(
                                        RichText::new(error).size(11.0).color(self.palette.error),
                                    );
                                }
                            }
                            if ui.button("Reset settings").clicked() {
                                config_reset = Some(id.clone());
                            }
                        }
                    });
                ui.add_space(6.0);
            }
        });
        if let Some((id, enabled)) = set_enabled {
            if let Err(error) = self.extensions.set_enabled(&id, enabled) {
                self.status = format!("Could not update extension: {error}");
            } else {
                self.on_extensions_changed();
                self.status = format!("{} {id}", if enabled { "Enabled" } else { "Disabled" });
            }
        }
        if let Some(id) = uninstall {
            match self.extensions.uninstall(&id) {
                Ok(()) => {
                    self.on_extensions_changed();
                    self.status = format!("Uninstalled {id}");
                }
                Err(error) => self.status = format!("Uninstall failed: {error}"),
            }
            self.refresh_extensions_scan();
        }
        if let Some((id, key, value)) = config_update {
            if let Err(error) = self.extensions.set_configuration_value(&id, &key, value) {
                self.status = format!("Setting rejected: {error}");
            } else {
                self.on_extensions_changed();
            }
        }
        if let Some(id) = config_reset {
            if let Err(error) = self.extensions.reset_configuration(&id) {
                self.status = format!("Could not reset settings: {error}");
            } else {
                self.extensions_ui
                    .config_drafts
                    .retain(|(extension, _), _| extension != &id);
                self.on_extensions_changed();
            }
        }
    }

    fn show_extension_logs_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Log");
            ui.add(egui::TextEdit::singleline(&mut self.extensions_ui.log_extension).desired_width(220.0));
            if ui.button("Clear logs").clicked() {
                self.extensions.clear_logs();
            }
        });
        let text = if self.extensions_ui.log_extension.trim().is_empty() {
            self.extensions
                .registry()
                .recent_logs()
                .iter()
                .rev()
                .take(300)
                .cloned()
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            self.extensions
                .registry()
                .logs_for(self.extensions_ui.log_extension.trim())
        };
        egui::ScrollArea::both().show(ui, |ui| {
            if text.trim().is_empty() {
                ui.label(RichText::new("No extension logs yet.").color(self.palette.muted));
            } else {
                ui.add(
                    egui::Label::new(RichText::new(text).monospace().size(11.0)).wrap(),
                );
            }
        });
    }

    fn show_extension_developer_tab(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("Development links (hot reload)").strong());
        ui.horizontal(|ui| {
            ui.label("Extension folder");
            ui.add(
                egui::TextEdit::singleline(&mut self.extensions_ui.dev_path)
                    .desired_width(340.0)
                    .hint_text("C:\\path\\to\\extension"),
            );
            if ui.button("Link").clicked() {
                let path = PathBuf::from(self.extensions_ui.dev_path.trim());
                if path.as_os_str().is_empty() {
                    self.status = "Enter an extension folder to link".to_owned();
                } else {
                    match self.extensions.link_dev(&path) {
                        Ok(message) => {
                            self.status = message;
                            self.on_extensions_changed();
                        }
                        Err(error) => self.status = format!("Link failed: {error}"),
                    }
                }
            }
        });
        let mut unlink: Option<String> = None;
        for (id, path) in self.extensions.dev_links() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(&id).strong());
                ui.label(RichText::new(path.display().to_string()).color(self.palette.muted));
                if ui.button("Unlink").clicked() {
                    unlink = Some(id.clone());
                }
            });
        }
        if let Some(id) = unlink {
            if let Err(error) = self.extensions.unlink_dev(&id) {
                self.status = format!("Unlink failed: {error}");
            } else {
                self.status = format!("Unlinked {id}");
                self.on_extensions_changed();
            }
        }
        ui.separator();
        ui.label(RichText::new("Marketplace sources").strong());
        for source in self.extensions.extra_marketplace_sources() {
            ui.label(format!("- {}", source.display()));
        }
        if ui.button("Add package folder or folder of packages").clicked() {
            match workspace::pick_folder() {
                Ok(Some(path)) => {
                    match self.extensions.review(&path) {
                        Ok(review) => {
                            self.extensions.add_marketplace_source(path);
                            self.refresh_extensions_scan();
                            self.extensions_ui.review = Some(review);
                            self.extensions_ui.trust_signer = false;
                            self.extensions_ui.tab = 0;
                        }
                        Err(_) => {
                            self.extensions.add_marketplace_source(path);
                            self.refresh_extensions_scan();
                            self.extensions_ui.tab = 0;
                        }
                    }
                    self.status = "Marketplace source updated".to_owned();
                }
                Ok(None) => {}
                Err(error) => self.status = error,
            }
        }
        ui.separator();
        ui.label(RichText::new("Scaffolding and signing CLI").strong());
        ui.add(
            egui::Label::new(
                RichText::new(
                    "Nova.exe extension scaffold <name> --dir <parent>\nNova.exe extension validate <package-dir> [--trusted-keys <file>]\nNova.exe extension test <package-dir> [--fuel <n>] [--workspace <dir>]\nNova.exe extension keygen --out <file>\nNova.exe extension sign <package-dir> --key <private-key-file>\nNova.exe extension verify <package-dir> --trusted-keys <trusted-keys-file>\nNova.exe extension list",
                )
                .monospace()
                .size(11.0)
                .color(self.palette.muted),
            )
            .wrap(),
        );
        ui.separator();
        ui.label(RichText::new("Community publishing").strong());
        ui.horizontal(|ui| {
            if ui.button("Open submission guide").clicked() {
                let url = format!(
                    "https://github.com/{}/blob/main/community-extensions/README.md",
                    crate::platform::updater::GITHUB_REPOSITORY
                );
                if !crate::terminal::open_external_url(&url) {
                    self.status = format!("Could not open {url}");
                }
            }
            ui.label(
                RichText::new("Sign, upload to community-extensions/, and open a pull request")
                    .size(11.0)
                    .color(self.palette.muted),
            );
        });
        ui.label(
            RichText::new(format!(
                "Logs: {}",
                self.extensions.registry().root().join("logs").display()
            ))
            .size(11.0)
            .color(self.palette.muted),
        );
    }
}

fn config_draft_text(schema: &ConfigPropertySchema, value: &serde_json::Value) -> String {
    if schema.kind == "string" {
        if let Some(text) = value.as_str() {
            return text.to_string();
        }
    }
    match value {
        serde_json::Value::String(text) if schema.kind == "string" => text.clone(),
        other => other.to_string(),
    }
}

fn parse_config_draft(
    schema: &ConfigPropertySchema,
    draft: &str,
) -> Result<serde_json::Value, String> {
    match schema.kind.as_str() {
        "string" => match serde_json::from_str::<serde_json::Value>(draft) {
            Ok(serde_json::Value::String(text)) => Ok(serde_json::Value::String(text)),
            _ => Ok(serde_json::Value::String(draft.to_string())),
        },
        "boolean" => match draft.trim().to_ascii_lowercase().as_str() {
            "true" => Ok(serde_json::Value::Bool(true)),
            "false" => Ok(serde_json::Value::Bool(false)),
            _ => Err("Expected true or false".to_owned()),
        },
        "number" => {
            let parsed: f64 = draft
                .trim()
                .parse()
                .map_err(|_| "Expected a number".to_owned())?;
            serde_json::Number::from_f64(parsed)
                .map(serde_json::Value::Number)
                .ok_or_else(|| "Number is not finite".to_owned())
        }
        "integer" => {
            let parsed: i64 = draft
                .trim()
                .parse()
                .map_err(|_| "Expected an integer".to_owned())?;
            Ok(serde_json::Value::Number(serde_json::Number::from(parsed)))
        }
        _ => serde_json::from_str(draft.trim()).map_err(|error| format!("Invalid JSON: {error}")),
    }
}

fn show_palette_preview(ui: &mut egui::Ui, palette: &Palette) {
    ui.horizontal_wrapped(|ui| {
        for color in [
            palette.bg,
            palette.panel,
            palette.surface,
            palette.border,
            palette.text,
            palette.accent,
            palette.keyword,
            palette.string,
            palette.comment,
            palette.number,
            palette.error,
            palette.warning,
        ] {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
            ui.painter().rect_filled(rect, 3, color);
            ui.painter().rect_stroke(
                rect,
                3,
                Stroke::new(1.0, palette.border),
                egui::StrokeKind::Inside,
            );
        }
    });
}

fn format_marketplace_count(value: u64) -> String {
    if value >= 1_000_000_000 {
        format!("{:.1}B", value as f64 / 1_000_000_000.0)
    } else if value >= 1_000_000 {
        format!("{:.1}M", value as f64 / 1_000_000.0)
    } else if value >= 1_000 {
        format!("{:.1}K", value as f64 / 1_000.0)
    } else {
        value.to_string()
    }
}

fn lint_to_diagnostic(item: &LintDiagnostic) -> Diagnostic {
    let severity = match item.severity.trim().to_ascii_lowercase().as_str() {
        "error" => 1,
        "warning" | "warn" => 2,
        "information" | "info" => 3,
        _ => 4,
    };
    let line = item.line.saturating_sub(1) as u32;
    let start = item.column.saturating_sub(1) as u32;
    Diagnostic {
        line,
        end_line: line,
        start,
        end: start.saturating_add(1),
        severity,
        message: item.message.clone(),
        raw: serde_json::Value::Null,
    }
}
