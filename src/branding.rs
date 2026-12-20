use std::io::Cursor;

use eframe::egui;

const LOGO_ICO: &[u8] = include_bytes!("../packaging/logo.ico");
const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];

struct LogoPixels {
    width: usize,
    height: usize,
    rgba: Vec<u8>,
}

fn embedded_png() -> Option<&'static [u8]> {
    let header = LOGO_ICO.get(..6)?;
    let count = usize::from(u16::from_le_bytes([header[4], header[5]]));
    let mut best: Option<(u32, &'static [u8])> = None;
    for index in 0..count {
        let start = 6 + index.checked_mul(16)?;
        let entry = LOGO_ICO.get(start..start.checked_add(16)?)?;
        let width = if entry[0] == 0 {
            256
        } else {
            u32::from(entry[0])
        };
        let bytes = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
        let offset = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
        let Some(payload) = offset
            .checked_add(bytes)
            .and_then(|end| LOGO_ICO.get(offset..end))
        else {
            continue;
        };
        if payload.starts_with(&PNG_SIGNATURE)
            && best.is_none_or(|(best_width, _)| width > best_width)
        {
            best = Some((width, payload));
        }
    }
    best.map(|(_, payload)| payload)
}

fn decode_logo() -> Option<LogoPixels> {
    let png = embedded_png()?;
    let mut decoder = png::Decoder::new(Cursor::new(png));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut buffer = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buffer).ok()?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return None;
    }
    let width = usize::try_from(info.width).ok()?;
    let height = usize::try_from(info.height).ok()?;
    buffer.truncate(info.buffer_size());
    if buffer.len() != width.checked_mul(height)?.checked_mul(4)? {
        return None;
    }
    Some(LogoPixels {
        width,
        height,
        rgba: buffer,
    })
}

pub(crate) fn app_icon() -> Option<egui::IconData> {
    let logo = decode_logo()?;
    Some(egui::IconData {
        rgba: logo.rgba,
        width: u32::try_from(logo.width).ok()?,
        height: u32::try_from(logo.height).ok()?,
    })
}

pub(crate) fn logo_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let logo = decode_logo()?;
    let image = egui::ColorImage::from_rgba_unmultiplied([logo.width, logo.height], &logo.rgba);
    Some(ctx.load_texture("nova-logo", image, egui::TextureOptions::LINEAR))
}

pub(crate) fn paint_logo(
    painter: &egui::Painter,
    texture: Option<egui::TextureId>,
    rect: egui::Rect,
) -> bool {
    let Some(texture_id) = texture else {
        return false;
    };
    painter.image(
        texture_id,
        rect,
        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::Pos2::new(1.0, 1.0)),
        egui::Color32::WHITE,
    );
    true
}

#[cfg(test)]
mod tests {
    #[test]
    fn embedded_logo_decodes_to_rgba() {
        let logo = super::decode_logo().expect("packaging/logo.ico contains a PNG icon");
        assert_eq!((logo.width, logo.height), (256, 256));
        assert_eq!(logo.rgba.len(), 256 * 256 * 4);
        assert!(logo.rgba.chunks_exact(4).any(|pixel| pixel[3] == 255));
        assert!(logo.rgba.chunks_exact(4).any(|pixel| pixel[3] == 0));
        let icon = super::app_icon().expect("icon data decodes");
        assert_eq!((icon.width, icon.height), (256, 256));
        assert_eq!(icon.rgba.len(), 256 * 256 * 4);
    }
}
