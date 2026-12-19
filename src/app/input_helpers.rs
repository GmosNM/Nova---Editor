use super::*;

pub(super) fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

pub(super) fn fuzzy_match_score(query: &str, candidate: &str) -> Option<i64> {
    let query = query.to_lowercase();
    if query.is_empty() {
        return Some(0);
    }
    let candidate: Vec<char> = candidate.to_lowercase().chars().collect();
    let mut query_chars = query.chars();
    let mut wanted = query_chars.next()?;
    let mut score = 0i64;
    let mut previous_match = None;
    let mut first_match = None;
    for (index, ch) in candidate.iter().copied().enumerate() {
        if ch != wanted {
            continue;
        }
        first_match.get_or_insert(index);
        score += 10;
        let word_boundary = index == 0
            || candidate
                .get(index - 1)
                .copied()
                .is_some_and(|previous| matches!(previous, '/' | '\\' | '_' | '-' | ' '));
        if let Some(previous_match) = previous_match {
            let gap = index.saturating_sub(previous_match + 1);
            if gap == 0 {
                score += 12;
            } else {
                score -= gap as i64;
            }
        }
        if word_boundary {
            score += 4;
        }
        previous_match = Some(index);
        let Some(next) = query_chars.next() else {
            let first_match = first_match.unwrap_or(index);
            return Some(score - first_match as i64 - candidate.len() as i64 / 100);
        };
        wanted = next;
    }
    None
}

pub(super) fn shortcut_key(name: &str) -> Option<Key> {
    match name.trim().to_ascii_lowercase().as_str() {
        "a" => Some(Key::A),
        "b" => Some(Key::B),
        "c" => Some(Key::C),
        "d" => Some(Key::D),
        "e" => Some(Key::E),
        "f" => Some(Key::F),
        "g" => Some(Key::G),
        "h" => Some(Key::H),
        "i" => Some(Key::I),
        "j" => Some(Key::J),
        "k" => Some(Key::K),
        "l" => Some(Key::L),
        "m" => Some(Key::M),
        "n" => Some(Key::N),
        "o" => Some(Key::O),
        "p" => Some(Key::P),
        "q" => Some(Key::Q),
        "r" => Some(Key::R),
        "s" => Some(Key::S),
        "t" => Some(Key::T),
        "u" => Some(Key::U),
        "v" => Some(Key::V),
        "w" => Some(Key::W),
        "x" => Some(Key::X),
        "y" => Some(Key::Y),
        "z" => Some(Key::Z),
        "f1" => Some(Key::F1),
        "f2" => Some(Key::F2),
        "f3" => Some(Key::F3),
        "f4" => Some(Key::F4),
        "f5" => Some(Key::F5),
        "f6" => Some(Key::F6),
        "f7" => Some(Key::F7),
        "f8" => Some(Key::F8),
        "f9" => Some(Key::F9),
        "f10" => Some(Key::F10),
        "f11" => Some(Key::F11),
        "f12" => Some(Key::F12),
        "arrowleft" | "left" => Some(Key::ArrowLeft),
        "arrowright" | "right" => Some(Key::ArrowRight),
        "arrowup" | "up" => Some(Key::ArrowUp),
        "arrowdown" | "down" => Some(Key::ArrowDown),
        "home" => Some(Key::Home),
        "end" => Some(Key::End),
        "pageup" => Some(Key::PageUp),
        "pagedown" => Some(Key::PageDown),
        "insert" => Some(Key::Insert),
        "delete" | "del" => Some(Key::Delete),
        "backspace" => Some(Key::Backspace),
        "tab" => Some(Key::Tab),
        "enter" | "return" => Some(Key::Enter),
        "escape" | "esc" => Some(Key::Escape),
        "space" => Some(Key::Space),
        "/" | "slash" => Some(Key::Slash),
        "\\" | "backslash" => Some(Key::Backslash),
        "." | "period" => Some(Key::Period),
        "`" | "backtick" => Some(Key::Backtick),
        _ => None,
    }
}

pub(super) fn shortcut_steps(binding: &str) -> Vec<&str> {
    binding
        .split_whitespace()
        .filter(|step| !step.trim().is_empty())
        .collect()
}

fn valid_shortcut_step(step: &str) -> bool {
    let mut key_count = 0;
    for part in step.split('+') {
        match part.trim().to_ascii_lowercase().as_str() {
            "ctrl" | "control" | "shift" | "alt" | "command" | "cmd" | "super" => {}
            name if shortcut_key(name).is_some() => key_count += 1,
            _ => return false,
        }
    }
    key_count == 1
}

pub(super) fn valid_shortcut(binding: &str) -> bool {
    let steps = shortcut_steps(binding);
    !steps.is_empty() && steps.len() <= 3 && steps.iter().all(|step| valid_shortcut_step(step))
}

pub(super) fn remember_recent(entries: &mut Vec<PathBuf>, path: PathBuf) {
    entries.retain(|entry| entry != &path);
    entries.insert(0, path);
    entries.truncate(20);
}

pub(super) fn shortcut_matches(key: Key, modifiers: egui::Modifiers, binding: &str) -> bool {
    let steps = shortcut_steps(binding);
    if steps.len() != 1 {
        return false;
    }
    shortcut_matches_step(key, modifiers, steps[0])
}

pub(super) fn shortcut_matches_step(key: Key, modifiers: egui::Modifiers, step: &str) -> bool {
    let mut expected = egui::Modifiers::default();
    let mut expected_key = None;
    for part in step.split('+') {
        match part.trim().to_ascii_lowercase().as_str() {
            "ctrl" | "control" => expected.ctrl = true,
            "shift" => expected.shift = true,
            "alt" => expected.alt = true,
            "command" | "cmd" | "super" => expected.command = true,
            key_name => expected_key = shortcut_key(key_name),
        }
    }
    expected_key == Some(key)
        && expected.ctrl == modifiers.ctrl
        && expected.shift == modifiers.shift
        && expected.alt == modifiers.alt
        && (!expected.command || modifiers.command)
}

pub(super) fn shortcut_pressed(ctx: &egui::Context, binding: &str) -> bool {
    let steps = shortcut_steps(binding);
    if steps.len() != 1 {
        return false;
    }
    let step = steps[0];
    ctx.input(|input| {
        input.events.iter().any(|event| {
            matches!(
                event,
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } if shortcut_matches_step(*key, *modifiers, step)
            )
        })
    })
}

pub(super) fn format_hover_text(contents: &str, location: Option<&lsp::Location>) -> String {
    let Some(location) = location else {
        return contents.to_owned();
    };
    let path = lsp::uri_to_path(&location.uri)
        .map_or_else(|| location.uri.clone(), |path| path.display().to_string());
    format!(
        "{contents}\n\n**Defined in** `{}:{}`",
        path,
        location.position.line.saturating_add(1)
    )
}

pub(super) fn is_completion_trigger_char(ch: char) -> bool {
    is_word_char(ch) || matches!(ch, '.' | ':' | '\'')
}

pub(super) fn should_auto_complete_after_text(text: &str) -> bool {
    text.chars().last().is_some_and(is_completion_trigger_char)
}

pub(super) fn completion_context_active(line: &str, cursor_col: usize) -> bool {
    line.chars()
        .take(cursor_col)
        .last()
        .is_some_and(is_completion_trigger_char)
}

pub(super) fn completion_prefix(line: &str, cursor_col: usize) -> String {
    line.chars()
        .take(cursor_col)
        .collect::<String>()
        .rsplit(|ch| !is_word_char(ch))
        .next()
        .unwrap_or_default()
        .to_owned()
}

pub(super) fn next_completion_index(index: usize, count: usize, down: bool) -> usize {
    if count == 0 {
        return 0;
    }

    let index = index % count;
    if down {
        (index + 1) % count
    } else {
        index.checked_sub(1).unwrap_or(count - 1)
    }
}

pub(super) fn should_handle_unfocused_editor_key(key: Key, completion_open: bool) -> bool {
    matches!(
        key,
        Key::Escape
            | Key::ArrowLeft
            | Key::ArrowRight
            | Key::ArrowUp
            | Key::ArrowDown
            | Key::Home
            | Key::End
    ) || (completion_open && matches!(key, Key::Tab | Key::Enter))
}
