use super::*;
use crate::extensions::icons::{IconTheme, IconVisual};
use crate::extensions::ExtensionManager;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const ICON_TEXTURE_SIZE: u32 = 32;
const MAX_TEXTURES: usize = 2048;
const MAX_IMAGE_BYTES: u64 = 4 * 1024 * 1024;
const MAX_FONT_BYTES: usize = 12 * 1024 * 1024;
const MAX_PNG_SIDE: u32 = 512;

#[derive(Clone, Debug, PartialEq, Eq)]
struct CacheKey {
    theme_id: String,
    revision: u64,
    workspace_trusted: bool,
}

pub(super) enum IconPaint {
    Texture(egui::TextureId),
    Glyph {
        family: egui::FontFamily,
        font_size: f32,
        character: char,
        color: Option<Color32>,
    },
}

#[derive(Default)]
pub(super) struct FileIconCache {
    key: Option<CacheKey>,
    theme: Option<IconTheme>,
    textures: HashMap<PathBuf, Option<egui::TextureHandle>>,
    fonts: HashMap<String, egui::FontFamily>,
    registered_fonts: HashSet<String>,
}

impl FileIconCache {
    pub(super) fn sync(
        &mut self,
        ctx: &egui::Context,
        extensions: &ExtensionManager,
        theme_id: &str,
        workspace_trusted: bool,
    ) {
        let theme_id = theme_id.trim().to_owned();
        let key = CacheKey {
            theme_id: theme_id.clone(),
            revision: extensions.revision,
            workspace_trusted,
        };
        if self.key.as_ref() == Some(&key) {
            return;
        }
        self.key = Some(key);
        self.theme = None;
        self.textures.clear();
        self.fonts.clear();
        if theme_id.is_empty() {
            return;
        }
        let Some(source) = extensions.icon_theme_source(&theme_id, workspace_trusted) else {
            return;
        };
        let Ok(theme) = IconTheme::load(&source) else {
            return;
        };
        for (id, font) in &theme.fonts {
            let family_name = format!(
                "nova-icon:{}:{}:{}:{}",
                extensions.revision, source.extension_id, source.theme_id, id
            );
            let family = egui::FontFamily::Name(Arc::from(family_name.as_str()));
            if !self.registered_fonts.contains(&family_name) {
                let Ok(metadata) = std::fs::metadata(&font.path) else {
                    continue;
                };
                if !metadata.is_file() || metadata.len() > MAX_FONT_BYTES as u64 {
                    continue;
                }
                let Ok(bytes) = std::fs::read(&font.path) else {
                    continue;
                };
                if bytes.len() > MAX_FONT_BYTES {
                    continue;
                }
                ctx.add_font(egui::FontInsert {
                    name: family_name.clone(),
                    data: egui::FontData::from_owned(bytes),
                    families: vec![egui::InsertFontFamily {
                        family: family.clone(),
                        priority: egui::FontPriority::Highest,
                    }],
                });
                self.registered_fonts.insert(family_name);
            }
            self.fonts.insert(id.clone(), family);
        }
        self.theme = Some(theme);
    }

    pub(super) fn file_icon(
        &mut self,
        ctx: &egui::Context,
        path: &Path,
        name: &str,
    ) -> Option<IconPaint> {
        let visual = self.theme.as_ref()?.resolve_file(path, name)?.clone();
        self.paint_for(ctx, visual)
    }

    pub(super) fn folder_icon(
        &mut self,
        ctx: &egui::Context,
        name: &str,
        expanded: bool,
        is_root: bool,
    ) -> Option<IconPaint> {
        let visual = self
            .theme
            .as_ref()?
            .resolve_folder(name, expanded, is_root)?
            .clone();
        self.paint_for(ctx, visual)
    }

    fn paint_for(&mut self, ctx: &egui::Context, visual: IconVisual) -> Option<IconPaint> {
        match visual {
            IconVisual::Asset(path) => self
                .texture(ctx, &path)
                .map(|texture| IconPaint::Texture(texture.id())),
            IconVisual::Glyph {
                character,
                color,
                font_id,
            } => {
                let font_id = font_id?;
                let family = self.fonts.get(&font_id)?.clone();
                let size_percent = self
                    .theme
                    .as_ref()
                    .and_then(|theme| theme.fonts.get(&font_id))
                    .map(|font| font.size_percent)
                    .unwrap_or(100);
                let font_size = 16.0 * (size_percent.clamp(25, 400) as f32 / 100.0);
                let color = color.map(|[red, green, blue, alpha]| {
                    Color32::from_rgba_unmultiplied(red, green, blue, alpha)
                });
                Some(IconPaint::Glyph {
                    family,
                    font_size,
                    character,
                    color,
                })
            }
        }
    }

    fn texture(&mut self, ctx: &egui::Context, path: &Path) -> Option<egui::TextureHandle> {
        if let Some(existing) = self.textures.get(path) {
            return existing.clone();
        }
        if self.textures.len() >= MAX_TEXTURES {
            self.textures.clear();
        }
        let texture = load_texture(ctx, path);
        self.textures.insert(path.to_path_buf(), texture.clone());
        texture
    }

    pub(super) fn paint(
        &self,
        painter: &egui::Painter,
        center: Pos2,
        paint: IconPaint,
        fallback_color: Color32,
        size: f32,
    ) {
        match paint {
            IconPaint::Texture(id) => {
                let rect = Rect::from_center_size(center, Vec2::splat(size));
                painter.image(
                    id,
                    rect,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
            IconPaint::Glyph {
                family,
                font_size,
                character,
                color,
            } => {
                let scale = size / 16.0;
                painter.text(
                    center,
                    Align2::CENTER_CENTER,
                    character.to_string(),
                    FontId::new(font_size * scale, family),
                    color.unwrap_or(fallback_color),
                );
            }
        }
    }
}

fn load_texture(ctx: &egui::Context, path: &Path) -> Option<egui::TextureHandle> {
    let metadata = std::fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_IMAGE_BYTES {
        return None;
    }
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let bytes = std::fs::read(path).ok()?;
    let image = match extension.as_str() {
        "svg" => rasterize_svg(&bytes, ICON_TEXTURE_SIZE)?,
        "png" => decode_png(&bytes)?,
        _ => return None,
    };
    Some(ctx.load_texture(
        format!("nova-file-icon:{}", path.display()),
        image,
        egui::TextureOptions::LINEAR,
    ))
}

fn rasterize_svg(bytes: &[u8], size: u32) -> Option<egui::ColorImage> {
    if size == 0 {
        return None;
    }
    let tree = resvg::usvg::Tree::from_data(
        bytes,
        &resvg::usvg::Options::default(),
        &resvg::usvg::Resolvers::default(),
    )
    .ok()?;
    let tree_size = tree.size();
    let width = tree_size.width();
    let height = tree_size.height();
    if !(width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0) {
        return None;
    }
    let target = size as f32;
    let scale = (target / width).min(target / height);
    let dx = (target - width * scale) * 0.5;
    let dy = (target - height * scale) * 0.5;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(size, size)?;
    let transform = resvg::tiny_skia::Transform::from_row(scale, 0.0, 0.0, scale, dx, dy);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    let pixels = pixmap.data();
    Some(egui::ColorImage::from_rgba_premultiplied(
        [size as usize, size as usize],
        pixels,
    ))
}

fn decode_png(bytes: &[u8]) -> Option<egui::ColorImage> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut buffer = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buffer).ok()?;
    let width = info.width;
    let height = info.height;
    if width == 0 || height == 0 || width > MAX_PNG_SIDE || height > MAX_PNG_SIDE {
        return None;
    }
    buffer.truncate(info.buffer_size());
    let pixel_count = usize::try_from(width).ok()?.checked_mul(usize::try_from(height).ok()?)?;
    let rgba = match info.color_type {
        png::ColorType::Rgba => {
            if buffer.len() != pixel_count.checked_mul(4)? {
                return None;
            }
            buffer
        }
        png::ColorType::Rgb => {
            if buffer.len() != pixel_count.checked_mul(3)? {
                return None;
            }
            let mut rgba = Vec::with_capacity(pixel_count.checked_mul(4)?);
            for pixel in buffer.chunks_exact(3) {
                rgba.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 255]);
            }
            rgba
        }
        png::ColorType::Grayscale => {
            if buffer.len() != pixel_count {
                return None;
            }
            let mut rgba = Vec::with_capacity(pixel_count.checked_mul(4)?);
            for &gray in &buffer {
                rgba.extend_from_slice(&[gray, gray, gray, 255]);
            }
            rgba
        }
        png::ColorType::GrayscaleAlpha => {
            if buffer.len() != pixel_count.checked_mul(2)? {
                return None;
            }
            let mut rgba = Vec::with_capacity(pixel_count.checked_mul(4)?);
            for pixel in buffer.chunks_exact(2) {
                rgba.extend_from_slice(&[pixel[0], pixel[0], pixel[0], pixel[1]]);
            }
            rgba
        }
        png::ColorType::Indexed => return None,
    };
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [usize::try_from(width).ok()?, usize::try_from(height).ok()?],
        &rgba,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rasterizes_svg_icons_to_rgba() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16"><rect width="16" height="16" fill="#ff0000"/></svg>"##;
        let image = rasterize_svg(svg, 32).expect("svg renders");
        assert_eq!(image.resolution(), [32, 32]);
        let center = 16 * 32 + 16;
        assert_eq!(image.pixels()[center], Color32::from_rgba_premultiplied(255, 0, 0, 255));
    }

    #[test]
    fn rejects_invalid_svg_and_png() {
        assert!(rasterize_svg(b"not svg", 32).is_none());
        assert!(decode_png(b"not png").is_none());
    }
}
