use super::*;

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LayoutPreset {
    #[default]
    Default,
    Focus,
    Classic,
    Custom,
}

impl LayoutPreset {
    pub fn label(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::Focus => "Focus (compact, right panels first)",
            Self::Classic => "Classic (menu bar, explorer left)",
            Self::Custom => "Custom",
        }
    }

    pub const ALL: [Self; 4] = [Self::Default, Self::Focus, Self::Classic, Self::Custom];
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PanelSide {
    #[default]
    Left,
    Right,
}

impl PanelSide {
    pub fn label(self) -> &'static str {
        match self {
            Self::Left => "Left",
            Self::Right => "Right",
        }
    }

    pub const ALL: [Self; 2] = [Self::Left, Self::Right];
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize, Hash)]
#[serde(rename_all = "camelCase")]
pub enum RightPanel {
    #[default]
    Outline,
    AiChat,
    Debug,
}

impl RightPanel {
    pub fn label(self) -> &'static str {
        match self {
            Self::Outline => "Outline",
            Self::AiChat => "AI chat",
            Self::Debug => "Debug",
        }
    }

    pub const ALL: [Self; 3] = [Self::Outline, Self::AiChat, Self::Debug];
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NavigationStyle {
    #[default]
    TopBar,
    ActivityBar,
    MenuBar,
}

impl NavigationStyle {
    pub fn label(self) -> &'static str {
        match self {
            Self::TopBar => "Top bar buttons",
            Self::ActivityBar => "Activity bar",
            Self::MenuBar => "Menu bar",
        }
    }

    pub const ALL: [Self; 3] = [Self::TopBar, Self::ActivityBar, Self::MenuBar];
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TitleBarStyle {
    #[default]
    Native,
    Integrated,
    TrafficLights,
}

impl TitleBarStyle {
    pub fn label(self) -> &'static str {
        match self {
            Self::Native => "Native title bar",
            Self::Integrated => "Integrated custom title bar",
            Self::TrafficLights => "Integrated traffic lights",
        }
    }

    pub fn is_custom(self) -> bool {
        !matches!(self, Self::Native)
    }

    pub const ALL: [Self; 3] = [Self::Native, Self::Integrated, Self::TrafficLights];
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum IconStyle {
    #[default]
    Badges,
    Minimal,
    Hidden,
}

impl IconStyle {
    pub fn label(self) -> &'static str {
        match self {
            Self::Badges => "Colored badges",
            Self::Minimal => "Minimal monochrome badges",
            Self::Hidden => "Hidden file icons",
        }
    }

    pub const ALL: [Self; 3] = [Self::Badges, Self::Minimal, Self::Hidden];
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct StatusBarConfig {
    pub show_language: bool,
    pub show_lsp: bool,
    pub show_ts_stats: bool,
    pub show_git: bool,
    pub show_tasks: bool,
    pub show_tests: bool,
    pub show_debug: bool,
    pub show_cursor: bool,
    pub show_diagnostics: bool,
    pub show_status_text: bool,
    pub show_trust: bool,
    pub hidden_extension_items: BTreeSet<String>,
}

impl Default for StatusBarConfig {
    fn default() -> Self {
        Self {
            show_language: true,
            show_lsp: true,
            show_ts_stats: true,
            show_git: true,
            show_tasks: true,
            show_tests: true,
            show_debug: true,
            show_cursor: true,
            show_diagnostics: true,
            show_status_text: true,
            show_trust: true,
            hidden_extension_items: BTreeSet::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorBlindMode {
    #[default]
    Standard,
    Deuteranopia,
    Protanopia,
    Tritanopia,
}

impl ColorBlindMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Standard => "Standard diagnostics",
            Self::Deuteranopia => "Color-blind safe: deuteranopia (green/red)",
            Self::Protanopia => "Color-blind safe: protanopia (red/green)",
            Self::Tritanopia => "Color-blind safe: tritanopia (blue/yellow)",
        }
    }

    pub const ALL: [Self; 4] = [
        Self::Standard,
        Self::Deuteranopia,
        Self::Protanopia,
        Self::Tritanopia,
    ];
}

fn default_ui_scale() -> f32 {
    1.0
}

fn default_locale() -> String {
    "en".to_owned()
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct UiCustomization {
    pub layout_preset: LayoutPreset,
    pub explorer_side: PanelSide,
    pub show_explorer_panel: bool,
    pub right_panel_order: Vec<RightPanel>,
    pub navigation: NavigationStyle,
    pub compact_mode: bool,
    pub title_bar: TitleBarStyle,
    pub menu_bar: bool,
    pub status_bar: StatusBarConfig,
    pub icon_style: IconStyle,
    pub icon_theme: String,
    pub theme_extension: String,
    #[serde(default = "default_ui_scale")]
    pub ui_scale: f32,
    pub color_blind_palette: ColorBlindMode,
    #[serde(default = "default_locale")]
    pub locale: String,
}

impl Default for UiCustomization {
    fn default() -> Self {
        Self {
            layout_preset: LayoutPreset::Default,
            explorer_side: PanelSide::Left,
            show_explorer_panel: true,
            right_panel_order: RightPanel::ALL.to_vec(),
            navigation: NavigationStyle::TopBar,
            compact_mode: false,
            title_bar: TitleBarStyle::Native,
            menu_bar: false,
            status_bar: StatusBarConfig::default(),
            icon_style: IconStyle::Badges,
            icon_theme: String::new(),
            theme_extension: String::new(),
            ui_scale: default_ui_scale(),
            color_blind_palette: ColorBlindMode::Standard,
            locale: default_locale(),
        }
    }
}

impl UiCustomization {
    pub fn ordered_right_panels(&self) -> Vec<RightPanel> {
        let mut ordered = Vec::new();
        for panel in &self.right_panel_order {
            if !ordered.contains(panel) {
                ordered.push(*panel);
            }
        }
        for panel in RightPanel::ALL {
            if !ordered.contains(&panel) {
                ordered.push(panel);
            }
        }
        ordered
    }

    pub fn apply_preset(&mut self, preset: LayoutPreset) {
        self.layout_preset = preset;
        match preset {
            LayoutPreset::Default => {
                self.explorer_side = PanelSide::Left;
                self.show_explorer_panel = true;
                self.right_panel_order = RightPanel::ALL.to_vec();
                self.navigation = NavigationStyle::TopBar;
                self.compact_mode = false;
                self.menu_bar = false;
            }
            LayoutPreset::Focus => {
                self.explorer_side = PanelSide::Left;
                self.show_explorer_panel = false;
                self.right_panel_order = vec![
                    RightPanel::AiChat,
                    RightPanel::Outline,
                    RightPanel::Debug,
                ];
                self.navigation = NavigationStyle::TopBar;
                self.compact_mode = true;
                self.menu_bar = false;
            }
            LayoutPreset::Classic => {
                self.explorer_side = PanelSide::Left;
                self.show_explorer_panel = true;
                self.right_panel_order = RightPanel::ALL.to_vec();
                self.navigation = NavigationStyle::MenuBar;
                self.compact_mode = false;
                self.menu_bar = true;
            }
            LayoutPreset::Custom => {}
        }
    }

    pub fn move_right_panel(&mut self, panel: RightPanel, delta: i32) {
        let mut order = self.ordered_right_panels();
        let Some(index) = order.iter().position(|item| *item == panel) else {
            return;
        };
        let target = (index as i32 + delta).clamp(0, order.len() as i32 - 1) as usize;
        if target != index {
            order.swap(index, target);
            self.right_panel_order = order;
            self.layout_preset = LayoutPreset::Custom;
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct LanguageSettings {
    pub tab_size: Option<usize>,
    pub word_wrap: Option<bool>,
    pub rulers: Option<String>,
    /// `"lsp"`, `"extension"`, `"none"`, or an extension id.
    pub formatter: Option<String>,
    pub diagnostics: Option<bool>,
    pub format_on_save: Option<bool>,
}

pub fn normalize_language_key(input: &str) -> Option<String> {
    let key = input.trim().trim_start_matches('.').to_ascii_lowercase();
    if key.is_empty()
        || key.len() > 32
        || !key
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '+' || ch == '#' || ch == '*')
    {
        return None;
    }
    Some(key)
}
