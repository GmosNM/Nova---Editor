use super::*;

pub const DEFAULT_EXTENSION_CATALOG_URL: &str =
    "https://gmosnm.github.io/Nova---Editor/extensions/index.json";

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct ExtensionMarketplaceConfig {
    pub catalog_url: String,
    pub show_media: bool,
}

impl Default for ExtensionMarketplaceConfig {
    fn default() -> Self {
        Self {
            catalog_url: DEFAULT_EXTENSION_CATALOG_URL.to_string(),
            show_media: true,
        }
    }
}
