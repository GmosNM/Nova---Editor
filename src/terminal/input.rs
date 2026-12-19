use super::*;

pub(super) fn paste_into_session(
    session: &mut PtySession,
    text: &str,
    bracketed: bool,
    alt_active: bool,
    output: &mut Vec<u8>,
) {
    let normalized = text.replace("\r\n", "\n").replace('\n', "\r");
    if bracketed {
        output.extend_from_slice(b"\x1b[200~");
        output.extend_from_slice(normalized.as_bytes());
        output.extend_from_slice(b"\x1b[201~");
    } else {
        output.extend_from_slice(normalized.as_bytes());
    }
    if !alt_active {
        session.input_paste(text);
    }
}

pub(super) fn encode_terminal_key(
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

pub(super) fn ctrl_key_byte(key: Key) -> Option<u8> {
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

pub(super) fn decode_utf8_chunk(pending: &mut Vec<u8>, bytes: &[u8]) -> String {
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
