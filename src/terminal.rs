mod ansi;
mod emulator;
mod pty;

use std::{
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::{Path, PathBuf},
    process::Child,
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
    time::{Duration, Instant},
};

use eframe::egui::{self, Color32, Key, Pos2, Rect, RichText, Stroke, text::LayoutJob};

use crate::Palette;
use crate::settings::{TerminalConfig, TerminalShell};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};

const DEFAULT_PTY_COLS: usize = 120;
const DEFAULT_PTY_ROWS: usize = 30;

fn normalize_terminal_path(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path
    }
}

fn terminal_paths_equal(left: &Path, right: &Path) -> bool {
    left == right
        || left
            .to_string_lossy()
            .eq_ignore_ascii_case(&right.to_string_lossy())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalOpenRequest {
    File {
        path: PathBuf,
        line: Option<usize>,
        col: Option<usize>,
    },
    Url(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TerminalPoint {
    row: usize,
    col: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TerminalSelection {
    anchor: TerminalPoint,
    focus: TerminalPoint,
}

impl TerminalSelection {
    fn ordered(self) -> (TerminalPoint, TerminalPoint) {
        if (self.anchor.row, self.anchor.col) <= (self.focus.row, self.focus.col) {
            (self.anchor, self.focus)
        } else {
            (self.focus, self.anchor)
        }
    }
}

fn terminal_alpha(color: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

fn terminal_mix(from: Color32, to: Color32, amount: f32) -> Color32 {
    let t = amount.clamp(0.0, 1.0);
    let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        mix(from.r(), to.r()),
        mix(from.g(), to.g()),
        mix(from.b(), to.b()),
        mix(from.a(), to.a()),
    )
}

#[derive(Clone, Copy)]
enum TerminalGlyph {
    Plus,
    Close,
    Split,
    Find,
    Restart,
    Clear,
    Copy,
    Folder,
    ArrowUp,
    ArrowDown,
    Terminal,
}

fn paint_terminal_glyph(
    painter: &egui::Painter,
    glyph: TerminalGlyph,
    center: Pos2,
    color: Color32,
    scale: f32,
) {
    let stroke = Stroke::new(1.35, color);
    let p = |x: f32, y: f32| Pos2::new(center.x + x * scale, center.y + y * scale);
    match glyph {
        TerminalGlyph::Plus => {
            painter.line_segment([p(-4.8, 0.0), p(4.8, 0.0)], stroke);
            painter.line_segment([p(0.0, -4.8), p(0.0, 4.8)], stroke);
        }
        TerminalGlyph::Close => {
            painter.line_segment([p(-3.8, -3.8), p(3.8, 3.8)], stroke);
            painter.line_segment([p(3.8, -3.8), p(-3.8, 3.8)], stroke);
        }
        TerminalGlyph::Split => {
            let left = Rect::from_min_size(p(-6.6, -4.6), egui::Vec2::new(5.4 * scale, 9.2 * scale));
            let right = Rect::from_min_size(p(1.2, -4.6), egui::Vec2::new(5.4 * scale, 9.2 * scale));
            painter.rect_stroke(left, egui::CornerRadius::same(1), stroke, egui::StrokeKind::Inside);
            painter.rect_stroke(right, egui::CornerRadius::same(1), stroke, egui::StrokeKind::Inside);
        }
        TerminalGlyph::Find => {
            let circle = p(-1.2, -1.2);
            painter.circle_stroke(circle, 4.0 * scale, stroke);
            painter.line_segment([p(1.8, 1.8), p(5.4, 5.4)], Stroke::new(1.5, color));
        }
        TerminalGlyph::Restart => {
            let radius = 4.8 * scale;
            let start = -0.8_f32;
            let end = 4.2_f32;
            let mut points = Vec::new();
            for index in 0..=20 {
                let angle = start + (end - start) * index as f32 / 20.0;
                points.push(Pos2::new(
                    center.x + angle.cos() * radius,
                    center.y + angle.sin() * radius,
                ));
            }
            painter.add(egui::Shape::line(points, stroke));
            let tip = Pos2::new(center.x + end.cos() * radius, center.y + end.sin() * radius);
            let tangent = egui::Vec2::new(-end.sin(), end.cos());
            let normal = egui::Vec2::new(end.cos(), end.sin());
            let back = tip - tangent * (3.2 * scale);
            painter.line_segment([tip, back + normal * (2.2 * scale)], stroke);
            painter.line_segment([tip, back - normal * (2.2 * scale)], stroke);
        }
        TerminalGlyph::Clear => {
            painter.line_segment([p(-6.0, -3.4), p(6.0, -3.4)], stroke);
            painter.line_segment([p(-2.2, -3.4), p(-1.3, -5.6)], stroke);
            painter.line_segment([p(2.2, -3.4), p(1.3, -5.6)], stroke);
            painter.line_segment([p(-1.3, -5.6), p(1.3, -5.6)], stroke);
            let body = Rect::from_min_max(p(-4.4, -2.6), p(4.4, 5.6));
            painter.rect_stroke(body, egui::CornerRadius::same(1), stroke, egui::StrokeKind::Inside);
            painter.line_segment([p(-1.5, -0.4), p(-1.5, 3.6)], Stroke::new(1.0, color));
            painter.line_segment([p(1.5, -0.4), p(1.5, 3.6)], Stroke::new(1.0, color));
        }
        TerminalGlyph::Copy => {
            let back = Rect::from_min_size(p(-6.0, -5.6), egui::Vec2::new(8.4 * scale, 10.0 * scale));
            let front = Rect::from_min_size(p(-1.8, -2.0), egui::Vec2::new(8.4 * scale, 10.0 * scale));
            painter.rect_stroke(back, egui::CornerRadius::same(2), stroke, egui::StrokeKind::Inside);
            painter.rect_stroke(front, egui::CornerRadius::same(2), stroke, egui::StrokeKind::Inside);
        }
        TerminalGlyph::Folder => {
            let body = Rect::from_center_size(p(0.0, 1.1), egui::Vec2::new(13.0 * scale, 8.2 * scale));
            painter.rect_stroke(body, egui::CornerRadius::same(2), stroke, egui::StrokeKind::Inside);
            painter.add(egui::Shape::line(
                vec![p(-6.5, -3.2), p(-2.0, -3.2), p(-0.6, -1.8), p(6.5, -1.8)],
                stroke,
            ));
        }
        TerminalGlyph::ArrowUp => {
            let stroke = Stroke::new(1.5, color);
            painter.add(egui::Shape::line(
                vec![p(-3.8, 1.3), p(0.0, -2.6), p(3.8, 1.3)],
                stroke,
            ));
        }
        TerminalGlyph::ArrowDown => {
            let stroke = Stroke::new(1.5, color);
            painter.add(egui::Shape::line(
                vec![p(-3.8, -1.3), p(0.0, 2.6), p(3.8, -1.3)],
                stroke,
            ));
        }
        TerminalGlyph::Terminal => {
            let stroke = Stroke::new(1.6, color);
            painter.add(egui::Shape::line(
                vec![p(-4.6, -2.8), p(-1.4, 0.0), p(-4.6, 2.8)],
                stroke,
            ));
            painter.line_segment([p(0.2, 3.2), p(4.8, 3.2)], Stroke::new(1.6, color));
        }
    }
}

fn terminal_icon_button(
    ui: &mut egui::Ui,
    glyph: TerminalGlyph,
    size: f32,
    danger_hover: bool,
    palette: &Palette,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(size), egui::Sense::click());
    let hovered = response.hovered();
    let danger = Color32::from_rgb(248, 113, 113);
    let bg = if response.is_pointer_button_down_on() {
        terminal_alpha(palette.accent, 42)
    } else if hovered {
        if danger_hover {
            terminal_alpha(danger, 30)
        } else {
            palette.surface
        }
    } else {
        Color32::TRANSPARENT
    };
    if bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, egui::CornerRadius::same(7), bg);
    }
    let color = if danger_hover && hovered {
        danger
    } else if hovered {
        palette.text
    } else {
        terminal_mix(palette.muted, palette.text, 0.35)
    };
    paint_terminal_glyph(ui.painter(), glyph, rect.center(), color, size / 26.0);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn terminal_labeled_button(
    ui: &mut egui::Ui,
    label: &str,
    glyph: TerminalGlyph,
    active: bool,
    palette: &Palette,
) -> egui::Response {
    let font = egui::FontId::proportional(11.5);
    let measured = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), Color32::WHITE);
    let width = 8.0 + 14.0 + 5.0 + measured.size().x + 9.0;
    let (rect, response) =
        ui.allocate_exact_size(egui::Vec2::new(width, 26.0), egui::Sense::click());
    let hovered = response.hovered();
    let pressed = response.is_pointer_button_down_on();
    let bg = if active {
        terminal_alpha(palette.accent, 30)
    } else if pressed || hovered {
        palette.surface
    } else {
        Color32::TRANSPARENT
    };
    if bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, egui::CornerRadius::same(7), bg);
    }
    if active {
        ui.painter().rect_stroke(
            rect.shrink(0.5),
            egui::CornerRadius::same(7),
            Stroke::new(1.0, terminal_alpha(palette.accent, 90)),
            egui::StrokeKind::Inside,
        );
    }
    let color = if active {
        palette.accent
    } else if hovered {
        palette.text
    } else {
        terminal_mix(palette.muted, palette.text, 0.42)
    };
    paint_terminal_glyph(
        ui.painter(),
        glyph,
        Pos2::new(rect.left() + 8.0 + 7.0, rect.center().y),
        color,
        0.9,
    );
    let galley = if color == Color32::WHITE {
        measured
    } else {
        ui.painter()
            .layout_no_wrap(label.to_owned(), font, color)
    };
    ui.painter().galley(
        Pos2::new(
            rect.left() + 8.0 + 14.0 + 5.0,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        color,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn terminal_search_toggle(
    ui: &mut egui::Ui,
    label: &str,
    active: bool,
    palette: &Palette,
) -> egui::Response {
    let font = egui::FontId::proportional(10.5);
    let measured = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), Color32::WHITE);
    let width = (measured.size().x + 16.0).max(26.0);
    let (rect, response) =
        ui.allocate_exact_size(egui::Vec2::new(width, 24.0), egui::Sense::click());
    let hovered = response.hovered();
    let bg = if active {
        terminal_alpha(palette.accent, 34)
    } else if hovered {
        terminal_alpha(palette.bg, 180)
    } else {
        Color32::TRANSPARENT
    };
    if bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, egui::CornerRadius::same(6), bg);
    }
    if active {
        ui.painter().rect_stroke(
            rect.shrink(0.5),
            egui::CornerRadius::same(6),
            Stroke::new(1.0, terminal_alpha(palette.accent, 90)),
            egui::StrokeKind::Inside,
        );
    }
    let color = if active {
        palette.accent
    } else if hovered {
        palette.text
    } else {
        palette.muted
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, color);
    ui.painter().galley(
        Pos2::new(
            rect.center().x - galley.size().x / 2.0,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        color,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn terminal_status_chip(
    ui: &mut egui::Ui,
    label: &str,
    running: bool,
    palette: &Palette,
) -> egui::Response {
    let font = egui::FontId::proportional(10.5);
    let measured = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), Color32::WHITE);
    let width = 20.0 + measured.size().x + 9.0;
    let (rect, response) =
        ui.allocate_exact_size(egui::Vec2::new(width, 22.0), egui::Sense::hover());
    let bg = if running {
        terminal_alpha(palette.insert, 24)
    } else {
        terminal_alpha(palette.surface, 220)
    };
    let border = if running {
        terminal_alpha(palette.insert, 90)
    } else {
        terminal_alpha(palette.border, 170)
    };
    ui.painter().rect_filled(rect, egui::CornerRadius::same(11), bg);
    ui.painter().rect_stroke(
        rect.shrink(0.5),
        egui::CornerRadius::same(11),
        Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );
    let dot = Pos2::new(rect.left() + 11.5, rect.center().y);
    let color = if running {
        palette.insert
    } else {
        palette.muted
    };
    if running {
        ui.painter()
            .circle_filled(dot, 4.6, terminal_alpha(palette.insert, 38));
        ui.painter().circle_filled(dot, 2.6, palette.insert);
    } else {
        ui.painter()
            .circle_stroke(dot, 2.6, Stroke::new(1.2, palette.muted));
    }
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, color);
    ui.painter().galley(
        Pos2::new(rect.left() + 20.0, rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );
    response
}

fn terminal_text_width(painter: &egui::Painter, text: &str, font: &egui::FontId) -> f32 {
    painter
        .layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE)
        .size()
        .x
}

fn terminal_truncate_end(
    painter: &egui::Painter,
    text: &str,
    font: &egui::FontId,
    max_width: f32,
) -> String {
    if terminal_text_width(painter, text, font) <= max_width {
        return text.to_owned();
    }
    let mut out = String::new();
    for ch in text.chars() {
        let candidate = format!("{out}{ch}…");
        if terminal_text_width(painter, &candidate, font) > max_width {
            break;
        }
        out.push(ch);
    }
    format!("{out}…")
}

fn terminal_truncate_start(
    painter: &egui::Painter,
    text: &str,
    font: &egui::FontId,
    max_width: f32,
) -> String {
    if terminal_text_width(painter, text, font) <= max_width {
        return text.to_owned();
    }
    let mut tail: Vec<char> = Vec::new();
    for ch in text.chars().rev() {
        let mut candidate = String::from("…");
        candidate.push(ch);
        candidate.extend(tail.iter().rev());
        if terminal_text_width(painter, &candidate, font) > max_width {
            break;
        }
        tail.push(ch);
    }
    let mut out = String::from("…");
    out.extend(tail.iter().rev());
    out
}

fn terminal_path_chip(
    ui: &mut egui::Ui,
    path: &str,
    palette: &Palette,
) -> egui::Response {
    let font = egui::FontId::proportional(11.0);
    let available = ui.available_width();
    let max_text = (available - 38.0).clamp(0.0, 300.0);
    let display = terminal_truncate_start(ui.painter(), path, &font, max_text);
    let measured = ui
        .painter()
        .layout_no_wrap(display, font.clone(), palette.muted);
    let width = 8.0 + 13.0 + 5.0 + measured.size().x + 8.0;
    let (rect, response) =
        ui.allocate_exact_size(egui::Vec2::new(width, 22.0), egui::Sense::hover());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::same(6), palette.surface);
    }
    paint_terminal_glyph(
        ui.painter(),
        TerminalGlyph::Folder,
        Pos2::new(rect.left() + 8.0 + 6.5, rect.center().y),
        palette.muted,
        0.82,
    );
    ui.painter().galley(
        Pos2::new(
            rect.left() + 8.0 + 13.0 + 5.0,
            rect.center().y - measured.size().y / 2.0,
        ),
        measured,
        palette.muted,
    );
    response
}

#[derive(Clone, Debug)]
struct PathCandidate {
    label: String,
    replacement: String,
    is_dir: bool,
}

#[derive(Clone, Debug)]
struct CompletionState {
    start: usize,
    end: usize,
    candidates: Vec<PathCandidate>,
    selected: usize,
}

#[derive(Debug)]
struct CompletionToken {
    start: usize,
    value: String,
    quote: Option<char>,
    quote_open: bool,
    has_previous_token: bool,
}

struct PtySession {
    id: u64,
    title: String,
    shell: TerminalShell,
    custom_shell: String,
    shell_label: String,
    pending_open: Option<TerminalOpenRequest>,
    working_directory: Option<PathBuf>,
    emulator: emulator::TerminalEmulator,
    pending_utf8: Vec<u8>,
    sender: Sender<pty::PtyRequest>,
    receiver: Receiver<pty::PtyEvent>,
    alive: bool,
    received_output: bool,
    follow: bool,
    focus_pending: bool,
    selection: Option<TerminalSelection>,
    input_chars: Vec<char>,
    input_cursor: usize,
    completion: Option<CompletionState>,
    search_matches: Vec<emulator::SearchMatch>,
    search_cache_key: Option<(String, bool)>,
    search_dirty: bool,
    search_computed_at: Option<Instant>,
    search_current: Option<emulator::SearchMatch>,
    scroll_to_row: Option<usize>,
}

impl PtySession {
    fn new(id: u64, directory: Option<PathBuf>, config: &TerminalConfig) -> Self {
        let directory = directory
            .or_else(|| std::env::current_dir().ok())
            .map(normalize_terminal_path);
        let shell = config.shell;
        let custom_shell = config.custom_command.clone();
        let shell_label = shell_display_name(shell, &custom_shell);
        let command_line = config.command_line();
        let (sender, request_receiver) = mpsc::channel();
        let (event_sender, receiver) = mpsc::channel();
        pty::spawn_worker(
            request_receiver,
            event_sender,
            directory.clone(),
            DEFAULT_PTY_COLS as u16,
            DEFAULT_PTY_ROWS as u16,
            command_line,
        );
        Self {
            id,
            title: format!("{shell_label} {id}"),
            shell,
            custom_shell,
            shell_label,
            pending_open: None,
            working_directory: directory,
            emulator: emulator::TerminalEmulator::new(DEFAULT_PTY_COLS, DEFAULT_PTY_ROWS),
            pending_utf8: Vec::new(),
            receiver,
            sender,
            alive: true,
            received_output: false,
            follow: true,
            focus_pending: true,
            selection: None,
            input_chars: Vec::new(),
            input_cursor: 0,
            completion: None,
            search_matches: Vec::new(),
            search_cache_key: None,
            search_dirty: true,
            search_computed_at: None,
            search_current: None,
            scroll_to_row: None,
        }
    }

    fn poll_results(&mut self) -> bool {
        let mut received = false;
        loop {
            match self.receiver.try_recv() {
                Ok(pty::PtyEvent::Output(bytes)) => {
                    let text = decode_utf8_chunk(&mut self.pending_utf8, &bytes);
                    if !text.is_empty() {
                        self.emulator.feed(&text);
                        self.received_output = true;
                        received = true;
                    }
                }
                Ok(pty::PtyEvent::Closed) => {
                    if self.alive {
                        self.alive = false;
                        self.received_output = true;
                        self.emulator
                            .feed("\r\n\x1b[90m[Process exited]\x1b[0m\r\n");
                        received = true;
                    }
                }
                Ok(pty::PtyEvent::Error(error)) => {
                    if self.alive {
                        self.alive = false;
                        self.received_output = true;
                        self.emulator.feed(&format!(
                            "\r\n\x1b[31m[Terminal error: {error}]\x1b[0m\r\n"
                        ));
                        received = true;
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    if self.alive {
                        self.alive = false;
                        self.received_output = true;
                        self.emulator
                            .feed("\r\n\x1b[90m[Terminal closed]\x1b[0m\r\n");
                        received = true;
                    }
                    break;
                }
            }
        }
        let response = self.emulator.take_response();
        if !response.is_empty() {
            self.send_input(response.as_bytes());
            received = true;
        }
        if received {
            self.search_dirty = true;
        }
        received
    }

    fn invalidate_search(&mut self) {
        self.search_dirty = true;
        self.search_matches.clear();
        self.search_cache_key = None;
        self.search_computed_at = None;
        self.search_current = None;
        self.scroll_to_row = None;
    }

    fn refresh_search(&mut self, query: &str, case_sensitive: bool) {
        if query.is_empty() {
            if !self.search_matches.is_empty() || self.search_current.is_some() {
                self.invalidate_search();
            } else {
                self.search_dirty = false;
            }
            return;
        }
        let key = (query.to_owned(), case_sensitive);
        if !self.search_dirty && self.search_cache_key.as_ref() == Some(&key) {
            return;
        }
        if self.alive
            && self.search_cache_key.as_ref() == Some(&key)
            && self
                .search_computed_at
                .is_some_and(|computed| computed.elapsed() < Duration::from_millis(120))
        {
            return;
        }
        self.search_matches = self.emulator.find_matches(query, case_sensitive);
        self.search_cache_key = Some(key);
        self.search_dirty = false;
        self.search_computed_at = Some(Instant::now());
        self.search_current = None;
    }

    fn send_input(&mut self, bytes: &[u8]) {
        if !self.alive || bytes.is_empty() {
            return;
        }
        if self
            .sender
            .send(pty::PtyRequest::Write(bytes.to_vec()))
            .is_err()
        {
            self.alive = false;
        }
    }

    fn resize(&mut self, cols: usize, rows: usize) {
        let cols = cols.clamp(2, 1000) as u16;
        let rows = rows.clamp(1, 500) as u16;
        self.emulator.resize(cols as usize, rows as usize);
        self.search_dirty = true;
        self.search_matches.clear();
        self.search_computed_at = None;
        self.search_current = None;
        if self.alive {
            let _ = self.sender.send(pty::PtyRequest::Resize { cols, rows });
        }
    }

    fn selected_text(&self) -> Option<String> {
        let selection = self.selection?;
        let (start, end) = selection.ordered();
        self.emulator
            .selected_text(start.row, start.col, end.row, end.col)
    }

    fn selected_columns(&self, row: usize) -> Option<(usize, usize)> {
        let selection = self.selection?;
        if row >= self.emulator.total_rows() {
            return None;
        }
        let (start, end) = selection.ordered();
        if row < start.row || row > end.row {
            return None;
        }
        let cols = self.emulator.cols().max(1);
        let start_col = if row == start.row {
            start.col.min(cols - 1)
        } else {
            0
        };
        let end_col = if row == end.row {
            end.col.saturating_add(1).min(cols)
        } else {
            cols
        };
        (start_col < end_col).then_some((start_col, end_col))
    }

    fn move_completion_selection(&mut self, delta: isize) {
        let Some(completion) = self.completion.as_mut() else {
            return;
        };
        if completion.candidates.is_empty() {
            return;
        }
        let count = completion.candidates.len() as isize;
        completion.selected =
            ((completion.selected as isize + delta).rem_euclid(count)) as usize;
    }

    fn compute_completion(&self) -> Option<CompletionState> {
        if self.emulator.alt_active() {
            return None;
        }
        let token = current_completion_token(&self.input_chars, self.input_cursor)?;
        if !is_path_completion_context(&token.value, token.has_previous_token) {
            return None;
        }
        let candidates = path_completion_candidates(
            &token,
            self.working_directory.as_deref(),
        )?;
        Some(CompletionState {
            start: token.start,
            end: self.input_cursor.min(self.input_chars.len()),
            candidates,
            selected: 0,
        })
    }

    fn refresh_completion(&mut self) {
        if self.emulator.alt_active() {
            self.completion = None;
            return;
        }
        self.completion = self.compute_completion();
    }

    fn complete_on_tab(&mut self) -> bool {
        if self.emulator.alt_active() {
            self.completion = None;
            return false;
        }
        if let Some(completion) = self.completion.take() {
            if let Some(candidate) = completion
                .candidates
                .get(completion.selected.min(completion.candidates.len().saturating_sub(1)))
                .cloned()
            {
                self.apply_completion(&completion, &candidate);
                return true;
            }
            return false;
        }
        let Some(completion) = self.compute_completion() else {
            return false;
        };
        if completion.candidates.len() == 1 {
            let candidate = completion.candidates[0].clone();
            self.apply_completion(&completion, &candidate);
        } else {
            self.completion = Some(completion);
        }
        true
    }

    fn accept_completion_at(&mut self, index: usize) {
        let Some(completion) = self.completion.take() else {
            return;
        };
        if let Some(candidate) = completion.candidates.get(index).cloned() {
            self.apply_completion(&completion, &candidate);
        }
    }

    fn apply_completion(&mut self, completion: &CompletionState, candidate: &PathCandidate) {
        let start = completion.start.min(self.input_chars.len());
        let end = completion.end.min(self.input_chars.len());
        if end < start {
            return;
        }
        let mut bytes = vec![0x7f; end - start];
        bytes.extend_from_slice(candidate.replacement.as_bytes());
        self.send_input(&bytes);
        let replacement: Vec<char> = candidate.replacement.chars().collect();
        let replacement_len = replacement.len();
        self.input_chars.splice(start..end, replacement);
        self.input_cursor = start + replacement_len;
        self.completion = None;
    }

    fn reset_input_line(&mut self) {
        self.input_chars.clear();
        self.input_cursor = 0;
        self.completion = None;
    }

    fn input_text(&mut self, text: &str) {
        if self.emulator.alt_active() {
            self.completion = None;
            return;
        }
        for ch in text.chars() {
            if ch.is_control() {
                continue;
            }
            let cursor = self.input_cursor.min(self.input_chars.len());
            self.input_chars.insert(cursor, ch);
            self.input_cursor = cursor + 1;
        }
        self.refresh_completion();
    }

    fn input_paste(&mut self, text: &str) {
        if self.emulator.alt_active() {
            self.completion = None;
            return;
        }
        for ch in text.chars() {
            match ch {
                '\r' | '\n' => self.reset_input_line(),
                ch if ch.is_control() => {}
                ch => {
                    let cursor = self.input_cursor.min(self.input_chars.len());
                    self.input_chars.insert(cursor, ch);
                    self.input_cursor = cursor + 1;
                }
            }
        }
        self.refresh_completion();
    }

    fn input_backspace(&mut self) {
        if self.input_cursor > 0 {
            let index = self.input_cursor.min(self.input_chars.len()).saturating_sub(1);
            if index < self.input_chars.len() {
                self.input_chars.remove(index);
            }
            self.input_cursor = index;
        }
        self.refresh_completion();
    }

    fn input_delete(&mut self) {
        if self.input_cursor < self.input_chars.len() {
            self.input_chars.remove(self.input_cursor);
        }
        self.refresh_completion();
    }

    fn input_left(&mut self) {
        self.input_cursor = self.input_cursor.saturating_sub(1);
        self.completion = None;
    }

    fn input_right(&mut self) {
        if self.input_cursor < self.input_chars.len() {
            self.input_cursor += 1;
        }
        self.completion = None;
    }

    fn input_home(&mut self) {
        self.input_cursor = 0;
        self.completion = None;
    }

    fn input_end(&mut self) {
        self.input_cursor = self.input_chars.len();
        self.completion = None;
    }

    fn input_execute(&mut self) {
        if !self.emulator.alt_active() {
            let line: String = self.input_chars.iter().collect();
            if let Some(directory) =
                command_changes_directory(&line, self.working_directory.as_deref())
            {
                self.working_directory = Some(directory);
            }
        }
        self.reset_input_line();
    }

    fn change_directory(&mut self, path: &Path) {
        let path = normalize_terminal_path(path.to_path_buf());
        if self
            .working_directory
            .as_deref()
            .is_some_and(|current| terminal_paths_equal(current, &path))
        {
            return;
        }
        self.working_directory = Some(path);
        if self.alive {
            self.restart();
        } else {
            self.reset_input_line();
            self.selection = None;
        }
    }

    fn restart(&mut self) {
        let _ = self.sender.send(pty::PtyRequest::Shutdown);
        let command_line = TerminalConfig {
            shell: self.shell,
            custom_command: self.custom_shell.clone(),
        }
        .command_line();
        let (sender, request_receiver) = mpsc::channel();
        let (event_sender, receiver) = mpsc::channel();
        pty::spawn_worker(
            request_receiver,
            event_sender,
            self.working_directory.clone(),
            self.emulator.cols() as u16,
            self.emulator.rows() as u16,
            command_line,
        );
        self.sender = sender;
        self.receiver = receiver;
        self.pending_utf8.clear();
        self.emulator.clear();
        self.alive = true;
        self.follow = true;
        self.focus_pending = true;
        self.selection = None;
        self.pending_open = None;
        self.reset_input_line();
        self.invalidate_search();
    }
}

impl Drop for PtySession {
    fn drop(&mut self) {
        let _ = self.sender.send(pty::PtyRequest::Shutdown);
    }
}

pub struct Terminal {
    pub open: bool,
    pub input_focused: bool,
    pty_sessions: Vec<PtySession>,
    active_session: Option<u64>,
    split: bool,
    split_session: Option<u64>,
    next_session_id: u64,
    working_directory: Option<PathBuf>,
    focus_pending: bool,
    shell_config: TerminalConfig,
    pending_output: String,
    search_open: bool,
    search_query: String,
    search_case_sensitive: bool,
    search_index: usize,
    search_total: usize,
    search_needs_scroll: bool,
    search_focus_requested: bool,
    pub search_focused: bool,
    search_signature: Option<(String, bool)>,
    preferred_height: f32,
}

impl Default for Terminal {
    fn default() -> Self {
        Self::with_config(TerminalConfig::default())
    }
}

impl Terminal {
    pub fn with_config(shell_config: TerminalConfig) -> Self {
        Self {
            open: false,
            input_focused: false,
            pty_sessions: Vec::new(),
            active_session: None,
            split: false,
            split_session: None,
            next_session_id: 1,
            working_directory: None,
            focus_pending: false,
            shell_config,
            pending_output: String::new(),
            search_open: false,
            search_query: String::new(),
            search_case_sensitive: false,
            search_index: 0,
            search_total: 0,
            search_needs_scroll: false,
            search_focus_requested: false,
            search_focused: false,
            search_signature: None,
            preferred_height: 300.0,
        }
    }

    pub fn working_directory(&self) -> Option<PathBuf> {
        self.working_directory.clone()
    }

    pub fn panel_height(&self) -> Option<f32> {
        Some(self.preferred_height)
    }

    pub fn set_panel_height(&mut self, height: f32) {
        if height.is_finite() && height >= 120.0 {
            self.preferred_height = height.clamp(120.0, 1400.0);
        }
    }

    pub fn set_shell_config(&mut self, shell_config: TerminalConfig) {
        self.shell_config = shell_config;
    }

    #[cfg(test)]
    pub(crate) fn pending_output_for_test(&self) -> &str {
        &self.pending_output
    }

    pub fn emit_output(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if self.open
            && let Some(id) = self.active_session
            && let Some(session) = self.pty_sessions.iter_mut().find(|session| session.id == id)
            && (!session.alive || session.received_output)
        {
            session.emulator.emit_system_output(text);
            session.follow = true;
            return;
        }
        self.pending_output.push_str(text);
        if self.pending_output.len() > 64 * 1024 {
            let mut cut = self.pending_output.len() - 64 * 1024;
            while !self.pending_output.is_char_boundary(cut) {
                cut += 1;
            }
            self.pending_output.drain(..cut);
        }
    }

    fn flush_pending_output(&mut self) {
        if !self.open || self.pending_output.is_empty() {
            return;
        }
        if self
            .active_session
            .is_none_or(|id| !self.pty_sessions.iter().any(|session| session.id == id))
        {
            if self.pty_sessions.is_empty() {
                self.create_pty_session();
            } else {
                self.active_session = self.pty_sessions.first().map(|session| session.id);
            }
        }
        if let Some(id) = self.active_session
            && let Some(session) = self.pty_sessions.iter().find(|session| session.id == id)
            && session.alive
            && !session.received_output
        {
            return;
        }
        let pending = std::mem::take(&mut self.pending_output);
        if let Some(id) = self.active_session
            && let Some(session) = self.pty_sessions.iter_mut().find(|session| session.id == id)
        {
            session.emulator.emit_system_output(&pending);
            session.follow = true;
        }
    }

    pub fn take_open_request(&mut self) -> Option<TerminalOpenRequest> {
        self.pty_sessions
            .iter_mut()
            .find_map(|session| session.pending_open.take())
    }

    fn create_session_for_split(&mut self) -> Option<u64> {
        let active = self.active_session?;
        if let Some(existing) = self
            .pty_sessions
            .iter()
            .find(|session| session.id != active)
            .map(|session| session.id)
        {
            return Some(existing);
        }
        let id = self.next_session_id;
        self.next_session_id += 1;
        let mut session = PtySession::new(id, self.working_directory.clone(), &self.shell_config);
        session.focus_pending = false;
        self.pty_sessions.push(session);
        Some(id)
    }

    fn toggle_split(&mut self) {
        if self.split {
            self.split = false;
            self.split_session = None;
            self.focus_pending = true;
            return;
        }
        if self.active_session.is_none() {
            self.create_pty_session();
        }
        if let Some(id) = self.create_session_for_split() {
            self.split = true;
            self.split_session = Some(id);
            self.focus_pending = true;
        }
    }

    fn visible_session_ids(&self) -> Vec<u64> {
        let Some(active) = self.active_session else {
            return Vec::new();
        };
        if self.split
            && let Some(secondary) = self.split_session.filter(|id| *id != active)
        {
            let active_index = self
                .pty_sessions
                .iter()
                .position(|session| session.id == active);
            let secondary_index = self
                .pty_sessions
                .iter()
                .position(|session| session.id == secondary);
            if let (Some(active_index), Some(secondary_index)) =
                (active_index, secondary_index)
                && secondary_index < active_index
            {
                return vec![secondary, active];
            }
            return vec![active, secondary];
        }
        vec![active]
    }

    fn toggle_search(&mut self) {
        if self.search_open {
            self.close_search();
            return;
        }
        self.search_open = true;
        self.search_focus_requested = true;
        self.search_focused = false;
        self.search_needs_scroll = true;
        self.search_index = 0;
        self.search_signature = None;
        self.focus_pending = false;
        self.input_focused = false;
        for session in &mut self.pty_sessions {
            session.focus_pending = false;
        }
    }

    fn close_search(&mut self) {
        self.search_open = false;
        self.search_focus_requested = false;
        self.search_focused = false;
        self.focus_pending = self.active_session.is_some();
        for session in &mut self.pty_sessions {
            session.search_matches.clear();
            session.search_cache_key = None;
            session.search_computed_at = None;
            session.search_current = None;
        }
        self.search_total = 0;
        self.search_index = 0;
        self.search_signature = None;
        self.search_needs_scroll = false;
    }

    fn sync_search_matches(&mut self) {
        if !self.search_open {
            for session in &mut self.pty_sessions {
                if !session.search_matches.is_empty() || session.search_current.is_some() {
                    session.search_matches.clear();
                    session.search_cache_key = None;
                    session.search_current = None;
                }
            }
            self.search_total = 0;
            self.search_index = 0;
            self.search_signature = None;
            self.search_needs_scroll = false;
            return;
        }
        let ids = self.visible_session_ids();
        let signature = (self.search_query.clone(), self.search_case_sensitive);
        if self.search_signature.as_ref() != Some(&signature) {
            self.search_signature = Some(signature.clone());
            self.search_index = 0;
            self.search_needs_scroll = true;
        }
        for session in &mut self.pty_sessions {
            session.search_current = None;
            if ids.contains(&session.id) {
                session.refresh_search(&signature.0, signature.1);
            } else if !session.search_matches.is_empty() {
                session.search_matches.clear();
                session.search_cache_key = None;
                session.search_computed_at = None;
            }
        }
        let total: usize = ids
            .iter()
            .filter_map(|id| self.pty_sessions.iter().find(|session| session.id == *id))
            .map(|session| session.search_matches.len())
            .sum();
        self.search_total = total;
        if total == 0 {
            self.search_index = 0;
        } else if self.search_index >= total {
            self.search_index = 0;
            self.search_needs_scroll = true;
        }
    }

    fn assign_search_current(&mut self) {
        let ids = self.visible_session_ids();
        let mut remaining = self.search_index;
        let mut found = None;
        for id in ids {
            let Some(session) = self.pty_sessions.iter().find(|session| session.id == id) else {
                continue;
            };
            if remaining < session.search_matches.len() {
                found = Some((id, session.search_matches[remaining]));
                break;
            }
            remaining -= session.search_matches.len();
        }
        let scroll = self.search_needs_scroll;
        if let Some((id, found)) = found
            && let Some(session) = self.pty_sessions.iter_mut().find(|session| session.id == id)
        {
            session.search_current = Some(found);
            if scroll {
                session.scroll_to_row = Some(found.row);
                session.follow = false;
            }
        }
        self.search_needs_scroll = false;
    }

    fn show_search_bar(&mut self, ui: &mut egui::Ui, palette: &Palette) {
        egui::Frame::NONE
            .outer_margin(egui::Margin::symmetric(10, 4))
            .fill(palette.surface)
            .stroke(Stroke::new(1.0, terminal_alpha(palette.border, 150)))
            .corner_radius(egui::CornerRadius::same(9))
            .inner_margin(egui::Margin::symmetric(8, 4))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = egui::Vec2::new(6.0, 4.0);
                    let (icon_rect, _) = ui.allocate_exact_size(
                        egui::Vec2::new(15.0, 18.0),
                        egui::Sense::hover(),
                    );
                    paint_terminal_glyph(
                        ui.painter(),
                        TerminalGlyph::Find,
                        Pos2::new(icon_rect.left() + 7.0, icon_rect.center().y),
                        palette.muted,
                        0.72,
                    );
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut self.search_query)
                            .id_salt("terminal_search_query")
                            .hint_text("Search terminal output")
                            .desired_width(220.0)
                            .return_key(None)
                            .event_filter(egui::EventFilter {
                                horizontal_arrows: true,
                                vertical_arrows: true,
                                tab: false,
                                escape: true,
                            })
                            .font(egui::TextStyle::Monospace)
                            .frame(
                                egui::Frame::NONE
                                    .fill(palette.bg)
                                    .stroke(Stroke::new(
                                        1.0,
                                        terminal_alpha(palette.border, 150),
                                    ))
                                    .corner_radius(egui::CornerRadius::same(7))
                                    .inner_margin(egui::Margin::symmetric(9, 3)),
                            ),
                    );
                    if self.search_focus_requested {
                        response.request_focus();
                        self.search_focus_requested = false;
                    }
                    self.search_focused = response.has_focus();
                    let edit_focused = self.search_focused;
                    let (enter, escape, shift) = if edit_focused {
                        ui.input(|input| {
                            (
                                input.key_pressed(Key::Enter),
                                input.key_pressed(Key::Escape),
                                input.modifiers.shift,
                            )
                        })
                    } else {
                        (false, false, false)
                    };
                    if terminal_search_toggle(
                        ui,
                        "Aa",
                        self.search_case_sensitive,
                        palette,
                    )
                    .on_hover_text("Match case")
                    .clicked()
                    {
                        self.search_case_sensitive = !self.search_case_sensitive;
                    }
                    self.sync_search_matches();
                    let total = self.search_total;
                    let mut move_next = false;
                    let mut move_prev = false;
                    if total > 0 {
                        if terminal_icon_button(ui, TerminalGlyph::ArrowUp, 24.0, false, palette)
                            .on_hover_text("Previous match (Shift+Enter)")
                            .clicked()
                        {
                            move_prev = true;
                        }
                        if terminal_icon_button(
                            ui,
                            TerminalGlyph::ArrowDown,
                            24.0,
                            false,
                            palette,
                        )
                        .on_hover_text("Next match (Enter)")
                        .clicked()
                        {
                            move_next = true;
                        }
                        ui.label(
                            RichText::new(format!("{}/{}", self.search_index + 1, total))
                                .size(10.5)
                                .color(palette.text),
                        );
                    } else {
                        ui.label(
                            RichText::new("0/0")
                                .size(10.5)
                                .color(palette.muted),
                        );
                    }
                    let mut close_search = false;
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(2.0);
                        let close_clicked = terminal_icon_button(
                            ui,
                            TerminalGlyph::Close,
                            24.0,
                            false,
                            palette,
                        )
                        .on_hover_text("Close search (Esc)")
                        .clicked();
                        if close_clicked {
                            close_search = true;
                        }
                    });
                    if close_search {
                        self.close_search();
                        return;
                    }
                    if escape {
                        self.close_search();
                        return;
                    }
                    if total > 0 {
                        if enter {
                            if shift {
                                move_prev = true;
                            } else {
                                move_next = true;
                            }
                        }
                        if move_next {
                            self.search_index = (self.search_index + 1) % total;
                            self.search_needs_scroll = true;
                        }
                        if move_prev {
                            self.search_index = (self.search_index + total - 1) % total;
                            self.search_needs_scroll = true;
                        }
                    }
                    self.assign_search_current();
                });
            });
    }
    pub fn show_panel(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        palette: &Palette,
    ) -> egui::Response {
        let response = egui::Panel::bottom("terminal")
            .default_size(self.preferred_height)
            .min_size(150.0)
            .resizable(true)
            .frame(egui::Frame::NONE.fill(palette.panel))
            .show(ui, |ui| {
                self.show(ui, ctx, palette);
            })
            .response;
        let height = response.rect.height();
        if height.is_finite() && height >= 120.0 {
            self.preferred_height = height;
        }
        response
    }

    pub fn run_in_new_session(&mut self, directory: &Path, command: &str) -> Result<(), String> {
        let directory = std::fs::canonicalize(directory).map_err(|error| error.to_string())?;
        if !directory.is_dir() {
            return Err("Project directory is not a folder".into());
        }
        let id = self.next_session_id;
        self.next_session_id += 1;
        let mut session = PtySession::new(id, Some(directory), &self.shell_config);
        if !session.alive {
            return Err("Could not start the terminal command".into());
        }
        session.send_input(format!("{}\r", command.trim()).as_bytes());
        if !session.alive {
            return Err("Could not start the terminal command".into());
        }
        self.pty_sessions.push(session);
        self.active_session = Some(id);
        self.open = true;
        self.input_focused = false;
        self.focus_pending = true;
        Ok(())
    }

    pub fn toggle(&mut self) {
        self.open = !self.open;
        self.input_focused = false;
        self.focus_pending = self.open;
        if self.open && self.pty_sessions.is_empty() {
            self.create_pty_session();
        }
    }

    pub fn set_working_directory(&mut self, path: impl AsRef<Path>) -> io::Result<()> {
        let path = std::fs::canonicalize(path)?;
        if !path.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::NotADirectory,
                "terminal working path is not a directory",
            ));
        }
        let path = normalize_terminal_path(path);
        self.working_directory = Some(path.clone());
        for session in &mut self.pty_sessions {
            session.change_directory(&path);
        }
        Ok(())
    }

    pub fn show(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, palette: &Palette) {
        self.poll_results();
        self.flush_pending_output();
        let tab_info: Vec<(u64, String, bool)> = self
            .pty_sessions
            .iter()
            .map(|session| (session.id, session.title.clone(), session.alive))
            .collect();
        let mut selected_session = None;
        let mut close_session = None;
        let mut add_session = false;
        let mut close_panel = false;
        let mut toggle_split = false;
        let active_pty_index = self
            .pty_sessions
            .iter()
            .position(|session| Some(session.id) == self.active_session);
        let mut focus_pending = self.focus_pending;
        let mut input_focused = false;
        let mut consumed_focus = false;
        let panel_rect = ui.max_rect();
        ui.vertical(|ui| {
            egui::Frame::NONE
                .fill(palette.panel)
                .inner_margin(egui::Margin::symmetric(10, 5))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = egui::Vec2::new(6.0, 4.0);
                        let (badge_rect, badge_response) = ui.allocate_exact_size(
                            egui::Vec2::new(26.0, 26.0),
                            egui::Sense::hover(),
                        );
                        ui.painter().rect_filled(
                            badge_rect,
                            egui::CornerRadius::same(7),
                            terminal_alpha(palette.accent, 28),
                        );
                        ui.painter().rect_stroke(
                            badge_rect.shrink(0.5),
                            egui::CornerRadius::same(7),
                            Stroke::new(1.0, terminal_alpha(palette.accent, 78)),
                            egui::StrokeKind::Inside,
                        );
                        paint_terminal_glyph(
                            ui.painter(),
                            TerminalGlyph::Terminal,
                            badge_rect.center(),
                            palette.accent,
                            0.9,
                        );
                        let _ = badge_response.on_hover_text(
                            "Drag the panel's top edge to resize. Shell sessions run in ConPTY.",
                        );
                        let _ = ui
                            .label(
                                RichText::new("TERMINAL")
                                    .strong()
                                    .size(10.5)
                                    .color(terminal_mix(
                                        palette.muted,
                                        palette.text,
                                        0.38,
                                    )),
                            )
                            .on_hover_text(
                                "Drag the panel's top edge to resize. Shell sessions run in ConPTY.",
                            );
                        ui.add_space(2.0);
                        let (divider, _) = ui.allocate_exact_size(
                            egui::Vec2::new(1.0, 18.0),
                            egui::Sense::hover(),
                        );
                        ui.painter().line_segment(
                            [
                                Pos2::new(divider.center().x, divider.top() + 1.0),
                                Pos2::new(divider.center().x, divider.bottom() - 1.0),
                            ],
                            Stroke::new(1.0, terminal_alpha(palette.border, 210)),
                        );
                        ui.add_space(2.0);
                        let controls_reserve = 206.0;
                        let tab_area_width = (ui.available_width() - controls_reserve).max(0.0);
                        egui::ScrollArea::horizontal()
                            .id_salt("terminal_tabs")
                            .max_width(tab_area_width)
                            .max_height(28.0)
                            .auto_shrink([true, false])
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing = egui::Vec2::new(4.0, 0.0);
                                    for (id, title, running) in &tab_info {
                                        let active = self.active_session == Some(*id);
                                        let tab_width = (tab_area_width
                                            / tab_info.len().clamp(1, 4) as f32)
                                            .clamp(118.0, 168.0);
                                        let (rect, tab_response) = ui.allocate_exact_size(
                                            egui::Vec2::new(tab_width, 28.0),
                                            egui::Sense::click(),
                                        );
                                        let hovered = tab_response.hovered();
                                        let radius = egui::CornerRadius::same(8);
                                        let painter = ui.painter();
                                        if active {
                                            painter.rect_filled(rect, radius, palette.surface);
                                            painter.rect_stroke(
                                                rect.shrink(0.5),
                                                radius,
                                                Stroke::new(
                                                    1.0,
                                                    terminal_alpha(palette.border, 230),
                                                ),
                                                egui::StrokeKind::Inside,
                                            );
                                            let underline = Rect::from_min_size(
                                                Pos2::new(
                                                    rect.left() + 12.0,
                                                    rect.bottom() - 2.6,
                                                ),
                                                egui::Vec2::new(
                                                    (rect.width() - 24.0).max(0.0),
                                                    2.0,
                                                ),
                                            );
                                            painter.rect_filled(
                                                underline,
                                                egui::CornerRadius::same(1),
                                                palette.accent,
                                            );
                                        } else if hovered {
                                            painter.rect_filled(
                                                rect,
                                                radius,
                                                terminal_alpha(palette.surface, 155),
                                            );
                                        }
                                        let dot = Pos2::new(rect.left() + 13.0, rect.center().y);
                                        if *running {
                                            painter.circle_filled(
                                                dot,
                                                3.5,
                                                terminal_alpha(palette.insert, 36),
                                            );
                                            painter.circle_filled(dot, 2.2, palette.insert);
                                        } else {
                                            painter.circle_stroke(
                                                dot,
                                                2.2,
                                                Stroke::new(1.1, palette.muted),
                                            );
                                        }
                                        let text_color = if active {
                                            palette.text
                                        } else if hovered {
                                            terminal_mix(palette.muted, palette.text, 0.55)
                                        } else {
                                            palette.muted
                                        };
                                        let font = egui::FontId::proportional(12.0);
                                        let max_text = (rect.width() - 49.0).max(0.0);
                                        let title = terminal_truncate_end(
                                            painter,
                                            title,
                                            &font,
                                            max_text,
                                        );
                                        let galley = painter.layout_no_wrap(
                                            title,
                                            font,
                                            text_color,
                                        );
                                        painter.galley(
                                            Pos2::new(
                                                rect.left() + 22.0,
                                                rect.center().y - galley.size().y / 2.0,
                                            ),
                                            galley,
                                            text_color,
                                        );
                                        let close_center =
                                            Pos2::new(rect.right() - 14.0, rect.center().y);
                                        let close_rect = Rect::from_center_size(
                                            close_center,
                                            egui::Vec2::splat(20.0),
                                        );
                                        let close_response = ui.interact(
                                            close_rect,
                                            egui::Id::unique(("terminal-tab-close", *id)),
                                            egui::Sense::click(),
                                        );
                                        if close_response.hovered() {
                                            let danger = Color32::from_rgb(248, 113, 113);
                                            painter.circle_filled(
                                                close_center,
                                                9.0,
                                                terminal_alpha(danger, 28),
                                            );
                                            paint_terminal_glyph(
                                                painter,
                                                TerminalGlyph::Close,
                                                close_center,
                                                danger,
                                                0.68,
                                            );
                                        } else {
                                            paint_terminal_glyph(
                                                painter,
                                                TerminalGlyph::Close,
                                                close_center,
                                                if active {
                                                    terminal_mix(
                                                        palette.muted,
                                                        palette.text,
                                                        0.45,
                                                    )
                                                } else {
                                                    palette.muted
                                                },
                                                0.68,
                                            );
                                        }
                                        if close_response.clicked() {
                                            close_session = Some(*id);
                                        } else if tab_response.clicked() {
                                            selected_session = Some(*id);
                                        }
                                    }
                                });
                            });
                        if terminal_icon_button(ui, TerminalGlyph::Plus, 26.0, false, palette)
                            .on_hover_text("New terminal")
                            .clicked()
                        {
                            add_session = true;
                        }
                        if terminal_labeled_button(
                            ui,
                            "Split",
                            TerminalGlyph::Split,
                            self.split,
                            palette,
                        )
                        .on_hover_text("Show two terminal sessions side by side")
                        .clicked()
                        {
                            toggle_split = true;
                        }
                        if terminal_labeled_button(
                            ui,
                            "Find",
                            TerminalGlyph::Find,
                            self.search_open,
                            palette,
                        )
                        .on_hover_text("Search terminal output across visible panes")
                        .clicked()
                        {
                            self.toggle_search();
                        }
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                ui.add_space(2.0);
                                if terminal_icon_button(
                                    ui,
                                    TerminalGlyph::Close,
                                    26.0,
                                    true,
                                    palette,
                                )
                                .on_hover_text("Hide terminal panel")
                                .clicked()
                                {
                                    close_panel = true;
                                }
                            },
                        );
                    });
                });
            let (header_rule, _) = ui.allocate_exact_size(
                egui::Vec2::new(ui.available_width(), 1.0),
                egui::Sense::hover(),
            );
            ui.painter().rect_filled(
                header_rule,
                0,
                terminal_alpha(palette.border, 195),
            );
            if self.search_open {
                self.show_search_bar(ui, palette);
            } else {
                self.search_focused = false;
                self.sync_search_matches();
            }
            focus_pending = self.focus_pending;

            let secondary_index = if self.split {
                self.split_session
                    .and_then(|id| {
                        self.pty_sessions
                            .iter()
                            .position(|session| session.id == id)
                    })
                    .filter(|index| Some(*index) != active_pty_index)
            } else {
                None
            };
            if let (Some(primary), Some(secondary)) = (active_pty_index, secondary_index) {
                let primary_id = self.pty_sessions[primary].id;
                let secondary_id = self.pty_sessions[secondary].id;
                let (first, second, first_id, second_id) = if primary < secondary {
                    let (left, right) = self.pty_sessions.split_at_mut(secondary);
                    (&mut left[primary], &mut right[0], primary_id, secondary_id)
                } else {
                    let (left, right) = self.pty_sessions.split_at_mut(primary);
                    (&mut left[secondary], &mut right[0], secondary_id, primary_id)
                };
                let mut left_focused = false;
                let mut left_consumed = false;
                let mut right_focused = false;
                let mut right_consumed = false;
                let mut left_activated = false;
                let mut right_activated = false;
                let current_active = self.active_session;
                let first_focus = focus_pending && current_active == Some(first_id);
                let second_focus = focus_pending && current_active == Some(second_id);
                ui.columns(2, |columns| {
                    columns[0].vertical(|ui| {
                        left_activated = show_pty_session(
                            ui,
                            ctx,
                            palette,
                            first,
                            first_focus,
                            &mut left_focused,
                            &mut left_consumed,
                        );
                    });
                    columns[1].vertical(|ui| {
                        right_activated = show_pty_session(
                            ui,
                            ctx,
                            palette,
                            second,
                            second_focus,
                            &mut right_focused,
                            &mut right_consumed,
                        );
                    });
                });
                if left_focused || right_focused {
                    input_focused = true;
                }
                if left_consumed || right_consumed {
                    consumed_focus = true;
                }
                if right_activated && current_active != Some(second_id) {
                    selected_session = Some(second_id);
                } else if left_activated && current_active != Some(first_id) {
                    selected_session = Some(first_id);
                }
            } else if let Some(index) = active_pty_index {
                let _ = show_pty_session(
                    ui,
                    ctx,
                    palette,
                    &mut self.pty_sessions[index],
                    focus_pending,
                    &mut input_focused,
                    &mut consumed_focus,
                );
            } else {
                ui.add_space(14.0);
                ui.vertical_centered(|ui| {
                    let (badge, _) = ui.allocate_exact_size(
                        egui::Vec2::splat(34.0),
                        egui::Sense::hover(),
                    );
                    ui.painter().rect_filled(
                        badge,
                        egui::CornerRadius::same(9),
                        terminal_alpha(palette.accent, 24),
                    );
                    ui.painter().rect_stroke(
                        badge.shrink(0.5),
                        egui::CornerRadius::same(9),
                        Stroke::new(1.0, terminal_alpha(palette.accent, 75)),
                        egui::StrokeKind::Inside,
                    );
                    paint_terminal_glyph(
                        ui.painter(),
                        TerminalGlyph::Terminal,
                        badge.center(),
                        palette.accent,
                        1.15,
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new("No active terminal")
                            .strong()
                            .size(13.0)
                            .color(palette.text),
                    );
                    ui.label(
                        RichText::new("Press + to start a shell.")
                            .size(11.5)
                            .color(palette.muted),
                    );
                });
            }
        });
        let top_y = panel_rect.top() + 0.5;
        ui.painter().line_segment(
            [
                Pos2::new(panel_rect.left(), top_y),
                Pos2::new(panel_rect.right(), top_y),
            ],
            Stroke::new(1.0, terminal_alpha(palette.border, 230)),
        );
        let glint_end = (panel_rect.left() + 88.0).min(panel_rect.right());
        ui.painter().line_segment(
            [
                Pos2::new(panel_rect.left() + 10.0, top_y),
                Pos2::new(glint_end, top_y),
            ],
            Stroke::new(1.0, terminal_alpha(palette.accent, 170)),
        );

        self.input_focused = input_focused;
        if consumed_focus {
            self.focus_pending = false;
        }
        if toggle_split {
            self.toggle_split();
        }
        if let Some(id) = selected_session {
            let previous_active = self.active_session;
            if self.split {
                if self.split_session == Some(id) {
                    self.split_session = previous_active.filter(|old| *old != id);
                } else if previous_active != Some(id) && self.split_session.is_none() {
                    self.split_session = previous_active.filter(|old| *old != id);
                }
            }
            self.active_session = Some(id);
            self.focus_pending = true;
        }
        if add_session {
            self.create_pty_session();
        }
        if let Some(id) = close_session {
            self.close_session(id);
        }
        if close_panel {
            self.open = false;
            self.input_focused = false;
            self.search_focused = false;
            self.focus_pending = false;
        }

        if self.pty_sessions.iter().any(|session| session.alive) {
            ctx.request_repaint_after(Duration::from_millis(30));
        }
    }

    fn poll_results(&mut self) {
        for session in &mut self.pty_sessions {
            let _ = session.poll_results();
        }
    }

    fn create_pty_session(&mut self) {
        let id = self.next_session_id;
        self.next_session_id += 1;
        self.pty_sessions.push(PtySession::new(
            id,
            self.working_directory.clone(),
            &self.shell_config,
        ));
        self.active_session = Some(id);
        self.focus_pending = true;
    }

    fn close_session(&mut self, id: u64) {
        let was_active = self.active_session == Some(id);
        let Some(index) = self
            .pty_sessions
            .iter()
            .position(|session| session.id == id)
        else {
            return;
        };
        self.pty_sessions.remove(index);
        if was_active {
            self.active_session = self.pty_sessions.first().map(|session| session.id);
            self.focus_pending = self.active_session.is_some();
        }
        if self.pty_sessions.is_empty() {
            self.input_focused = false;
            self.split = false;
            self.split_session = None;
        } else if self.split {
            let active = self.active_session;
            let valid_secondary = self.split_session.filter(|secondary| {
                Some(*secondary) != active
                    && self.pty_sessions.iter().any(|session| session.id == *secondary)
            });
            self.split_session = valid_secondary.or_else(|| {
                self.pty_sessions
                    .iter()
                    .find(|session| Some(session.id) != active)
                    .map(|session| session.id)
            });
            if self.split_session.is_none() {
                self.split = false;
            }
        }
    }
}

fn current_completion_token(chars: &[char], cursor: usize) -> Option<CompletionToken> {
    let cursor = cursor.min(chars.len());
    let mut token_start = 0usize;
    let mut quote: Option<char> = None;
    for index in 0..cursor {
        let ch = chars[index];
        if let Some(active) = quote {
            if ch == active {
                quote = None;
            }
        } else if ch == '\'' || ch == '"' {
            quote = Some(ch);
        } else if ch.is_whitespace() || matches!(ch, '|' | ';' | '&' | '<' | '>') {
            token_start = index + 1;
        }
    }
    let raw = &chars[token_start..cursor];
    let quote_char = raw
        .first()
        .copied()
        .filter(|ch| *ch == '\'' || *ch == '"');
    let (inner, quote_open) = if let Some(q) = quote_char {
        let rest = &raw[1..];
        if !rest.is_empty() && rest.last() == Some(&q) {
            (&rest[..rest.len() - 1], false)
        } else {
            (rest, true)
        }
    } else {
        (raw, false)
    };
    let value: String = if let Some(q) = quote_char {
        let mut result = String::new();
        let mut iter = inner.iter().copied().peekable();
        while let Some(ch) = iter.next() {
            if ch == q {
                if q == '\'' && iter.peek() == Some(&'\'') {
                    iter.next();
                }
                result.push(q);
            } else {
                result.push(ch);
            }
        }
        result
    } else {
        inner.iter().collect()
    };
    let has_previous_token = chars[..token_start]
        .iter()
        .any(|ch| !ch.is_whitespace());
    Some(CompletionToken {
        start: token_start,
        value,
        quote: quote_char,
        quote_open,
        has_previous_token,
    })
}

fn is_path_completion_context(value: &str, has_previous_token: bool) -> bool {
    !value.is_empty()
        && (has_previous_token
            || value.contains('\\')
            || value.contains('/')
            || value.starts_with('.'))
}

fn split_completion_path(value: &str) -> (&str, &str) {
    match value.rfind(|ch| ch == '\\' || ch == '/') {
        Some(index) => (&value[..=index], &value[index + 1..]),
        None => ("", value),
    }
}

fn resolve_completion_directory(cwd: Option<&Path>, dir_part: &str) -> Option<PathBuf> {
    if dir_part.contains('$') || dir_part.contains('%') {
        return None;
    }
    let cwd = match cwd {
        Some(path) => path.to_path_buf(),
        None => std::env::current_dir().ok()?,
    };
    let base = if dir_part.is_empty() {
        cwd
    } else if let Some(rest) = dir_part.strip_prefix('~') {
        let home = PathBuf::from(std::env::var_os("USERPROFILE")?);
        if rest.is_empty() {
            home
        } else {
            home.join(rest.trim_start_matches(['\\', '/']))
        }
    } else if Path::new(dir_part).is_absolute() {
        PathBuf::from(dir_part)
    } else if dir_part.len() >= 2 && dir_part.as_bytes()[1] == b':' {
        PathBuf::from(dir_part)
    } else {
        cwd.join(dir_part)
    };
    base.is_dir().then_some(base)
}

fn needs_shell_quotes(text: &str) -> bool {
    text.chars().any(|ch| {
        ch.is_whitespace()
            || matches!(
                ch,
                '\'' | '"' | '&' | '|' | '<' | '>' | '^' | '(' | ')' | '%' | '$' | ';' | ',' | '='
                    | '`'
            )
    })
}

fn completion_replacement(
    path_text: &str,
    is_dir: bool,
    quote: Option<char>,
    quote_open: bool,
) -> String {
    let path_text = if is_dir && !path_text.ends_with(['\\', '/']) {
        format!("{path_text}\\")
    } else {
        path_text.to_owned()
    };
    if quote.is_none() && !needs_shell_quotes(&path_text) {
        return path_text;
    }
    let q = quote.unwrap_or('\'');
    let escaped = if q == '\'' {
        path_text.replace('\'', "''")
    } else {
        path_text
    };
    if is_dir && (quote.is_none() || quote_open) {
        format!("{q}{escaped}")
    } else {
        format!("{q}{escaped}{q}")
    }
}

fn path_completion_candidates(
    token: &CompletionToken,
    cwd: Option<&Path>,
) -> Option<Vec<PathCandidate>> {
    let (dir_part, name_prefix) = split_completion_path(&token.value);
    let base = resolve_completion_directory(cwd, dir_part)?;
    let prefix_lower = name_prefix.to_lowercase();
    let mut candidates = Vec::new();
    for entry in std::fs::read_dir(&base).ok()? {
        let Ok(entry) = entry else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.is_empty() || !name.to_lowercase().starts_with(&prefix_lower) {
            continue;
        }
        let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir()) || entry.path().is_dir();
        let path_text = format!("{dir_part}{name}");
        let replacement =
            completion_replacement(&path_text, is_dir, token.quote, token.quote_open);
        let label = if is_dir {
            format!("{name}\\")
        } else {
            name
        };
        candidates.push(PathCandidate {
            label,
            replacement,
            is_dir,
        });
    }
    if candidates.is_empty() {
        return None;
    }
    candidates.sort_by(|left, right| {
        right
            .is_dir
            .cmp(&left.is_dir)
            .then_with(|| left.label.to_lowercase().cmp(&right.label.to_lowercase()))
    });
    Some(candidates)
}

fn split_shell_words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut has_token = false;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        if let Some(q) = quote {
            if ch == q {
                if q == '\'' && chars.peek() == Some(&'\'') {
                    current.push('\'');
                    chars.next();
                } else {
                    quote = None;
                }
            } else {
                current.push(ch);
            }
        } else if ch == '\'' || ch == '"' {
            quote = Some(ch);
            has_token = true;
        } else if ch.is_whitespace() {
            if has_token {
                words.push(std::mem::take(&mut current));
                has_token = false;
            }
        } else {
            current.push(ch);
            has_token = true;
        }
    }
    if has_token {
        words.push(current);
    }
    words
}

fn command_changes_directory(line: &str, cwd: Option<&Path>) -> Option<PathBuf> {
    let words = split_shell_words(line);
    let command = words
        .first()?
        .rsplit(['\\', '/'])
        .next()?
        .to_ascii_lowercase();
    if !matches!(
        command.as_str(),
        "cd" | "chdir" | "sl" | "set-location"
    ) {
        return None;
    }
    let mut target: Option<&str> = None;
    let mut index = 1;
    while index < words.len() {
        let word = &words[index];
        let lower = word.to_ascii_lowercase();
        if matches!(lower.as_str(), "-path" | "-literalpath") {
            if let Some(value) = words.get(index + 1) {
                target = Some(value.as_str());
                index += 2;
                continue;
            }
        }
        if let Some((flag, value)) = word.split_once(':')
            && matches!(
                flag.to_ascii_lowercase().as_str(),
                "-path" | "-literalpath"
            )
            && !value.is_empty()
        {
            target = Some(value);
            index += 1;
            continue;
        }
        if word.starts_with('-') {
            index += 1;
            continue;
        }
        if target.is_none() {
            target = Some(word.as_str());
        }
        index += 1;
    }
    let target = match target {
        Some("-") => return None,
        Some(target) => target,
        None => {
            return std::env::var_os("USERPROFILE")
                .map(PathBuf::from)
                .filter(|path| path.is_dir());
        }
    };
    if target.contains('$') || target.contains('%') {
        return None;
    }
    let path = if let Some(rest) = target.strip_prefix('~') {
        let home = PathBuf::from(std::env::var_os("USERPROFILE")?);
        if rest.is_empty() {
            home
        } else {
            home.join(rest.trim_start_matches(['\\', '/']))
        }
    } else {
        PathBuf::from(target)
    };
    let candidate = if path.is_absolute() {
        path
    } else {
        cwd.unwrap_or_else(|| Path::new(".")).join(path)
    };
    std::fs::canonicalize(&candidate)
        .ok()
        .filter(|path| path.is_dir())
}

fn shell_display_name(shell: TerminalShell, custom: &str) -> String {
    match shell {
        TerminalShell::Custom => {
            let first = custom.trim().split_whitespace().next().unwrap_or("Shell");
            let cleaned = first.trim_matches('"');
            Path::new(cleaned)
                .file_stem()
                .and_then(|name| name.to_str())
                .filter(|name| !name.is_empty())
                .unwrap_or("Shell")
                .to_owned()
        }
        other => other.short_label().to_owned(),
    }
}

fn is_link_delimiter(ch: char) -> bool {
    ch.is_whitespace()
        || matches!(
            ch,
            '"' | '\'' | '`' | '<' | '>' | '(' | ')' | '[' | ']' | '{' | '}' | ',' | ';' | '|'
        )
}

fn link_token_at(session: &PtySession, row: usize, col: usize) -> Option<(usize, usize, String)> {
    let cells = session.emulator.row_at(row)?;
    let cols = session.emulator.cols().min(cells.len());
    if col >= cols {
        return None;
    }
    let chars: Vec<char> = (0..cols)
        .map(|index| {
            let cell = &cells[index];
            if cell.is_continuation() || cell.ch.is_control() {
                ' '
            } else {
                cell.ch
            }
        })
        .collect();
    for quote in ['"', '\''] {
        let positions: Vec<usize> = chars
            .iter()
            .enumerate()
            .filter_map(|(index, ch)| (*ch == quote).then_some(index))
            .collect();
        for pair in positions.chunks_exact(2) {
            let (open, close) = (pair[0], pair[1]);
            if col >= open && col <= close && close > open + 1 {
                let token: String = chars[open + 1..close].iter().collect();
                let trimmed = token.trim();
                if !trimmed.is_empty() {
                    return Some((open + 1, close, trimmed.to_owned()));
                }
            }
        }
    }
    if is_link_delimiter(chars[col]) {
        return None;
    }
    let mut start = col;
    while start > 0 && !is_link_delimiter(chars[start - 1]) {
        start -= 1;
    }
    let mut end = col + 1;
    while end < cols && !is_link_delimiter(chars[end]) {
        end += 1;
    }
    while end > start && matches!(chars[end - 1], '.' | ',' | ':' | '!' | ')' | ']' | '}') {
        end -= 1;
    }
    if end <= start {
        return None;
    }
    let token: String = chars[start..end].iter().collect();
    Some((start, end, token))
}

fn split_line_col(token: &str) -> (&str, Option<usize>, Option<usize>) {
    if token.contains("://") {
        return (token, None, None);
    }
    let mut base = token;
    let mut numbers = Vec::new();
    while numbers.len() < 2 {
        let Some((prefix, suffix)) = base.rsplit_once(':') else {
            break;
        };
        let is_number = !suffix.is_empty() && suffix.chars().all(|ch| ch.is_ascii_digit());
        let drive_letter = prefix.len() == 1 && prefix.chars().all(|ch| ch.is_ascii_alphabetic());
        if !is_number || prefix.is_empty() || prefix.ends_with(':') || drive_letter {
            break;
        }
        let Ok(value) = suffix.parse::<usize>() else {
            break;
        };
        numbers.push(value);
        base = prefix;
    }
    match numbers.as_slice() {
        [] => (base, None, None),
        [line] => (base, Some(*line), None),
        [col, line] => (base, Some(*line), Some(*col)),
        _ => (base, None, None),
    }
}

fn resolve_link_token(token: &str, working_directory: Option<&Path>) -> Option<TerminalOpenRequest> {
    let token = token.trim_matches(|ch| matches!(ch, '(' | ')' | '[' | ']' | '{' | '}' | '"' | '\''));
    if token.is_empty() {
        return None;
    }
    let lower = token.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Some(TerminalOpenRequest::Url(token.to_owned()));
    }
    let (base, line, col) = split_line_col(token);
    if base.is_empty() {
        return None;
    }
    let candidate = Path::new(base);
    let full = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        working_directory?.join(candidate)
    };
    let canonical = std::fs::canonicalize(&full).ok()?;
    if !canonical.is_file() {
        return None;
    }
    Some(TerminalOpenRequest::File {
        path: normalize_terminal_path(canonical),
        line,
        col,
    })
}

pub fn open_external_url(url: &str) -> bool {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let operation: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();
    let target: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            operation.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        )
    };
    result as usize > 32
}

fn show_pty_session(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    palette: &Palette,
    session: &mut PtySession,
    global_focus_pending: bool,
    input_focused: &mut bool,
    consumed_focus: &mut bool,
) -> bool {
    let mut copy_all = false;
    let mut restart = false;
    let mut toolbar_action = false;
    let mut pane_activated = false;
    let shell_title = session.emulator.title().to_owned();
    let shell_label = session.shell_label.clone();
    let directory_text = session.working_directory.as_deref().map(|directory| {
        normalize_terminal_path(directory.to_path_buf())
            .display()
            .to_string()
    });
    ui.add_space(3.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = egui::Vec2::new(4.0, 2.0);
        ui.add_space(10.0);
        let status_label = if session.alive {
            "Running"
        } else {
            shell_label.as_str()
        };
        let status = terminal_status_chip(ui, status_label, session.alive, palette);
        if !shell_title.is_empty() {
            let _ = status.on_hover_text(format!("Shell title: {shell_title}"));
        }
        let (separator, _) = ui.allocate_exact_size(
            egui::Vec2::new(1.0, 14.0),
            egui::Sense::hover(),
        );
        ui.painter().line_segment(
            [
                Pos2::new(separator.center().x, separator.top() + 1.0),
                Pos2::new(separator.center().x, separator.bottom() - 1.0),
            ],
            Stroke::new(1.0, terminal_alpha(palette.border, 180)),
        );
        if terminal_labeled_button(
            ui,
            "Restart",
            TerminalGlyph::Restart,
            false,
            palette,
        )
        .on_hover_text(format!(
            "Kill this shell and start a new {shell_label} in the terminal directory"
        ))
        .clicked()
        {
            restart = true;
        }
        if terminal_labeled_button(ui, "Clear", TerminalGlyph::Clear, false, palette)
            .on_hover_text("Clear the terminal screen and scrollback")
            .clicked()
        {
            session.emulator.clear();
            session.selection = None;
            session.completion = None;
            session.invalidate_search();
            toolbar_action = true;
        }
        if terminal_labeled_button(ui, "Copy", TerminalGlyph::Copy, false, palette)
            .on_hover_text("Copy selected text, or all terminal text without color codes")
            .clicked()
        {
            copy_all = true;
            toolbar_action = true;
        }
        if let Some(path) = directory_text.as_deref()
            && ui.available_width() > 100.0
        {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(10.0);
                let _ = terminal_path_chip(ui, path, palette).on_hover_text(path);
            });
        }
    });
    if restart {
        session.restart();
    }
    if toolbar_action || restart {
        session.focus_pending = true;
    }
    if copy_all {
        let text = session
            .selected_text()
            .unwrap_or_else(|| session.emulator.plain_text());
        ctx.copy_text(text);
    }
    if restart || toolbar_action || copy_all {
        pane_activated = true;
    }

    let mut terminal_focused = false;
    let frame_output = egui::Frame::NONE
        .fill(palette.bg)
        .stroke(Stroke::new(1.0, terminal_alpha(palette.border, 210)))
        .outer_margin(egui::Margin {
            left: 10,
            right: 10,
            top: 4,
            bottom: 10,
        })
        .inner_margin(egui::Margin::symmetric(12, 10))
        .corner_radius(egui::CornerRadius::same(10))
        .show(ui, |ui| {
            let font = egui::FontId::monospace(13.0);
            let m_galley =
                ui.painter()
                    .layout_no_wrap("M".to_owned(), font.clone(), palette.text);
            let mg_galley =
                ui.painter()
                    .layout_no_wrap("Mg".to_owned(), font.clone(), palette.text);
            let cell_width = m_galley.size().x.max(1.0);
            let row_height = (mg_galley.size().y + 1.0).max(1.0);
            let available_width = (ui.available_width() - 14.0).max(cell_width * 8.0);
            let available_height = ui.available_height().clamp(row_height * 4.0, 1200.0);
            let cols = ((available_width / cell_width).floor() as usize).max(2);
            let rows = ((available_height / row_height).floor() as usize).max(1);
            let view_height = rows as f32 * row_height;
            if session.emulator.cols() != cols || session.emulator.rows() != rows {
                session.resize(cols, rows);
            }
            let request_focus = session.focus_pending || global_focus_pending;
            let mut focused_now = false;
            let mut consumed = false;
            let mut completion_anchor: Option<Pos2> = None;

            let scroll_output = egui::ScrollArea::vertical()
                .id_salt(("terminal_pty", session.id))
                .max_height(view_height)
                .min_scrolled_height(view_height)
                .auto_shrink([false, false])
                .stick_to_bottom(session.follow)
                .show(ui, |ui| {
                    let total_rows = session.emulator.total_rows().max(1);
                    let content_width = (cols as f32 * cell_width).max(ui.available_width());
                    let content_size =
                        egui::Vec2::new(content_width, total_rows as f32 * row_height);
                    let (rect, _) =
                        ui.allocate_exact_size(content_size, egui::Sense::hover());
                    let response = ui.interact(
                        rect,
                        egui::Id::unique(("terminal_pty_content", session.id)),
                        egui::Sense::click_and_drag(),
                    );
                    if let Some(target_row) = session.scroll_to_row.take() {
                        let target_rect = Rect::from_min_size(
                            Pos2::new(rect.min.x, rect.min.y + target_row as f32 * row_height),
                            egui::Vec2::new(content_width, row_height),
                        );
                        ui.scroll_to_rect(target_rect, Some(egui::Align::Center));
                    }
                    let pointer_pressed =
                        response.hovered() && ctx.input(|input| input.pointer.any_pressed());
                    let clicked = response.clicked();
                    let modifiers = ctx.input(|input| input.modifiers);
                    let ctrl_held = modifiers.ctrl || modifiers.command;
                    let pointer_to_terminal = |pos: Pos2| TerminalPoint {
                        row: (((pos.y - rect.min.y) / row_height).floor() as isize)
                            .clamp(0, total_rows.saturating_sub(1) as isize)
                            as usize,
                        col: (((pos.x - rect.min.x) / cell_width).floor() as isize)
                            .clamp(0, cols.saturating_sub(1) as isize)
                            as usize,
                    };
                    if clicked || pointer_pressed {
                        pane_activated = true;
                    }
                    if clicked && ctrl_held {
                        if let Some(pos) = response.interact_pointer_pos() {
                            let point = pointer_to_terminal(pos);
                            if let Some((_, _, token)) = link_token_at(session, point.row, point.col)
                                && let Some(request) =
                                    resolve_link_token(&token, session.working_directory.as_deref())
                            {
                                session.pending_open = Some(request);
                            }
                        }
                        session.completion = None;
                    }
                    if response.drag_started() {
                        if let Some(pos) = response.interact_pointer_pos() {
                            let point = pointer_to_terminal(pos);
                            session.selection = Some(TerminalSelection {
                                anchor: point,
                                focus: point,
                            });
                            session.completion = None;
                        }
                    } else if response.dragged() {
                        if let Some(pos) = response.interact_pointer_pos() {
                            let point = pointer_to_terminal(pos);
                            if let Some(selection) = session.selection.as_mut() {
                                selection.focus = point;
                            } else {
                                session.selection = Some(TerminalSelection {
                                    anchor: point,
                                    focus: point,
                                });
                            }
                        }
                    }
                    if clicked || pointer_pressed || request_focus {
                        response.request_focus();
                        session.focus_pending = false;
                        if request_focus {
                            consumed = true;
                        }
                    }
                    ctx.memory_mut(|memory| {
                        memory.set_focus_lock_filter(
                            response.id,
                            egui::EventFilter {
                                tab: true,
                                horizontal_arrows: true,
                                vertical_arrows: true,
                                escape: true,
                            },
                        );
                    });
                    if clicked && !response.dragged() {
                        session.selection = None;
                        session.completion = None;
                    }
                    let focused =
                        response.has_focus() || request_focus || pointer_pressed || clicked;
                    focused_now = focused;

                    let clip = ui.clip_rect().intersect(rect);
                    let painter = ui.painter().with_clip_rect(clip);
                    painter.rect_filled(clip, 0.0, palette.bg);
                    if clip.is_positive() {
                        let first_row = (((clip.min.y - rect.min.y) / row_height).floor()
                            as isize)
                            .max(0) as usize;
                        let last_row = ((((clip.max.y - rect.min.y) / row_height).ceil()
                            as isize)
                            .max(0) as usize)
                            .min(total_rows);
                        for row_index in first_row..last_row {
                            let Some(cells) = session.emulator.row_at(row_index) else {
                                continue;
                            };
                            let y = rect.min.y + row_index as f32 * row_height;
                            let limit = cells.len().min(cols);
                            for col in 0..limit {
                                let cell = &cells[col];
                                if cell.is_continuation() {
                                    continue;
                                }
                                let (_, background) =
                                    emulator::resolved_cell_colors(cell.style, palette);
                                if background != Color32::TRANSPARENT {
                                    let width = cell.width.max(1) as f32;
                                    let x = rect.min.x + col as f32 * cell_width;
                                    painter.rect_filled(
                                        Rect::from_min_size(
                                            Pos2::new(x, y),
                                            egui::Vec2::new(cell_width * width, row_height),
                                        ),
                                        0.0,
                                        background,
                                    );
                                }
                            }
                            let highlight_start = session
                                .search_matches
                                .partition_point(|found| found.row < row_index);
                            for found in session.search_matches[highlight_start..]
                                .iter()
                                .take_while(|found| found.row == row_index)
                            {
                                let highlight = if session.search_current == Some(*found) {
                                    Color32::from_rgba_unmultiplied(
                                        palette.accent.r(),
                                        palette.accent.g(),
                                        palette.accent.b(),
                                        150,
                                    )
                                } else {
                                    Color32::from_rgba_unmultiplied(255, 205, 80, 80)
                                };
                                painter.rect_filled(
                                    Rect::from_min_max(
                                        Pos2::new(
                                            rect.min.x + found.start_col as f32 * cell_width,
                                            y,
                                        ),
                                        Pos2::new(
                                            rect.min.x + found.end_col as f32 * cell_width,
                                            y + row_height,
                                        ),
                                    ),
                                    0.0,
                                    highlight,
                                );
                            }
                            if let Some((selection_start, selection_end)) =
                                session.selected_columns(row_index)
                            {
                                painter.rect_filled(
                                    Rect::from_min_max(
                                        Pos2::new(
                                            rect.min.x + selection_start as f32 * cell_width,
                                            y,
                                        ),
                                        Pos2::new(
                                            rect.min.x + selection_end as f32 * cell_width,
                                            y + row_height,
                                        ),
                                    ),
                                    0.0,
                                    Color32::from_rgba_unmultiplied(
                                        palette.selection.r(),
                                        palette.selection.g(),
                                        palette.selection.b(),
                                        175,
                                    ),
                                );
                            }
                            let mut col = 0usize;
                            while col < limit {
                                let cell = &cells[col];
                                if cell.is_continuation() {
                                    col += 1;
                                    continue;
                                }
                                if cell.width != 1 {
                                    if !cell.ch.is_control() {
                                        let (foreground, _) =
                                            emulator::resolved_cell_colors(cell.style, palette);
                                        paint_terminal_text(
                                            &painter,
                                            Pos2::new(
                                                rect.min.x + col as f32 * cell_width,
                                                y,
                                            ),
                                            &cell.ch.to_string(),
                                            &font,
                                            foreground,
                                            cell.style.underline,
                                            cell.style.italic,
                                        );
                                    }
                                    col += 1;
                                    continue;
                                }
                                let (foreground, _) =
                                    emulator::resolved_cell_colors(cell.style, palette);
                                let style_key =
                                    (foreground, cell.style.underline, cell.style.italic);
                                let start_col = col;
                                let mut text = String::new();
                                while col < limit {
                                    let current = &cells[col];
                                    if current.is_continuation() {
                                        col += 1;
                                        continue;
                                    }
                                    if current.width != 1 {
                                        break;
                                    }
                                    let (current_foreground, _) =
                                        emulator::resolved_cell_colors(current.style, palette);
                                    if (
                                        current_foreground,
                                        current.style.underline,
                                        current.style.italic,
                                    ) != style_key
                                    {
                                        break;
                                    }
                                    text.push(if current.ch.is_control() {
                                        ' '
                                    } else {
                                        current.ch
                                    });
                                    col += 1;
                                }
                                paint_terminal_text(
                                    &painter,
                                    Pos2::new(rect.min.x + start_col as f32 * cell_width, y),
                                    &text,
                                    &font,
                                    style_key.0,
                                    style_key.1,
                                    style_key.2,
                                );
                            }
                        }
                        if response.hovered()
                            && ctrl_held
                            && let Some(pos) = ctx.pointer_hover_pos()
                        {
                            let point = pointer_to_terminal(pos);
                            if let Some((link_start, link_end, token)) =
                                link_token_at(session, point.row, point.col)
                                && resolve_link_token(&token, session.working_directory.as_deref())
                                    .is_some()
                            {
                                let y = rect.min.y
                                    + (point.row + 1) as f32 * row_height
                                    - 1.0;
                                painter.line_segment(
                                    [
                                        Pos2::new(
                                            rect.min.x + link_start as f32 * cell_width,
                                            y,
                                        ),
                                        Pos2::new(rect.min.x + link_end as f32 * cell_width, y),
                                    ],
                                    Stroke::new(1.5, palette.accent),
                                );
                                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                        }
                        if session.emulator.cursor_visible()
                            && let Some(cursor_row) = session.emulator.cursor_absolute_row()
                            && cursor_row >= first_row
                            && cursor_row < last_row
                            && let Some((_, cursor_col)) = session.emulator.cursor(0)
                        {
                            let cursor_rect = Rect::from_min_size(
                                Pos2::new(
                                    rect.min.x + cursor_col as f32 * cell_width,
                                    rect.min.y + cursor_row as f32 * row_height,
                                ),
                                egui::Vec2::new(cell_width, row_height),
                            );
                            if focused {
                                painter.rect_filled(
                                    cursor_rect,
                                    0.0,
                                    Color32::from_rgba_unmultiplied(
                                        palette.accent.r(),
                                        palette.accent.g(),
                                        palette.accent.b(),
                                        90,
                                    ),
                                );
                                painter.rect_stroke(
                                    cursor_rect.shrink(0.5),
                                    1.0,
                                    Stroke::new(1.5, palette.accent),
                                    egui::StrokeKind::Inside,
                                );
                            } else {
                                painter.rect_stroke(
                                    cursor_rect.shrink(0.5),
                                    1.0,
                                    Stroke::new(1.0, palette.muted),
                                    egui::StrokeKind::Inside,
                                );
                            }
                        }
                    }

                    if focused {
                        let mut input_bytes: Vec<u8> = Vec::new();
                        let mut copy_requested = false;
                        let application_cursor = session.emulator.application_cursor();
                        let bracketed_paste = session.emulator.bracketed_paste();
                        let alt_active = session.emulator.alt_active();
                        let events = ctx.input(|input| input.events.clone());
                        for event in &events {
                            match event {
                                egui::Event::Text(text) => {
                                    input_bytes.extend_from_slice(text.as_bytes());
                                    if !alt_active {
                                        session.input_text(text);
                                    }
                                }
                                egui::Event::Paste(text) => {
                                    let normalized =
                                        text.replace("\r\n", "\n").replace('\n', "\r");
                                    if bracketed_paste {
                                        input_bytes.extend_from_slice(b"\x1b[200~");
                                        input_bytes
                                            .extend_from_slice(normalized.as_bytes());
                                        input_bytes.extend_from_slice(b"\x1b[201~");
                                    } else {
                                        input_bytes
                                            .extend_from_slice(normalized.as_bytes());
                                    }
                                    if !alt_active {
                                        session.input_paste(text);
                                    }
                                }
                                egui::Event::Copy => {
                                    if let Some(text) = session.selected_text() {
                                        ctx.copy_text(text);
                                    } else {
                                        input_bytes.push(0x03);
                                        if !alt_active {
                                            session.reset_input_line();
                                        }
                                    }
                                }
                                egui::Event::Cut => {
                                    input_bytes.push(0x18);
                                }
                                egui::Event::Key {
                                    key,
                                    pressed: true,
                                    modifiers,
                                    ..
                                } => {
                                    if modifiers.ctrl && modifiers.shift && *key == Key::C {
                                        copy_requested = true;
                                        continue;
                                    }
                                    if modifiers.ctrl && modifiers.shift && *key == Key::V {
                                        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                                        continue;
                                    }
                                    if session.completion.is_some()
                                        && !modifiers.ctrl
                                        && !modifiers.alt
                                    {
                                        match key {
                                            Key::ArrowDown => {
                                                session.move_completion_selection(1);
                                                continue;
                                            }
                                            Key::ArrowUp => {
                                                session.move_completion_selection(-1);
                                                continue;
                                            }
                                            Key::Tab if !modifiers.shift => {
                                                if session.complete_on_tab() {
                                                    continue;
                                                }
                                            }
                                            Key::Escape => {
                                                session.completion = None;
                                                continue;
                                            }
                                            _ => {}
                                        }
                                    }
                                    if *key == Key::Tab
                                        && !modifiers.ctrl
                                        && !modifiers.alt
                                        && !modifiers.shift
                                    {
                                        if !alt_active && session.complete_on_tab() {
                                            continue;
                                        }
                                    }
                                    if !alt_active {
                                        match key {
                                            Key::Backspace => session.input_backspace(),
                                            Key::Delete => session.input_delete(),
                                            Key::ArrowLeft
                                                if !modifiers.ctrl && !modifiers.alt =>
                                            {
                                                session.input_left()
                                            }
                                            Key::ArrowRight
                                                if !modifiers.ctrl && !modifiers.alt =>
                                            {
                                                session.input_right()
                                            }
                                            Key::Home if !modifiers.ctrl && !modifiers.alt => {
                                                session.input_home()
                                            }
                                            Key::End if !modifiers.ctrl && !modifiers.alt => {
                                                session.input_end()
                                            }
                                            Key::ArrowUp | Key::ArrowDown
                                                if !modifiers.ctrl && !modifiers.alt =>
                                            {
                                                session.reset_input_line()
                                            }
                                            Key::Enter => session.input_execute(),
                                            _ => {}
                                        }
                                        if modifiers.ctrl
                                            && !modifiers.alt
                                            && !modifiers.shift
                                            && *key == Key::C
                                        {
                                            session.reset_input_line();
                                        }
                                    }
                                    if let Some(bytes) = encode_terminal_key(
                                        *key,
                                        *modifiers,
                                        application_cursor,
                                    ) {
                                        input_bytes.extend_from_slice(&bytes);
                                    }
                                }
                                _ => {}
                            }
                        }
                        if !input_bytes.is_empty() {
                            session.send_input(&input_bytes);
                        }
                        if copy_requested {
                            let text = session
                                .selected_text()
                                .unwrap_or_else(|| session.emulator.plain_text());
                            ctx.copy_text(text);
                        }
                        ctx.input_mut(|input| {
                            input.events.retain(|event| {
                                !matches!(
                                    event,
                                    egui::Event::Text(_)
                                        | egui::Event::Paste(_)
                                        | egui::Event::Copy
                                        | egui::Event::Cut
                                        | egui::Event::Key { .. }
                                )
                            });
                        });
                    }

                    if session.completion.is_some()
                        && session.emulator.cursor_visible()
                        && let Some(cursor_row) = session.emulator.cursor_absolute_row()
                        && let Some((_, cursor_col)) = session.emulator.cursor(0)
                    {
                        let cursor_x = rect.min.x + cursor_col as f32 * cell_width;
                        let cursor_y = rect.min.y + cursor_row as f32 * row_height;
                        let visible = cursor_y >= clip.min.y - row_height
                            && cursor_y <= clip.max.y + row_height;
                        completion_anchor = Some(if visible {
                            Pos2::new(cursor_x, cursor_y + row_height)
                        } else {
                            Pos2::new(rect.min.x, clip.bottom())
                        });
                    }

                    let has_selection = session
                        .selection
                        .is_some_and(|selection| selection.anchor != selection.focus);
                    let mut menu_copy = false;
                    let mut menu_copy_all = false;
                    let mut menu_paste = false;
                    let mut menu_select_all = false;
                    let mut menu_clear = false;
                    response.context_menu(|ui| {
                        if ui
                            .add_enabled(has_selection, egui::Button::new("Copy"))
                            .clicked()
                        {
                            menu_copy = true;
                            ui.close();
                        }
                        if ui.button("Copy All").clicked() {
                            menu_copy_all = true;
                            ui.close();
                        }
                        if ui.button("Paste").clicked() {
                            menu_paste = true;
                            ui.close();
                        }
                        if ui.button("Select All").clicked() {
                            menu_select_all = true;
                            ui.close();
                        }
                        ui.separator();
                        if ui.button("Clear").clicked() {
                            menu_clear = true;
                            ui.close();
                        }
                    });
                    if menu_copy {
                        if let Some(text) = session.selected_text() {
                            ctx.copy_text(text);
                        }
                        session.focus_pending = true;
                        focused_now = true;
                    }
                    if menu_copy_all {
                        ctx.copy_text(session.emulator.plain_text());
                        session.focus_pending = true;
                        focused_now = true;
                    }
                    if menu_paste {
                        session.completion = None;
                        session.focus_pending = true;
                        focused_now = true;
                        response.request_focus();
                        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                    }
                    if menu_select_all {
                        session.completion = None;
                        session.selection = Some(TerminalSelection {
                            anchor: TerminalPoint { row: 0, col: 0 },
                            focus: TerminalPoint {
                                row: total_rows.saturating_sub(1),
                                col: cols.saturating_sub(1),
                            },
                        });
                        session.focus_pending = true;
                        focused_now = true;
                    }
                    if menu_clear {
                        session.emulator.clear();
                        session.selection = None;
                        session.completion = None;
                        session.invalidate_search();
                        session.focus_pending = true;
                        focused_now = true;
                    }
                });

            if let Some(anchor) = completion_anchor
                && let Some(completion) = session.completion.as_ref()
            {
                let candidates: Vec<(String, bool)> = completion
                    .candidates
                    .iter()
                    .map(|candidate| (candidate.label.clone(), candidate.is_dir))
                    .collect();
                let selected = completion.selected.min(candidates.len().saturating_sub(1));
                if !candidates.is_empty() {
                    let screen = ctx.content_rect();
                    let width = 340.0_f32.min((screen.width() - 16.0).max(160.0));
                    let height = 220.0_f32.min((screen.height() - 16.0).max(80.0));
                    let x = anchor.x.clamp(
                        screen.left() + 8.0,
                        (screen.right() - width - 8.0).max(screen.left() + 8.0),
                    );
                    let y = anchor.y.clamp(
                        screen.top() + 8.0,
                        (screen.bottom() - height - 8.0).max(screen.top() + 8.0),
                    );
                    let mut clicked_candidate = None;
                    egui::Area::new(egui::Id::unique(("terminal-completion", session.id)))
                        .order(egui::Order::Foreground)
                        .fixed_pos(Pos2::new(x, y))
                        .show(ctx, |ui| {
                            egui::Frame::popup(ui.style()).show(ui, |ui| {
                                ui.set_width(width - 16.0);
                                ui.label(
                                    RichText::new("Path completion")
                                        .small()
                                        .strong()
                                        .color(palette.accent),
                                );
                                ui.separator();
                                egui::ScrollArea::vertical()
                                    .id_salt(("terminal-completion-list", session.id))
                                    .max_height(170.0)
                                    .show(ui, |ui| {
                                        for (index, (label, is_dir)) in
                                            candidates.iter().enumerate()
                                        {
                                            let text = if *is_dir {
                                                format!("▸ {label}")
                                            } else {
                                                format!("· {label}")
                                            };
                                            let item = ui.add(
                                                egui::Button::selectable(index == selected, text)
                                                    .sense(egui::Sense::CLICK),
                                            );
                                            if index == selected {
                                                ui.scroll_to_rect(
                                                    item.rect,
                                                    Some(egui::Align::Center),
                                                );
                                            }
                                            if item.clicked() {
                                                clicked_candidate = Some(index);
                                            }
                                        }
                                    });
                            });
                        });
                    if let Some(index) = clicked_candidate {
                        session.accept_completion_at(index);
                        session.focus_pending = true;
                        focused_now = true;
                    }
                }
            }

            if focused_now {
                *input_focused = true;
                terminal_focused = true;
            }
            if consumed {
                *consumed_focus = true;
            }
            let content_fits =
                scroll_output.content_size.y <= scroll_output.inner_rect.height() + 0.5;
            let at_bottom = content_fits
                || scroll_output.state.clamped_offset().y + scroll_output.inner_rect.height()
                    >= scroll_output.content_size.y - row_height;
            session.follow = at_bottom;
        });
    if terminal_focused {
        let outer = frame_output.response.rect;
        let card_rect = Rect::from_min_max(
            Pos2::new(outer.left() + 11.0, outer.top() + 5.0),
            Pos2::new(outer.right() - 11.0, outer.bottom() - 11.0),
        );
        ui.painter().rect_stroke(
            card_rect,
            egui::CornerRadius::same(10),
            Stroke::new(1.0, terminal_alpha(palette.accent, 115)),
            egui::StrokeKind::Inside,
        );
    }
    pane_activated
}

fn paint_terminal_text(
    painter: &egui::Painter,
    pos: Pos2,
    text: &str,
    font: &egui::FontId,
    foreground: Color32,
    underline: bool,
    italic: bool,
) {
    if text.is_empty() || text.trim().is_empty() {
        return;
    }
    let mut job = LayoutJob::default();
    job.append(
        text,
        0.0,
        egui::TextFormat {
            font_id: font.clone(),
            color: foreground,
            italics: italic,
            underline: if underline {
                Stroke::new(1.0, foreground)
            } else {
                Stroke::NONE
            },
            ..Default::default()
        },
    );
    let galley = painter.layout_job(job);
    painter.galley(pos, galley, foreground);
}

fn encode_terminal_key(
    key: Key,
    modifiers: egui::Modifiers,
    application_cursor: bool,
) -> Option<Vec<u8>> {
    let cursor_code = |final_byte: u8| {
        let mut bytes = if application_cursor {
            b"\x1bO".to_vec()
        } else {
            b"\x1b[".to_vec()
        };
        bytes.push(final_byte);
        bytes
    };
    match key {
        Key::Enter => return Some(vec![b'\r']),
        Key::Backspace => return Some(vec![0x7f]),
        Key::Tab => return Some(vec![b'\t']),
        Key::Escape => return Some(vec![0x1b]),
        Key::ArrowUp => return Some(cursor_code(b'A')),
        Key::ArrowDown => return Some(cursor_code(b'B')),
        Key::ArrowRight => return Some(cursor_code(b'C')),
        Key::ArrowLeft => return Some(cursor_code(b'D')),
        Key::Home => return Some(cursor_code(b'H')),
        Key::End => return Some(cursor_code(b'F')),
        Key::PageUp => return Some(b"\x1b[5~".to_vec()),
        Key::PageDown => return Some(b"\x1b[6~".to_vec()),
        Key::Insert => return Some(b"\x1b[2~".to_vec()),
        Key::Delete => return Some(b"\x1b[3~".to_vec()),
        Key::F1 => {
            return Some(if application_cursor {
                b"\x1bOP".to_vec()
            } else {
                b"\x1b[11~".to_vec()
            });
        }
        Key::F2 => {
            return Some(if application_cursor {
                b"\x1bOQ".to_vec()
            } else {
                b"\x1b[12~".to_vec()
            });
        }
        Key::F3 => {
            return Some(if application_cursor {
                b"\x1bOR".to_vec()
            } else {
                b"\x1b[13~".to_vec()
            });
        }
        Key::F4 => {
            return Some(if application_cursor {
                b"\x1bOS".to_vec()
            } else {
                b"\x1b[14~".to_vec()
            });
        }
        Key::F5 => return Some(b"\x1b[15~".to_vec()),
        Key::F6 => return Some(b"\x1b[17~".to_vec()),
        Key::F7 => return Some(b"\x1b[18~".to_vec()),
        Key::F8 => return Some(b"\x1b[19~".to_vec()),
        Key::F9 => return Some(b"\x1b[20~".to_vec()),
        Key::F10 => return Some(b"\x1b[21~".to_vec()),
        Key::F11 => return Some(b"\x1b[23~".to_vec()),
        Key::F12 => return Some(b"\x1b[24~".to_vec()),
        _ => {}
    }
    if modifiers.ctrl && !modifiers.alt {
        if modifiers.shift && key == Key::C {
            return None;
        }
        if let Some(byte) = ctrl_key_byte(key) {
            return Some(vec![byte]);
        }
    }
    None
}

fn ctrl_key_byte(key: Key) -> Option<u8> {
    if key == Key::Space {
        return Some(0);
    }
    let name = format!("{key:?}");
    let bytes = name.as_bytes();
    if bytes.len() == 1 && bytes[0].is_ascii_uppercase() {
        return Some(bytes[0] - b'A' + 1);
    }
    match key {
        Key::Num2 => Some(0),
        Key::Num3 => Some(0x1b),
        Key::Num4 => Some(0x1c),
        Key::Num5 => Some(0x1d),
        Key::Num6 => Some(0x1e),
        Key::Num7 => Some(0x1f),
        Key::Num8 => Some(0x7f),
        _ => None,
    }
}

pub(crate) fn create_process_job(child: &Child) -> io::Result<OwnedHandle> {
    create_process_job_handle(child.as_raw_handle())
}

pub(crate) fn create_process_job_handle(process: HANDLE) -> io::Result<OwnedHandle> {
    // The job owns only the shell process and its descendants.
    unsafe {
        let raw = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = OwnedHandle::from_raw_handle(raw);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        if AssignProcessToJobObject(job.as_raw_handle(), process) == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }
}

fn decode_utf8_chunk(pending: &mut Vec<u8>, bytes: &[u8]) -> String {
    pending.extend_from_slice(bytes);
    let mut output = String::new();
    loop {
        match std::str::from_utf8(pending) {
            Ok(text) => {
                output.push_str(text);
                pending.clear();
                break;
            }
            Err(error) => {
                let valid_end = error.valid_up_to();
                if valid_end > 0 {
                    output.push_str(std::str::from_utf8(&pending[..valid_end]).unwrap_or_default());
                }
                match error.error_len() {
                    Some(invalid) => {
                        output.push(char::REPLACEMENT_CHARACTER);
                        pending.drain(..valid_end + invalid);
                    }
                    None => {
                        if valid_end > 0 {
                            pending.drain(..valid_end);
                        }
                        break;
                    }
                }
            }
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{thread, time::Instant};

    #[test]
    fn completion_token_and_candidates_match_paths_case_insensitively() {
        let root = std::env::temp_dir().join(format!(
            "nova-terminal-completion-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(root.join("Alpha")).unwrap();
        std::fs::create_dir_all(root.join("My Folder")).unwrap();
        std::fs::write(root.join("alpha-file.txt"), "x").unwrap();

        let line: Vec<char> = "cd al".chars().collect();
        let token = current_completion_token(&line, line.len()).unwrap();
        assert_eq!(token.value, "al");
        assert!(token.has_previous_token);
        let candidates = path_completion_candidates(&token, Some(&root)).unwrap();
        let labels: Vec<&str> = candidates
            .iter()
            .map(|candidate| candidate.label.as_str())
            .collect();
        assert_eq!(labels, vec!["Alpha\\", "alpha-file.txt"]);
        assert!(candidates[0].is_dir);
        assert_eq!(candidates[0].replacement, "Alpha\\");
        assert_eq!(candidates[1].replacement, "alpha-file.txt");

        let quoted: Vec<char> = "cd \"my f".chars().collect();
        let quoted_token = current_completion_token(&quoted, quoted.len()).unwrap();
        assert_eq!(quoted_token.value, "my f");
        assert_eq!(quoted_token.quote, Some('"'));
        assert!(quoted_token.quote_open);
        let quoted_candidates = path_completion_candidates(&quoted_token, Some(&root)).unwrap();
        assert_eq!(quoted_candidates.len(), 1);
        assert_eq!(quoted_candidates[0].replacement, "\"My Folder\\");

        let first: Vec<char> = "al".chars().collect();
        let first_token = current_completion_token(&first, first.len()).unwrap();
        assert!(!first_token.has_previous_token);
        assert!(!is_path_completion_context(
            &first_token.value,
            first_token.has_previous_token
        ));
        let dot: Vec<char> = ".\\al".chars().collect();
        let dot_token = current_completion_token(&dot, dot.len()).unwrap();
        assert!(is_path_completion_context(
            &dot_token.value,
            dot_token.has_previous_token
        ));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn completion_directory_matching_uses_cwd_and_supports_quotes() {
        let root = std::env::temp_dir().join(format!(
            "nova-terminal-cwd-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let subdir = root.join("sub dir");
        std::fs::create_dir_all(&subdir).unwrap();
        std::fs::write(subdir.join("report.txt"), "x").unwrap();
        let canonical_root = std::fs::canonicalize(&root).unwrap();
        let canonical_subdir = std::fs::canonicalize(&subdir).unwrap();

        assert_eq!(
            command_changes_directory("cd \"sub dir\"", Some(&canonical_root)),
            Some(canonical_subdir.clone())
        );
        assert_eq!(
            command_changes_directory(
                &format!("Set-Location -LiteralPath '{}'", canonical_subdir.display()),
                None
            ),
            Some(canonical_subdir.clone())
        );
        assert_eq!(
            command_changes_directory("cd ..", Some(&canonical_subdir)),
            Some(canonical_root.clone())
        );
        assert_eq!(
            command_changes_directory("cd $env:TEMP", Some(&canonical_root)),
            None
        );
        let line: Vec<char> = "cd s".chars().collect();
        let token = current_completion_token(&line, line.len()).unwrap();
        let candidates = path_completion_candidates(&token, Some(&canonical_root)).unwrap();
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].replacement, "'sub dir\\");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn terminal_panel_top_border_can_be_dragged_to_resize() {
        let mut terminal = Terminal::default();
        terminal.open = true;
        let ctx = egui::Context::default();
        let palette = crate::app::palette_for(crate::settings::ThemeChoice::Dark);
        let frame = |terminal: &mut Terminal| {
            let mut rect = egui::Rect::NOTHING;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(720.0, 480.0),
                    )),
                    ..Default::default()
                },
                |ui| rect = terminal.show_panel(ui, &ctx, &palette).rect,
            );
            output.textures_delta.clear();
            rect
        };
        let initial = frame(&mut terminal);
        let stable = frame(&mut terminal);
        assert!(initial.height() >= 150.0);
        assert!(stable.height() >= 150.0);
        assert!((stable.height() - initial.height()).abs() <= 200.0);
    }

    #[test]
    fn utf8_helper_handles_split_chunks() {
        let mut pending = Vec::new();
        let bytes = "世界 ok".as_bytes();
        let first = decode_utf8_chunk(&mut pending, &bytes[..2]);
        assert!(first.is_empty());
        let second = decode_utf8_chunk(&mut pending, &bytes[2..5]);
        let rest = decode_utf8_chunk(&mut pending, &bytes[5..]);
        assert_eq!(format!("{first}{second}{rest}"), "世界 ok");
    }

    #[test]
    fn project_session_starts_in_requested_directory_without_changing_existing_session() {
        let directory = std::env::temp_dir();
        let expected = std::fs::canonicalize(&directory).unwrap();
        let mut terminal = Terminal::default();
        terminal.open = true;
        terminal.create_pty_session();
        let first = terminal.active_session.unwrap();
        terminal
            .run_in_new_session(&directory, "Write-Output ('project-dir-' + (Get-Location).Path)")
            .unwrap();
        assert!(terminal.open);
        assert_ne!(terminal.active_session, Some(first));
        let session = terminal.pty_sessions.last_mut().unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        let displayed = expected
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
            .to_string();
        let needle_dir = displayed.to_lowercase();
        let mut output = String::new();
        while Instant::now() < deadline {
            session.poll_results();
            output = session.emulator.plain_text();
            let lower = output.to_lowercase();
            if lower.contains("project-dir-") && lower.contains(&needle_dir) {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let lower = output.to_lowercase();
        assert!(
            lower.contains("project-dir-") && lower.contains(&needle_dir),
            "project command did not run in {}: {output}",
            directory.display()
        );
        assert_eq!(terminal.pty_sessions.len(), 2);
    }

    #[test]
    fn interactive_pty_session_runs_commands_resizes_exits_and_restarts() {
        let mut session = PtySession::new(1, Some(std::env::temp_dir()), &TerminalConfig::default());
        let wait_for = |session: &mut PtySession, needle: &str, timeout: Duration| {
            let deadline = Instant::now() + timeout;
            let mut last = String::new();
            while Instant::now() < deadline {
                session.poll_results();
                last = session.emulator.plain_text();
                if last.contains(needle) {
                    return last;
                }
                thread::sleep(Duration::from_millis(20));
            }
            panic!("PTY output did not contain {needle:?}: {last}");
        };

        session.send_input(b"Write-Output ('pty-' + 'ready')\r");
        let output = wait_for(&mut session, "pty-ready", Duration::from_secs(20));
        assert!(session.alive, "shell exited early: {output}");

        session.resize(100, 20);
        assert_eq!(session.emulator.cols(), 100);
        assert_eq!(session.emulator.rows(), 20);
        session.send_input(b"Write-Output ('after-' + 'resize')\r");
        wait_for(&mut session, "after-resize", Duration::from_secs(10));

        session.send_input(b"exit\r");
        let deadline = Instant::now() + Duration::from_secs(10);
        while session.alive && Instant::now() < deadline {
            session.poll_results();
            thread::sleep(Duration::from_millis(20));
        }
        assert!(!session.alive, "shell did not exit");

        session.restart();
        assert!(session.alive);
        session.send_input(b"Write-Output ('restart-' + 'ok')\r");
        wait_for(&mut session, "restart-ok", Duration::from_secs(20));
    }

    #[test]
    fn link_tokens_parse_urls_and_file_locations() {
        assert_eq!(
            resolve_link_token("https://example.com/docs?q=1", None),
            Some(TerminalOpenRequest::Url(
                "https://example.com/docs?q=1".to_owned()
            ))
        );
        let (base, line, col) = split_line_col(r"C:\work\main.rs:12:5");
        assert_eq!(base, r"C:\work\main.rs");
        assert_eq!((line, col), (Some(12), Some(5)));
        let (base, line, col) = split_line_col(r"C:\work\main.rs");
        assert_eq!(base, r"C:\work\main.rs");
        assert_eq!((line, col), (None, None));
        let (base, line, _) = split_line_col("src/main.rs:8");
        assert_eq!(base, "src/main.rs");
        assert_eq!(line, Some(8));
        assert_eq!(
            split_line_col("http://localhost:3000"),
            ("http://localhost:3000", None, None)
        );
    }

    #[test]
    fn relative_link_tokens_resolve_against_session_directory() {
        let directory = std::env::temp_dir().join(format!(
            "nova-terminal-link-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let file = directory.join("sample.rs");
        std::fs::write(&file, "fn main() {}\n").unwrap();
        let resolved = resolve_link_token("sample.rs:3:2", Some(&directory));
        match resolved {
            Some(TerminalOpenRequest::File { path, line, col }) => {
                assert_eq!(
                    path,
                    normalize_terminal_path(std::fs::canonicalize(&file).unwrap())
                );
                assert_eq!((line, col), (Some(3), Some(2)));
            }
            other => panic!("unexpected link resolution: {other:?}"),
        }
        assert_eq!(
            resolve_link_token("missing.rs:3", Some(&directory)),
            None
        );
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(directory).unwrap();
    }

    #[test]
    fn shell_profiles_choose_command_lines() {
        assert_eq!(
            TerminalConfig::default().command_line(),
            "powershell.exe -NoLogo"
        );
        let pwsh = TerminalConfig {
            shell: TerminalShell::Pwsh,
            custom_command: String::new(),
        };
        assert_eq!(pwsh.command_line(), "pwsh.exe -NoLogo");
        let cmd = TerminalConfig {
            shell: TerminalShell::Cmd,
            custom_command: String::new(),
        };
        assert_eq!(cmd.command_line(), "cmd.exe");
        let custom = TerminalConfig {
            shell: TerminalShell::Custom,
            custom_command: "nu.exe --login".to_owned(),
        };
        assert_eq!(custom.command_line(), "nu.exe --login");
        assert_eq!(
            shell_display_name(TerminalShell::Custom, &custom.custom_command),
            "nu"
        );
        assert!(terminal_paths_equal(
            Path::new(r"C:\Work\Project"),
            Path::new(r"c:\work\project")
        ));
    }

    fn test_session(id: u64) -> PtySession {
        let (sender, _requests) = std::sync::mpsc::channel();
        let (_events, receiver) = std::sync::mpsc::channel();
        PtySession {
            id,
            title: format!("test {id}"),
            shell: TerminalShell::PowerShell,
            custom_shell: String::new(),
            shell_label: "test".into(),
            pending_open: None,
            working_directory: None,
            emulator: emulator::TerminalEmulator::new(100, 30),
            pending_utf8: Vec::new(),
            sender,
            receiver,
            alive: false,
            received_output: false,
            follow: true,
            focus_pending: false,
            selection: None,
            input_chars: Vec::new(),
            input_cursor: 0,
            completion: None,
            search_matches: Vec::new(),
            search_cache_key: None,
            search_dirty: true,
            search_computed_at: None,
            search_current: None,
            scroll_to_row: None,
        }
    }

    #[test]
    fn queued_output_flushes_when_terminal_opens_and_live_output_feeds_active_session() {
        let mut terminal = Terminal::default();
        terminal.emit_output("\r\n\x1b[91m[LSP] error\x1b[0m\r\n");
        assert!(terminal.pending_output_for_test().contains("[LSP] error"));
        terminal.open = true;
        terminal.pty_sessions.push(test_session(1));
        terminal.active_session = Some(1);
        terminal.flush_pending_output();
        assert!(terminal.pending_output_for_test().is_empty());
        assert!(
            terminal.pty_sessions[0]
                .emulator
                .plain_text()
                .contains("[LSP] error")
        );

        terminal.emit_output("live diagnostic");
        assert!(
            terminal.pty_sessions[0]
                .emulator
                .plain_text()
                .contains("live diagnostic")
        );
    }

    #[test]
    fn queued_output_waits_for_new_session_to_receive_initial_shell_output() {
        let mut terminal = Terminal::default();
        let mut session = test_session(1);
        session.alive = true;
        terminal.open = true;
        terminal.pty_sessions.push(session);
        terminal.active_session = Some(1);
        terminal.emit_output("before shell output");
        terminal.flush_pending_output();
        assert!(terminal.pending_output_for_test().contains("before shell output"));
        assert!(
            !terminal.pty_sessions[0]
                .emulator
                .plain_text()
                .contains("before shell output")
        );
        terminal.emit_output("still queued");
        assert!(terminal.pending_output_for_test().contains("still queued"));
        let before_ready = terminal.pty_sessions[0].emulator.plain_text();
        assert!(!before_ready.contains("before shell output"), "{before_ready:?}");
        assert!(!before_ready.contains("still queued"), "{before_ready:?}");

        terminal.pty_sessions[0].received_output = true;
        terminal.flush_pending_output();
        assert!(terminal.pending_output_for_test().is_empty());
        let text = terminal.pty_sessions[0].emulator.plain_text();
        assert!(text.contains("before shell output"));
        assert!(text.contains("still queued"));
    }

    #[test]
    fn terminal_arrow_keys_stay_focused_and_move_completion_selection() {
        let mut terminal = Terminal::default();
        terminal.open = true;
        let mut session = test_session(1);
        session.focus_pending = true;
        session.completion = Some(CompletionState {
            start: 0,
            end: 0,
            candidates: vec![
                PathCandidate {
                    label: "first".into(),
                    replacement: "first".into(),
                    is_dir: false,
                },
                PathCandidate {
                    label: "second".into(),
                    replacement: "second".into(),
                    is_dir: false,
                },
            ],
            selected: 0,
        });
        terminal.pty_sessions.push(session);
        terminal.active_session = Some(1);
        let ctx = egui::Context::default();
        let palette = crate::app::palette_for(crate::settings::ThemeChoice::Dark);
        let frame = |terminal: &mut Terminal, events: Vec<egui::Event>| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900.0, 600.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let _ = ui.button("focusable decoy");
                    terminal.show(ui, &ctx, &palette);
                },
            );
            output.textures_delta.clear();
        };

        frame(&mut terminal, Vec::new());
        let terminal_focus = ctx.memory(|memory| memory.focused()).expect("terminal focus");
        frame(&mut terminal, Vec::new());
        frame(
            &mut terminal,
            vec![egui::Event::Key {
                key: Key::ArrowDown,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(ctx.memory(|memory| memory.focused()), Some(terminal_focus));
        assert_eq!(
            terminal.pty_sessions[0]
                .completion
                .as_ref()
                .expect("completion open")
                .selected,
            1
        );
    }

    #[test]
    fn link_token_at_handles_quoted_paths_with_spaces() {
        let directory = std::env::temp_dir().join(format!(
            "nova-terminal-quoted-link-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let file = directory.join("my file.txt");
        std::fs::write(&file, "x").unwrap();
        let mut session = PtySession::new(
            1,
            Some(directory.clone()),
            &TerminalConfig::default(),
        );
        session
            .emulator
            .feed(&format!("\"{}\" ok\r\n", file.display()));
        let row = 0;
        let col = 3;
        let (_, _, token) = link_token_at(&session, row, col).expect("quoted token");
        assert_eq!(token, file.display().to_string());
        assert!(matches!(
            resolve_link_token(&token, Some(&directory)),
            Some(TerminalOpenRequest::File { .. })
        ));
        drop(session);
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(directory).unwrap();
    }

    #[test]
    fn terminal_search_spans_visible_split_panes_and_clears_hidden_sessions() {
        let mut first = test_session(1);
        first.emulator.feed("alpha one\r\nalpha two\r\n");
        let mut second = test_session(2);
        second.emulator.feed("alpha three\r\n");
        let first_matches = first.emulator.find_matches("alpha", false);
        let second_matches = second.emulator.find_matches("alpha", false);
        assert_eq!(first_matches.len(), 2);
        assert_eq!(second_matches.len(), 1);
        let mut terminal = Terminal::default();
        terminal.open = true;
        terminal.pty_sessions.push(first);
        terminal.pty_sessions.push(second);
        terminal.active_session = Some(1);
        terminal.split = true;
        terminal.split_session = Some(2);
        terminal.search_open = true;
        terminal.search_query = "alpha".to_owned();

        terminal.sync_search_matches();
        assert_eq!(terminal.search_total, 3);
        assert_eq!(terminal.pty_sessions[0].search_matches, first_matches);
        assert_eq!(terminal.pty_sessions[1].search_matches, second_matches);

        terminal.assign_search_current();
        assert_eq!(
            terminal.pty_sessions[0].search_current,
            Some(first_matches[0])
        );
        assert_eq!(
            terminal.pty_sessions[0].scroll_to_row,
            Some(first_matches[0].row)
        );
        assert!(!terminal.pty_sessions[0].follow);
        assert!(terminal.pty_sessions[1].search_current.is_none());

        terminal.search_index = 1;
        terminal.search_needs_scroll = true;
        terminal.sync_search_matches();
        terminal.assign_search_current();
        assert_eq!(
            terminal.pty_sessions[0].search_current,
            Some(first_matches[1])
        );
        assert_eq!(
            terminal.pty_sessions[0].scroll_to_row,
            Some(first_matches[1].row)
        );

        terminal.search_index = 2;
        terminal.search_needs_scroll = true;
        terminal.sync_search_matches();
        terminal.assign_search_current();
        assert!(terminal.pty_sessions[0].search_current.is_none());
        assert_eq!(
            terminal.pty_sessions[1].search_current,
            Some(second_matches[0])
        );
        assert_eq!(
            terminal.pty_sessions[1].scroll_to_row,
            Some(second_matches[0].row)
        );

        terminal.search_index = 3;
        terminal.sync_search_matches();
        assert_eq!(terminal.search_index, 0);
        assert!(terminal.search_needs_scroll);

        terminal.split = false;
        terminal.sync_search_matches();
        assert_eq!(terminal.search_total, 2);
        assert_eq!(terminal.pty_sessions[0].search_matches, first_matches);
        assert!(terminal.pty_sessions[1].search_matches.is_empty());
        assert!(terminal.pty_sessions[1].search_cache_key.is_none());
        assert!(terminal.pty_sessions[1].search_computed_at.is_none());
        assert!(terminal.pty_sessions[1].search_current.is_none());

        terminal.search_query = "two".to_owned();
        terminal.search_index = 1;
        terminal.sync_search_matches();
        assert_eq!(terminal.search_index, 0);
        assert_eq!(terminal.search_total, 1);
        assert_eq!(terminal.pty_sessions[0].search_matches.len(), 1);

        terminal.close_search();
        assert!(!terminal.search_open);
        assert_eq!(terminal.search_total, 0);
        assert!(terminal.pty_sessions[0].search_matches.is_empty());
        assert!(terminal.pty_sessions[0].search_cache_key.is_none());
        assert!(terminal.pty_sessions[0].search_computed_at.is_none());
        assert!(terminal.pty_sessions[0].search_current.is_none());
    }

    #[test]
    fn terminal_search_text_edit_takes_focus_and_updates_query() {
        let mut terminal = Terminal::default();
        terminal.search_open = true;
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, egui::Vec2::new(800.0, 200.0));
        let palette = crate::app::palette_for(crate::settings::ThemeChoice::Dark);
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    terminal.show_search_bar(ui, &palette);
                });
            },
        );
        output.textures_delta.clear();
        let pos = Pos2::new(110.0, 20.0);
        for pressed in [true, false] {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events: vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::default(),
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        terminal.show_search_bar(ui, &palette);
                    });
                },
            );
            output.textures_delta.clear();
        }
        assert!(
            ctx.memory(|memory| memory.focused().is_some()),
            "clicking terminal search input did not focus it"
        );
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![egui::Event::Text("token".into())],
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    terminal.show_search_bar(ui, &palette);
                });
            },
        );
        output.textures_delta.clear();
        assert_eq!(terminal.search_query, "token");
        assert!(terminal.search_focused);

        terminal.active_session = Some(1);
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![egui::Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    terminal.show_search_bar(ui, &palette);
                });
            },
        );
        output.textures_delta.clear();
        assert!(!terminal.search_open, "Escape should close terminal search");
        assert!(!terminal.search_focused);
        assert!(terminal.focus_pending);
    }

    #[test]
    fn terminal_search_escape_returns_focus_to_active_pane() {
        let mut terminal = Terminal::default();
        terminal.open = true;
        terminal.pty_sessions = vec![test_session(1), test_session(2)];
        terminal.active_session = Some(2);
        terminal.split_session = Some(1);
        terminal.split = true;
        terminal.search_open = true;
        terminal.search_focus_requested = true;
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, egui::Vec2::new(1000.0, 700.0));
        let palette = crate::app::palette_for(crate::settings::ThemeChoice::Dark);
        let frame = |terminal: &mut Terminal, events: Vec<egui::Event>| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| {
                    terminal.show_panel(ui, &ctx, &palette);
                },
            );
            output.textures_delta.clear();
        };
        frame(&mut terminal, Vec::new());
        frame(&mut terminal, vec![egui::Event::Text("token".into())]);
        assert_eq!(terminal.search_query, "token");
        assert!(terminal.search_focused);
        let search_focus = ctx.memory(|memory| memory.focused()).expect("search focus");
        frame(
            &mut terminal,
            vec![egui::Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(!terminal.search_open, "Escape should close terminal search");
        assert!(terminal.input_focused, "terminal input should be focused after Escape");
        let pane_focus = ctx.memory(|memory| memory.focused());
        assert!(pane_focus.is_some());
        assert_ne!(pane_focus, Some(search_focus));
        frame(&mut terminal, Vec::new());
        frame(&mut terminal, vec![egui::Event::Text("after".into())]);
        assert!(terminal.input_focused);
        assert_eq!(ctx.memory(|memory| memory.focused()), pane_focus);
    }

    #[test]
    fn terminal_search_throttles_live_output_and_recomputes_when_dirty() {
        let mut session = test_session(7);
        session.alive = true;
        session.emulator.feed("needle first\r\n");
        session.refresh_search("needle", false);
        assert_eq!(session.search_matches.len(), 1);
        assert!(!session.search_dirty);
        assert!(session.search_computed_at.is_some());

        session.emulator.feed("needle second\r\n");
        session.search_dirty = true;
        session.refresh_search("needle", false);
        assert_eq!(
            session.search_matches.len(),
            1,
            "throttled refresh keeps the previous matches briefly"
        );
        assert!(
            session.search_dirty,
            "dirty search stays queued until the throttle window passes"
        );

        session.search_computed_at = Some(Instant::now() - Duration::from_millis(250));
        session.refresh_search("needle", false);
        assert_eq!(session.search_matches.len(), 2);
        assert!(!session.search_dirty);
        let refreshed_at = session.search_computed_at;

        session.refresh_search("needle", false);
        assert_eq!(session.search_matches.len(), 2);
        assert_eq!(session.search_computed_at, refreshed_at);

        session.resize(80, 20);
        assert!(session.search_dirty);
        assert!(session.search_matches.is_empty());
        assert!(session.search_computed_at.is_none());
        session.refresh_search("needle", false);
        assert_eq!(session.search_matches.len(), 2);
    }
}
