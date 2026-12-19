use super::*;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct PythonConfig {
    pub interpreter: String,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TypeCheckingMode {
    #[default]
    ServerDefault,
    Off,
    Basic,
    Standard,
    Strict,
}

impl TypeCheckingMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::ServerDefault => "Server default",
            Self::Off => "Off",
            Self::Basic => "Basic",
            Self::Standard => "Standard",
            Self::Strict => "Strict",
        }
    }

    pub fn server_value(self) -> Option<&'static str> {
        match self {
            Self::ServerDefault => None,
            Self::Off => Some("off"),
            Self::Basic => Some("basic"),
            Self::Standard => Some("standard"),
            Self::Strict => Some("strict"),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct LspConfig {
    pub type_checking_mode: TypeCheckingMode,
    pub extra_paths: String,
    pub server_settings: String,
    pub format_on_type: bool,
    pub format_on_paste: bool,
    pub diagnostics_ignored: Vec<String>,
    pub approved_server_installs: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CursorStyle {
    #[default]
    Block,
    Line,
    Underline,
}

impl CursorStyle {
    pub fn label(self) -> &'static str {
        match self {
            Self::Block => "Block",
            Self::Line => "Line",
            Self::Underline => "Underline",
        }
    }
}
