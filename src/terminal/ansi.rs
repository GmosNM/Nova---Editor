use crate::Palette;
use eframe::egui::Color32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Style {
    pub(super) foreground: Option<Color32>,
    pub(super) background: Option<Color32>,
    pub(super) underline: bool,
    pub(super) italic: bool,
    pub(super) inverse: bool,
}

pub(super) fn resolved_colors(style: Style, palette: &Palette) -> (Color32, Color32) {
    let mut foreground = style.foreground.unwrap_or(palette.text);
    let mut background = style.background.unwrap_or(Color32::TRANSPARENT);
    if style.inverse {
        background = foreground;
        foreground = style.background.unwrap_or(palette.bg);
    }
    (foreground, background)
}

pub(super) fn indexed_color(index: u8, dark: bool) -> Color32 {
    const DARK: [(u8, u8, u8); 16] = [
        (35, 38, 45),
        (235, 105, 105),
        (110, 200, 145),
        (230, 190, 100),
        (115, 165, 235),
        (195, 140, 220),
        (100, 195, 205),
        (210, 215, 225),
        (125, 132, 145),
        (255, 145, 145),
        (145, 225, 175),
        (250, 215, 135),
        (150, 195, 255),
        (220, 175, 245),
        (145, 225, 230),
        (250, 250, 250),
    ];
    const LIGHT: [(u8, u8, u8); 16] = [
        (30, 33, 40),
        (170, 35, 35),
        (30, 120, 65),
        (130, 90, 0),
        (30, 85, 165),
        (125, 50, 150),
        (0, 110, 125),
        (75, 80, 90),
        (90, 95, 105),
        (190, 45, 45),
        (35, 135, 75),
        (145, 100, 0),
        (40, 100, 185),
        (145, 60, 170),
        (0, 125, 140),
        (245, 245, 245),
    ];
    if index < 16 {
        let (r, g, b) = if dark {
            DARK[index as usize]
        } else {
            LIGHT[index as usize]
        };
        return Color32::from_rgb(r, g, b);
    }
    if index < 232 {
        let index = index - 16;
        let component = |value: u8| if value == 0 { 0 } else { 55 + value * 40 };
        return Color32::from_rgb(
            component(index / 36),
            component((index / 6) % 6),
            component(index % 6),
        );
    }
    let gray = 8 + (index - 232) * 10;
    Color32::from_rgb(gray, gray, gray)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexed_colors_cover_palette_cube_and_grayscale() {
        assert_eq!(indexed_color(1, true), Color32::from_rgb(235, 105, 105));
        assert_eq!(indexed_color(1, false), Color32::from_rgb(170, 35, 35));
        assert_eq!(indexed_color(202, true), Color32::from_rgb(255, 95, 0));
        assert_eq!(indexed_color(232, true), Color32::from_rgb(8, 8, 8));
        assert_eq!(indexed_color(255, true), Color32::from_rgb(238, 238, 238));
    }
}
