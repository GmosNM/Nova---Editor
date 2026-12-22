use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

const MAX_THEME_BYTES: u64 = 4 * 1024 * 1024;
const MAX_ASSET_BYTES: u64 = 4 * 1024 * 1024;
const MAX_FONT_BYTES: u64 = 12 * 1024 * 1024;
const MAX_DEFINITIONS: usize = 4096;
const MAX_MAPPINGS: usize = 8192;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconThemeSource {
    pub extension_id: String,
    pub theme_id: String,
    pub label: String,
    pub package_root: PathBuf,
    pub theme_path: String,
    pub mappings: std::collections::BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconFont {
    pub path: PathBuf,
    pub size_percent: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IconVisual {
    Asset(PathBuf),
    Glyph {
        character: char,
        color: Option<[u8; 4]>,
        font_id: Option<String>,
    },
}

#[derive(Clone, Debug, Default)]
pub struct IconTheme {
    pub definitions: HashMap<String, IconVisual>,
    pub fonts: HashMap<String, IconFont>,
    pub file_extensions: HashMap<String, String>,
    pub file_names: HashMap<String, String>,
    pub language_ids: HashMap<String, String>,
    pub folder_names: HashMap<String, String>,
    pub folder_names_expanded: HashMap<String, String>,
    pub root_folder_names: HashMap<String, String>,
    pub root_folder_names_expanded: HashMap<String, String>,
    pub file_default: Option<String>,
    pub folder_default: Option<String>,
    pub folder_expanded_default: Option<String>,
    pub root_folder_default: Option<String>,
    pub root_folder_expanded_default: Option<String>,
}

impl IconTheme {
    pub fn load(source: &IconThemeSource) -> Result<Self, String> {
        let root = fs::canonicalize(&source.package_root)
            .map_err(|error| format!("icon theme package is unavailable: {error}"))?;
        let theme_file = resolve_asset(&root, &root, &source.theme_path, MAX_THEME_BYTES)
            .ok_or_else(|| "icon theme path is missing, invalid or outside the package".to_owned())?;
        let theme_text = fs::read_to_string(&theme_file)
            .map_err(|error| format!("icon theme could not be read: {error}"))?;
        let value: Value = serde_json::from_str(&theme_text)
            .map_err(|error| format!("icon theme is not valid JSON: {error}"))?;
        let object = value
            .as_object()
            .ok_or_else(|| "icon theme must be a JSON object".to_owned())?;
        let theme_dir = theme_file
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| root.clone());

        let mut theme = Self::default();
        theme.file_default = string_field(object.get("file"));
        theme.folder_default = string_field(object.get("folder"));
        theme.folder_expanded_default = string_field(object.get("folderExpanded"));
        theme.root_folder_default = string_field(object.get("rootFolder"));
        theme.root_folder_expanded_default = string_field(object.get("rootFolderExpanded"));
        theme.file_extensions = string_map(object.get("fileExtensions"), true, true);
        theme.file_names = string_map(object.get("fileNames"), true, false);
        theme.language_ids = string_map(object.get("languageIds"), true, true);
        theme.folder_names = string_map(object.get("folderNames"), true, false);
        theme.folder_names_expanded = string_map(object.get("folderNamesExpanded"), true, false);
        theme.root_folder_names = string_map(object.get("rootFolderNames"), true, false);
        theme.root_folder_names_expanded =
            string_map(object.get("rootFolderNamesExpanded"), true, false);

        theme.fonts = parse_fonts(object.get("fonts"), &root, &theme_dir);
        if let Some(definitions) = object.get("iconDefinitions").and_then(Value::as_object) {
            if definitions.len() > MAX_DEFINITIONS {
                return Err("icon theme defines too many icons".to_owned());
            }
            for (id, definition) in definitions {
                let Some(definition) = definition.as_object() else {
                    continue;
                };
                if let Some(icon_path) = definition.get("iconPath").and_then(Value::as_str) {
                    if let Some(asset) = resolve_asset(&root, &theme_dir, icon_path, MAX_ASSET_BYTES) {
                        let supported = asset
                            .extension()
                            .and_then(|extension| extension.to_str())
                            .is_some_and(|extension| {
                                matches!(
                                    extension.to_ascii_lowercase().as_str(),
                                    "svg" | "png"
                                )
                            });
                        if supported {
                            theme
                                .definitions
                                .insert(id.clone(), IconVisual::Asset(asset));
                        }
                    }
                    continue;
                }
                if let Some(font_character) =
                    definition.get("fontCharacter").and_then(Value::as_str)
                {
                    let Some(character) = parse_font_character(font_character) else {
                        continue;
                    };
                    let font_id = string_field(definition.get("fontId"))
                        .filter(|id| !id.trim().is_empty());
                    let color = definition
                        .get("fontColor")
                        .and_then(Value::as_str)
                        .and_then(parse_color);
                    theme.definitions.insert(
                        id.clone(),
                        IconVisual::Glyph {
                            character,
                            color,
                            font_id,
                        },
                    );
                }
            }
        }
        Ok(theme)
    }

    pub fn resolve_file(&self, path: &Path, name: &str) -> Option<&IconVisual> {
        let lower = name.to_ascii_lowercase();
        self.visual(self.file_names.get(&lower))
            .or_else(|| self.visual(self.resolve_extension(&lower)))
            .or_else(|| self.visual(self.resolve_language(path)))
            .or_else(|| self.visual(self.file_default.as_ref()))
    }

    fn visual(&self, definition: Option<&String>) -> Option<&IconVisual> {
        definition.and_then(|definition| self.definitions.get(definition))
    }

    fn resolve_extension(&self, lower_name: &str) -> Option<&String> {
        for (index, _) in lower_name.match_indices('.') {
            let suffix = &lower_name[index + 1..];
            if suffix.is_empty() {
                continue;
            }
            if let Some(definition) = self.file_extensions.get(suffix) {
                return Some(definition);
            }
        }
        None
    }

    fn resolve_language(&self, path: &Path) -> Option<&String> {
        let id = path
            .extension()
            .and_then(|extension| extension.to_str())?
            .trim()
            .to_ascii_lowercase();
        if let Some(definition) = self.language_ids.get(&id) {
            return Some(definition);
        }
        let aliases: &[&str] = match id.as_str() {
            "bash" | "sh" | "shell" | "zsh" | "bashrc" | "zshrc" => {
                &["shellscript", "bash", "shell"]
            }
            "cs" => &["csharp"],
            "md" | "markdown" => &["markdown"],
            "typescriptreact" | "tsx" => &["typescriptreact", "typescript", "tsx"],
            "javascriptreact" | "jsx" => &["javascriptreact", "javascript"],
            "rs" => &["rust"],
            "py" => &["python"],
            "js" | "mjs" | "cjs" => &["javascript"],
            "ts" | "mts" | "cts" => &["typescript"],
            "htm" => &["html"],
            "yml" => &["yaml"],
            "cc" | "cxx" | "c++" | "hpp" | "hh" => &["cpp"],
            "h" => &["c", "cpp"],
            "kt" | "kts" => &["kotlin"],
            "rb" => &["ruby"],
            "ps1" | "psm1" | "psd1" => &["powershell"],
            "json" | "jsonc" => &["json"],
            _ => &[],
        };
        aliases
            .iter()
            .find_map(|alias| self.language_ids.get(*alias))
    }

    pub fn resolve_folder(
        &self,
        name: &str,
        expanded: bool,
        is_root: bool,
    ) -> Option<&IconVisual> {
        let lower = name.to_ascii_lowercase();
        if is_root {
            if expanded {
                self.visual(self.root_folder_names_expanded.get(&lower))
                    .or_else(|| self.visual(self.folder_names_expanded.get(&lower)))
                    .or_else(|| self.visual(self.root_folder_names.get(&lower)))
                    .or_else(|| self.visual(self.folder_names.get(&lower)))
                    .or_else(|| self.visual(self.root_folder_expanded_default.as_ref()))
                    .or_else(|| self.visual(self.root_folder_default.as_ref()))
                    .or_else(|| self.visual(self.folder_expanded_default.as_ref()))
            } else {
                self.visual(self.root_folder_names.get(&lower))
                    .or_else(|| self.visual(self.folder_names.get(&lower)))
                    .or_else(|| self.visual(self.root_folder_default.as_ref()))
                    .or_else(|| self.visual(self.folder_default.as_ref()))
            }
        } else if expanded {
            self.visual(self.folder_names_expanded.get(&lower))
                .or_else(|| self.visual(self.folder_names.get(&lower)))
                .or_else(|| self.visual(self.folder_expanded_default.as_ref()))
        } else {
            self.visual(self.folder_names.get(&lower))
                .or_else(|| self.visual(self.folder_default.as_ref()))
        }
    }
}

fn string_field(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn string_map(
    value: Option<&Value>,
    lowercase_key: bool,
    trim_dot: bool,
) -> HashMap<String, String> {
    let mut result = HashMap::new();
    let Some(object) = value.and_then(Value::as_object) else {
        return result;
    };
    for (key, definition) in object.iter().take(MAX_MAPPINGS) {
        let Some(definition) = definition.as_str() else {
            continue;
        };
        let key = key.trim();
        if key.is_empty() || definition.trim().is_empty() {
            continue;
        }
        let key = if trim_dot {
            key.trim_start_matches('.')
        } else {
            key
        };
        if key.is_empty() {
            continue;
        }
        let key = if lowercase_key {
            key.to_ascii_lowercase()
        } else {
            key.to_owned()
        };
        result.insert(key, definition.trim().to_owned());
    }
    result
}

fn parse_fonts(
    value: Option<&Value>,
    root: &Path,
    theme_dir: &Path,
) -> HashMap<String, IconFont> {
    let mut fonts = HashMap::new();
    let Some(entries) = value.and_then(Value::as_array) else {
        return fonts;
    };
    for entry in entries {
        let Some(id) = string_field(entry.get("id")) else {
            continue;
        };
        let mut resolved = None;
        if let Some(sources) = entry.get("src").and_then(Value::as_array) {
            for source in sources {
                let Some(path) = source.get("path").and_then(Value::as_str) else {
                    continue;
                };
                let supported = Path::new(path)
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .is_some_and(|extension| {
                        matches!(extension.to_ascii_lowercase().as_str(), "ttf" | "otf")
                    });
                if !supported {
                    continue;
                }
                if let Some(asset) = resolve_asset(root, theme_dir, path, MAX_FONT_BYTES) {
                    resolved = Some(asset);
                    break;
                }
            }
        }
        let Some(path) = resolved else {
            continue;
        };
        let size_percent = entry
            .get("size")
            .and_then(Value::as_str)
            .and_then(|size| size.trim().trim_end_matches('%').parse::<u32>().ok())
            .filter(|size| (25..=400).contains(size))
            .unwrap_or(100);
        fonts.insert(id, IconFont { path, size_percent });
    }
    fonts
}

fn parse_font_character(input: &str) -> Option<char> {
    let mut chars = input.chars();
    let first = chars.next()?;
    if first != '\\' {
        return Some(first);
    }
    let rest = chars.as_str();
    let hex = rest
        .strip_prefix('u')
        .or_else(|| rest.strip_prefix('U'))
        .unwrap_or(rest);
    let end = hex
        .find(|character: char| !character.is_ascii_hexdigit())
        .unwrap_or(hex.len());
    u32::from_str_radix(&hex[..end], 16).ok().and_then(char::from_u32)
}

fn parse_color(input: &str) -> Option<[u8; 4]> {
    let value = input.trim().trim_start_matches('#');
    let parse = |range: std::ops::Range<usize>| u8::from_str_radix(value.get(range)?, 16).ok();
    match value.len() {
        3 => {
            let expand = |index: usize| -> Option<u8> {
                let digit = u8::from_str_radix(value.get(index..index + 1)?, 16).ok()?;
                Some(digit * 17)
            };
            Some([expand(0)?, expand(1)?, expand(2)?, 255])
        }
        6 => Some([parse(0..2)?, parse(2..4)?, parse(4..6)?, 255]),
        8 => Some([
            parse(0..2)?,
            parse(2..4)?,
            parse(4..6)?,
            parse(6..8)?,
        ]),
        _ => None,
    }
}

fn resolve_asset(
    canonical_root: &Path,
    base_dir: &Path,
    relative: &str,
    max_bytes: u64,
) -> Option<PathBuf> {
    let trimmed = relative.trim();
    if trimmed.is_empty()
        || trimmed.len() > 512
        || trimmed.contains('\0')
        || trimmed.starts_with('/')
        || trimmed.starts_with('\\')
    {
        return None;
    }
    let normalized = trimmed.replace('\\', "/");
    if normalized.contains(':') || normalized.starts_with("//") {
        return None;
    }
    let bases: [&Path; 2] = [base_dir, canonical_root];
    for base in bases {
        if !base.starts_with(canonical_root) {
            continue;
        }
        let candidate = base.join(&normalized);
        let Ok(canonical) = fs::canonicalize(&candidate) else {
            continue;
        };
        if !canonical.starts_with(canonical_root) || canonical == canonical_root {
            continue;
        }
        let Ok(metadata) = fs::metadata(&canonical) else {
            continue;
        };
        if !metadata.is_file() || metadata.len() > max_bytes {
            continue;
        }
        return Some(canonical);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "nova-icon-theme-{label}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn source(root: &Path, theme_path: &str) -> IconThemeSource {
        IconThemeSource {
            extension_id: "acme.icons".to_owned(),
            theme_id: "demo".to_owned(),
            label: "Demo Icons".to_owned(),
            package_root: root.to_path_buf(),
            theme_path: theme_path.to_owned(),
            mappings: Default::default(),
        }
    }

    #[test]
    fn loads_assets_glyphs_and_mappings_inside_package() {
        let root = temp_root("basic");
        fs::create_dir_all(root.join("themes/icons")).unwrap();
        fs::create_dir_all(root.join("icons")).unwrap();
        fs::write(root.join("themes/icons/rust.svg"), "<svg></svg>").unwrap();
        fs::write(root.join("themes/icons/docker.svg"), "<svg></svg>").unwrap();
        fs::write(root.join("icons/typescript.svg"), "<svg></svg>").unwrap();
        fs::write(root.join("themes/icons/audio.svg"), "<svg></svg>").unwrap();
        fs::write(root.join("themes/icons/folder.svg"), "<svg></svg>").unwrap();
        fs::write(root.join("themes/icons/folder-open.svg"), "<svg></svg>").unwrap();
        fs::write(root.join("themes/icons/src.svg"), "<svg></svg>").unwrap();
        fs::write(root.join("themes/icons/root.svg"), "<svg></svg>").unwrap();
        fs::write(root.join("themes/icons/root-open.svg"), "<svg></svg>").unwrap();
        fs::write(root.join("themes/font.ttf"), b"font").unwrap();
        let theme_json = r##"{
            "file": "file",
            "folder": "folder",
            "folderExpanded": "folder_open",
            "rootFolder": "root",
            "rootFolderExpanded": "root_open",
            "iconDefinitions": {
                "file": {"iconPath": "./icons/rust.svg"},
                "rust": {"iconPath": "./icons/rust.svg"},
                "docker": {"iconPath": "./icons/docker.svg"},
                "ts": {"iconPath": "../icons/typescript.svg"},
                "audio": {"iconPath": "./icons/audio.svg"},
                "missing": {"iconPath": "./icons/missing.svg"},
                "folder": {"iconPath": "./icons/folder.svg"},
                "folder_open": {"iconPath": "./icons/folder-open.svg"},
                "src": {"iconPath": "./icons/src.svg"},
                "root": {"iconPath": "./icons/root.svg"},
                "root_open": {"iconPath": "./icons/root-open.svg"},
                "glyph": {"fontCharacter": "\\uE001", "fontId": "icons", "fontColor": "#112233"},
                "escape": {"iconPath": "../../outside.svg"}
            },
            "fileNames": {"Dockerfile": "docker"},
            "fileExtensions": {".rs": "rust", "ts": "ts", "gz": "rust", "tar.gz": "ts", "rs": "rust", "ogg": "audio"},
            "languageIds": {"rust": "rust", "python": "ts"},
            "folderNames": {"src": "src"},
            "folderNamesExpanded": {"src": "folder_open"},
            "rootFolderNames": {"workspace": "root"},
            "rootFolderNamesExpanded": {"workspace": "root_open"},
            "fonts": [{"id": "icons", "src": [{"path": "./font.ttf", "format": "truetype"}], "size": "150%"}]
        }"##;
        fs::write(root.join("themes/theme.json"), theme_json).unwrap();

        let theme = IconTheme::load(&source(&root, "themes/theme.json")).unwrap();
        let rust = theme.resolve_file(Path::new("main.rs"), "main.rs").unwrap();
        assert!(matches!(rust, IconVisual::Asset(path) if path.ends_with("rust.svg")));
        let docker = theme.resolve_file(Path::new("Dockerfile"), "Dockerfile").unwrap();
        assert!(matches!(docker, IconVisual::Asset(path) if path.ends_with("docker.svg")));
        let archive = theme.resolve_file(Path::new("archive.tar.gz"), "archive.tar.gz").unwrap();
        assert!(matches!(archive, IconVisual::Asset(path) if path.ends_with("typescript.svg")));
        let single = theme.resolve_file(Path::new("data.gz"), "data.gz").unwrap();
        assert!(matches!(single, IconVisual::Asset(path) if path.ends_with("rust.svg")));
        let language = theme.resolve_file(Path::new("main.rs"), "main.rs").unwrap();
        assert!(matches!(language, IconVisual::Asset(path) if path.ends_with("rust.svg")));
        assert_eq!(theme.fonts.get("icons").map(|font| font.size_percent), Some(150));
        assert_eq!(
            theme.definitions.get("glyph"),
            Some(&IconVisual::Glyph {
                character: '\u{E001}',
                color: Some([0x11, 0x22, 0x33, 0xff]),
                font_id: Some("icons".to_owned()),
            })
        );
        assert!(!theme.definitions.contains_key("escape"));
        assert!(matches!(
            theme.resolve_folder("src", false, false),
            Some(IconVisual::Asset(path)) if path.ends_with("src.svg")
        ));
        assert!(matches!(
            theme.resolve_folder("src", true, false),
            Some(IconVisual::Asset(path)) if path.ends_with("folder-open.svg")
        ));
        assert!(matches!(
            theme.resolve_folder("workspace", false, true),
            Some(IconVisual::Asset(path)) if path.ends_with("root.svg")
        ));
        assert!(matches!(
            theme.resolve_folder("workspace", true, true),
            Some(IconVisual::Asset(path)) if path.ends_with("root-open.svg")
        ));
        assert!(matches!(
            theme.resolve_folder("other", false, false),
            Some(IconVisual::Asset(path)) if path.ends_with("folder.svg")
        ));
        assert!(matches!(
            theme.resolve_folder("other", true, false),
            Some(IconVisual::Asset(path)) if path.ends_with("folder-open.svg")
        ));
        assert!(matches!(
            theme.resolve_folder("other", true, true),
            Some(IconVisual::Asset(path)) if path.ends_with("root-open.svg")
        ));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn language_ids_resolve_when_extensions_do_not_match() {
        let root = temp_root("language");
        fs::create_dir_all(root.join("icons")).unwrap();
        fs::write(root.join("icons/rust.svg"), "<svg></svg>").unwrap();
        fs::write(root.join("icons/python.svg"), "<svg></svg>").unwrap();
        fs::write(
            root.join("theme.json"),
            r#"{
                "file": "fallback",
                "iconDefinitions": {
                    "fallback": {"iconPath": "./icons/rust.svg"},
                    "rust": {"iconPath": "./icons/rust.svg"},
                    "python": {"iconPath": "./icons/python.svg"}
                },
                "languageIds": {"rust": "rust", "python": "python"}
            }"#,
        )
        .unwrap();
        let theme = IconTheme::load(&source(&root, "theme.json")).unwrap();
        let rust = theme.resolve_file(Path::new("main.rs"), "main.rs").unwrap();
        assert!(matches!(rust, IconVisual::Asset(path) if path.ends_with("rust.svg")));
        let python = theme.resolve_file(Path::new("app.py"), "app.py").unwrap();
        assert!(matches!(python, IconVisual::Asset(path) if path.ends_with("python.svg")));
        let unknown = theme.resolve_file(Path::new("LICENSE"), "LICENSE").unwrap();
        assert!(matches!(unknown, IconVisual::Asset(path) if path.ends_with("rust.svg")));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn theme_path_outside_package_or_missing_fails() {
        let root = temp_root("escape");
        let outside = root
            .parent()
            .unwrap()
            .join(format!("nova-icon-theme-outside-{}.json", std::process::id()));
        fs::write(&outside, "{}").unwrap();
        fs::write(root.join("theme.json"), "{}").unwrap();
        let escaped = source(&root, &format!("../{}", outside.file_name().unwrap().to_string_lossy()));
        assert!(IconTheme::load(&escaped).is_err());
        assert!(IconTheme::load(&source(&root, "missing.json")).is_err());
        fs::write(root.join("bad.json"), "[]").unwrap();
        assert!(IconTheme::load(&source(&root, "bad.json")).is_err());
        fs::remove_file(&outside).unwrap();
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn parses_font_characters_and_colors() {
        assert_eq!(parse_font_character("A"), Some('A'));
        assert_eq!(parse_font_character("\\uE001"), Some('\u{E001}'));
        assert_eq!(parse_font_character("\\E002"), Some('\u{E002}'));
        assert_eq!(parse_color("#abc"), Some([0xaa, 0xbb, 0xcc, 0xff]));
        assert_eq!(parse_color("#112233"), Some([0x11, 0x22, 0x33, 0xff]));
        assert_eq!(parse_color("#11223344"), Some([0x11, 0x22, 0x33, 0x44]));
        assert_eq!(parse_color("nope"), None);
    }
}
