use super::*;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct EditorConfig {
    pub font_size: f32,
    pub theme: ThemeChoice,
    pub word_wrap: bool,
    pub indent_size: usize,
    pub format_on_save: bool,
    pub inlay_hints: bool,
    pub vim_mode: bool,
    pub onboarding_complete: bool,
    pub autosave: bool,
    pub autosave_interval_secs: u64,
    #[serde(default = "default_true")]
    pub breadcrumbs: bool,
    #[serde(default = "default_true")]
    pub indent_guides: bool,
    #[serde(default = "default_true")]
    pub minimap: bool,
    #[serde(default = "default_true")]
    pub sticky_scroll: bool,
    #[serde(default = "default_true")]
    pub smooth_scroll: bool,
    #[serde(default = "default_true")]
    pub smooth_caret: bool,
    #[serde(default = "default_true")]
    pub cursor_blink: bool,
    #[serde(default)]
    pub cursor_style: CursorStyle,
    #[serde(default)]
    pub reduced_motion: bool,
    #[serde(default)]
    pub render_whitespace: RenderWhitespace,
    #[serde(default)]
    pub render_line_endings: bool,
    #[serde(default)]
    pub rulers: String,
    #[serde(default)]
    pub explorer_show_hidden: bool,
    #[serde(default)]
    pub explorer_include: String,
    #[serde(default)]
    pub explorer_exclude: String,
    #[serde(default = "default_file_nesting")]
    pub file_nesting: String,
    #[serde(default)]
    pub custom_icons: String,
    #[serde(default)]
    pub search_include: String,
    #[serde(default)]
    pub search_exclude: String,
    #[serde(default)]
    pub rainbow_brackets: bool,
    #[serde(default)]
    pub highlight_current_scope: bool,
    #[serde(default = "default_line_height")]
    pub line_height: f32,
    #[serde(default = "default_font_fallbacks")]
    pub font_fallbacks: String,
    #[serde(default = "default_true")]
    pub font_ligatures: bool,
    #[serde(default)]
    pub language_font_sizes: BTreeMap<String, f32>,
    #[serde(default)]
    pub language_settings: BTreeMap<String, LanguageSettings>,
    #[serde(default)]
    pub ui: UiCustomization,
    #[serde(default = "default_large_file_mode_mb")]
    pub large_file_mode_mb: u64,
    #[serde(default = "default_true")]
    pub watch_external_files: bool,
    #[serde(default = "default_true")]
    pub auto_reload_external: bool,
    #[serde(default = "default_true")]
    pub backup_history: bool,
    #[serde(default = "default_backup_limit")]
    pub backup_limit: usize,
    #[serde(default = "default_chord_timeout_ms")]
    pub chord_timeout_ms: u64,
    #[serde(default)]
    pub theme_overrides: ThemeOverrides,
    #[serde(default)]
    pub settings_version: u32,
    pub keys: Keybindings,
    #[serde(default)]
    pub ai: AiConfig,
    #[serde(default)]
    pub python: PythonConfig,
    #[serde(default)]
    pub lsp: LspConfig,
    #[serde(default)]
    pub terminal: TerminalConfig,
    #[serde(default)]
    pub tasks: TaskConfig,
    #[serde(default)]
    pub diagnostics: DiagnosticsConfig,
    #[serde(default)]
    pub updates: UpdateConfig,
    #[serde(default)]
    pub extensions: ExtensionMarketplaceConfig,
}

fn default_line_height() -> f32 {
    1.3125
}

fn default_font_fallbacks() -> String {
    "Cascadia Mono, Consolas, Segoe UI".to_owned()
}

fn default_file_nesting() -> String {
    "package.json -> package-lock.json, yarn.lock, pnpm-lock.yaml\n*.ts -> *.test.ts, *.spec.ts, *.d.ts\n*.tsx -> *.test.tsx, *.spec.tsx\n*.js -> *.test.js, *.spec.js\n*.py -> test_*.py, *_test.py".to_owned()
}

fn default_large_file_mode_mb() -> u64 {
    64
}

fn default_backup_limit() -> usize {
    20
}

fn default_chord_timeout_ms() -> u64 {
    1000
}

pub const CURRENT_SETTINGS_VERSION: u32 = 5;

impl EditorConfig {
    pub fn migrate(&mut self) -> bool {
        if self.settings_version >= CURRENT_SETTINGS_VERSION {
            return false;
        }
        if self.settings_version == 0 {
            if self.line_height <= 0.0 {
                self.line_height = default_line_height();
            }
            if self.backup_limit == 0 {
                self.backup_limit = default_backup_limit();
            }
            if self.chord_timeout_ms == 0 {
                self.chord_timeout_ms = default_chord_timeout_ms();
            }
            if self.font_fallbacks.trim().is_empty() {
                self.font_fallbacks = default_font_fallbacks();
            }
        }
        if self.settings_version < 3 {
            let keys: Vec<String> = self.language_settings.keys().cloned().collect();
            for key in keys {
                let normalized = normalize_language_key(&key);
                if normalized.as_deref() != Some(key.as_str())
                    && let Some(normalized) = normalized
                    && let Some(value) = self.language_settings.remove(&key)
                {
                    self.language_settings.insert(normalized, value);
                }
            }
        }
        if self.settings_version < 4 {
            if !self.ui.ui_scale.is_finite() || !(0.75..=2.0).contains(&self.ui.ui_scale) {
                self.ui.ui_scale = 1.0;
            }
            if self.ui.locale.trim().is_empty() {
                self.ui.locale = "en".to_owned();
            }
            if self.diagnostics.log_max_kb == 0 {
                self.diagnostics.log_max_kb = 2 * 1024;
            }
            if self.diagnostics.log_keep_files == 0 {
                self.diagnostics.log_keep_files = 5;
            }
        }
        if self.settings_version < 5 {
            self.keys.migrate();
        }
        self.settings_version = CURRENT_SETTINGS_VERSION;
        true
    }

    pub fn ruler_columns(&self) -> Vec<usize> {
        self.rulers
            .split(|ch: char| matches!(ch, ',' | ' ' | ';'))
            .filter_map(|part| part.trim().parse::<usize>().ok())
            .filter(|column| *column > 0)
            .collect()
    }

    pub fn language_settings_for_path(&self, path: Option<&Path>) -> Option<&LanguageSettings> {
        let key = path
            .and_then(|path| path.extension())
            .and_then(|extension| extension.to_str())
            .map(|extension| extension.to_ascii_lowercase());
        if let Some(key) = &key
            && let Some(settings) = self.language_settings.get(key)
        {
            return Some(settings);
        }
        self.language_settings.get("*")
    }

    pub fn tab_size_for_path(&self, path: Option<&Path>) -> usize {
        self.language_settings_for_path(path)
            .and_then(|settings| settings.tab_size)
            .map(|size| size.clamp(1, 16))
            .unwrap_or_else(|| self.indent_size.clamp(1, 16))
    }

    pub fn word_wrap_for_path(&self, path: Option<&Path>) -> bool {
        self.language_settings_for_path(path)
            .and_then(|settings| settings.word_wrap)
            .unwrap_or(self.word_wrap)
    }

    pub fn format_on_save_for_path(&self, path: Option<&Path>) -> bool {
        self.language_settings_for_path(path)
            .and_then(|settings| settings.format_on_save)
            .unwrap_or(self.format_on_save)
    }

    pub fn diagnostics_enabled_for_path(&self, path: Option<&Path>) -> bool {
        self.language_settings_for_path(path)
            .and_then(|settings| settings.diagnostics)
            .unwrap_or(true)
    }

    pub fn formatter_preference_for_path(&self, path: Option<&Path>) -> Option<&str> {
        self.language_settings_for_path(path)
            .and_then(|settings| settings.formatter.as_deref())
            .map(str::trim)
            .filter(|value| !value.is_empty())
    }

    pub fn ruler_columns_for_path(&self, path: Option<&Path>) -> Vec<usize> {
        if let Some(rulers) = self
            .language_settings_for_path(path)
            .and_then(|settings| settings.rulers.as_deref())
        {
            return rulers
                .split(|ch: char| matches!(ch, ',' | ' ' | ';'))
                .filter_map(|part| part.trim().parse::<usize>().ok())
                .filter(|column| *column > 0)
                .collect();
        }
        self.ruler_columns()
    }

    pub fn font_size_for_path(&self, path: Option<&Path>) -> f32 {
        let Some(extension) = path
            .and_then(|path| path.extension())
            .and_then(|extension| extension.to_str())
        else {
            return self.font_size;
        };
        self.language_font_sizes
            .get(&extension.to_ascii_lowercase())
            .or_else(|| self.language_font_sizes.get(extension))
            .copied()
            .filter(|size| *size >= 6.0 && *size <= 96.0)
            .unwrap_or(self.font_size)
    }
}

impl Default for EditorConfig {
    fn default() -> Self {
        Self {
            font_size: 16.0,
            theme: ThemeChoice::Dark,
            word_wrap: false,
            indent_size: 4,
            format_on_save: true,
            inlay_hints: true,
            vim_mode: true,
            onboarding_complete: false,
            autosave: true,
            autosave_interval_secs: 30,
            breadcrumbs: true,
            indent_guides: true,
            minimap: true,
            sticky_scroll: true,
            smooth_scroll: true,
            smooth_caret: true,
            cursor_blink: true,
            cursor_style: CursorStyle::Block,
            reduced_motion: false,
            render_whitespace: RenderWhitespace::None,
            render_line_endings: false,
            rulers: String::new(),
            explorer_show_hidden: false,
            explorer_include: String::new(),
            explorer_exclude: String::new(),
            file_nesting: default_file_nesting(),
            custom_icons: String::new(),
            search_include: String::new(),
            search_exclude: String::new(),
            rainbow_brackets: false,
            highlight_current_scope: false,
            line_height: default_line_height(),
            font_fallbacks: default_font_fallbacks(),
            font_ligatures: true,
            language_font_sizes: BTreeMap::new(),
            language_settings: BTreeMap::new(),
            ui: UiCustomization::default(),
            large_file_mode_mb: default_large_file_mode_mb(),
            watch_external_files: true,
            auto_reload_external: true,
            backup_history: true,
            backup_limit: default_backup_limit(),
            chord_timeout_ms: default_chord_timeout_ms(),
            theme_overrides: ThemeOverrides::default(),
            settings_version: CURRENT_SETTINGS_VERSION,
            keys: Keybindings::default(),
            ai: AiConfig::default(),
            python: PythonConfig::default(),
            lsp: LspConfig::default(),
            terminal: TerminalConfig::default(),
            tasks: TaskConfig::default(),
            diagnostics: DiagnosticsConfig::default(),
            updates: UpdateConfig::default(),
            extensions: ExtensionMarketplaceConfig::default(),
        }
    }
}
