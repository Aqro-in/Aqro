use egui::{Key, Modifiers};

/// Computes the xterm modifier parameter `1 + shift(1) + alt(2) + ctrl(4)`.
#[inline]
fn xterm_modifier_param(modifiers: Modifiers) -> (u8, bool, bool, bool) {
    let shift = modifiers.shift;
    let alt = modifiers.alt;
    let ctrl = modifiers.ctrl || (modifiers.command && !modifiers.mac_cmd);
    let mut param: u8 = 1;
    if shift {
        param += 1;
    }
    if alt {
        param += 2;
    }
    if ctrl {
        param += 4;
    }
    (param, shift, alt, ctrl)
}

/// Encodes special keys, navigation keys, function keys, and modified chords
/// into xterm / CSI-u / DECCKM VT sequences.
pub fn encode_special_key(key: Key, modifiers: Modifiers, app_cursor: bool) -> Option<Vec<u8>> {
    let (m, shift, alt, ctrl) = xterm_modifier_param(modifiers);

    match key {
        Key::Enter => {
            if alt && !ctrl && !shift {
                Some(b"\x1b\r".to_vec())
            } else if m > 1 {
                Some(format!("\x1b[13;{m}u").into_bytes())
            } else {
                Some(b"\r".to_vec())
            }
        }
        Key::Backspace => {
            if alt && ctrl {
                Some(b"\x1b\x08".to_vec())
            } else if alt {
                Some(b"\x1b\x7f".to_vec())
            } else if ctrl {
                Some(b"\x08".to_vec())
            } else {
                Some(b"\x7f".to_vec())
            }
        }
        Key::Space => {
            if ctrl && alt {
                Some(vec![0x1b, 0x00])
            } else if ctrl {
                Some(vec![0x00])
            } else if alt && !shift {
                Some(b"\x1b ".to_vec())
            } else {
                // Plain Space / Shift+Space are delivered by egui::Event::Text(" ").
                None
            }
        }
        Key::Tab => {
            if ctrl {
                Some(format!("\x1b[9;{m}u").into_bytes())
            } else if shift {
                Some(b"\x1b[Z".to_vec())
            } else if alt {
                Some(b"\x1b\t".to_vec())
            } else {
                Some(b"\t".to_vec())
            }
        }
        Key::Escape => {
            if m == 1 {
                Some(b"\x1b".to_vec())
            } else if alt && !ctrl && !shift {
                Some(b"\x1b\x1b".to_vec())
            } else {
                Some(format!("\x1b[27;{m}u").into_bytes())
            }
        }
        Key::ArrowUp | Key::ArrowDown | Key::ArrowRight | Key::ArrowLeft => {
            let dir = match key {
                Key::ArrowUp => 'A',
                Key::ArrowDown => 'B',
                Key::ArrowRight => 'C',
                Key::ArrowLeft => 'D',
                _ => unreachable!(),
            };
            if m == 1 {
                if app_cursor {
                    Some(vec![0x1b, b'O', dir as u8])
                } else {
                    Some(vec![0x1b, b'[', dir as u8])
                }
            } else {
                Some(format!("\x1b[1;{m}{dir}").into_bytes())
            }
        }
        Key::Home | Key::End => {
            let ch = if key == Key::Home { 'H' } else { 'F' };
            if m == 1 {
                Some(vec![0x1b, b'[', ch as u8])
            } else {
                Some(format!("\x1b[1;{m}{ch}").into_bytes())
            }
        }
        Key::Insert | Key::Delete | Key::PageUp | Key::PageDown => {
            let code = match key {
                Key::Insert => 2,
                Key::Delete => 3,
                Key::PageUp => 5,
                Key::PageDown => 6,
                _ => unreachable!(),
            };
            if m == 1 {
                Some(format!("\x1b[{code}~").into_bytes())
            } else {
                Some(format!("\x1b[{code};{m}~").into_bytes())
            }
        }
        Key::F1 | Key::F2 | Key::F3 | Key::F4 => {
            let ch = match key {
                Key::F1 => 'P',
                Key::F2 => 'Q',
                Key::F3 => 'R',
                Key::F4 => 'S',
                _ => unreachable!(),
            };
            if m == 1 {
                Some(vec![0x1b, b'O', ch as u8])
            } else {
                Some(format!("\x1b[1;{m}{ch}").into_bytes())
            }
        }
        Key::F5
        | Key::F6
        | Key::F7
        | Key::F8
        | Key::F9
        | Key::F10
        | Key::F11
        | Key::F12 => {
            let code = match key {
                Key::F5 => 15,
                Key::F6 => 17,
                Key::F7 => 18,
                Key::F8 => 19,
                Key::F9 => 20,
                Key::F10 => 21,
                Key::F11 => 23,
                Key::F12 => 24,
                _ => unreachable!(),
            };
            if m == 1 {
                Some(format!("\x1b[{code}~").into_bytes())
            } else {
                Some(format!("\x1b[{code};{m}~").into_bytes())
            }
        }
        _ => None,
    }
}

/// Maps `Ctrl+<key>` letter/punctuation chords to C0 control bytes.
pub fn key_to_ctrl_byte(key: Key) -> Option<u8> {
    match key {
        Key::Space => Some(0x00),
        Key::A => Some(1),
        Key::B => Some(2),
        Key::C => Some(3),
        Key::D => Some(4),
        Key::E => Some(5),
        Key::F => Some(6),
        Key::G => Some(7),
        Key::H => Some(8),
        Key::I => Some(9),
        Key::J => Some(10),
        Key::K => Some(11),
        Key::L => Some(12),
        Key::M => Some(13),
        Key::N => Some(14),
        Key::O => Some(15),
        Key::P => Some(16),
        Key::Q => Some(17),
        Key::R => Some(18),
        Key::S => Some(19),
        Key::T => Some(20),
        Key::U => Some(21),
        Key::V => Some(22),
        Key::W => Some(23),
        Key::X => Some(24),
        Key::Y => Some(25),
        Key::Z => Some(26),
        Key::OpenBracket => Some(27),
        Key::Backslash => Some(28),
        Key::CloseBracket => Some(29),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_modified_enter_and_tab() {
        assert_eq!(
            encode_special_key(Key::Enter, Modifiers::NONE, false),
            Some(b"\r".to_vec())
        );
        assert_eq!(
            encode_special_key(Key::Enter, Modifiers::SHIFT, false),
            Some(b"\x1b[13;2u".to_vec())
        );
        assert_eq!(
            encode_special_key(Key::Enter, Modifiers::CTRL, false),
            Some(b"\x1b[13;5u".to_vec())
        );
        assert_eq!(
            encode_special_key(Key::Enter, Modifiers::ALT, false),
            Some(b"\x1b\r".to_vec())
        );
        assert_eq!(
            encode_special_key(Key::Tab, Modifiers::SHIFT, false),
            Some(b"\x1b[Z".to_vec())
        );
        assert_eq!(
            encode_special_key(Key::Tab, Modifiers::NONE, false),
            Some(b"\t".to_vec())
        );
    }

    #[test]
    fn encodes_arrows_with_modifiers_and_decckm() {
        assert_eq!(
            encode_special_key(Key::ArrowLeft, Modifiers::NONE, false),
            Some(b"\x1b[D".to_vec())
        );
        assert_eq!(
            encode_special_key(Key::ArrowLeft, Modifiers::NONE, true),
            Some(b"\x1bOD".to_vec())
        );
        assert_eq!(
            encode_special_key(Key::ArrowLeft, Modifiers::CTRL, false),
            Some(b"\x1b[1;5D".to_vec())
        );
        assert_eq!(
            encode_special_key(Key::ArrowLeft, Modifiers::CTRL, true),
            Some(b"\x1b[1;5D".to_vec())
        );
        assert_eq!(
            encode_special_key(Key::ArrowUp, Modifiers::ALT, true),
            Some(b"\x1b[1;3A".to_vec())
        );
        assert_eq!(
            encode_special_key(Key::ArrowRight, Modifiers::SHIFT, false),
            Some(b"\x1b[1;2C".to_vec())
        );
    }

    #[test]
    fn encodes_backspace_space_nav_and_function_keys() {
        assert_eq!(
            encode_special_key(Key::Backspace, Modifiers::ALT, false),
            Some(b"\x1b\x7f".to_vec())
        );
        assert_eq!(
            encode_special_key(Key::Backspace, Modifiers::CTRL, false),
            Some(b"\x08".to_vec())
        );
        assert_eq!(
            encode_special_key(Key::Space, Modifiers::CTRL, false),
            Some(vec![0x00])
        );
        assert_eq!(
            encode_special_key(Key::Space, Modifiers::NONE, false),
            None
        );
        assert_eq!(
            encode_special_key(Key::Home, Modifiers::CTRL, false),
            Some(b"\x1b[1;5H".to_vec())
        );
        assert_eq!(
            encode_special_key(Key::End, Modifiers::SHIFT, false),
            Some(b"\x1b[1;2F".to_vec())
        );
        assert_eq!(
            encode_special_key(Key::Delete, Modifiers::CTRL, false),
            Some(b"\x1b[3;5~".to_vec())
        );
        assert_eq!(
            encode_special_key(Key::PageUp, Modifiers::ALT, false),
            Some(b"\x1b[5;3~".to_vec())
        );
        assert_eq!(
            encode_special_key(Key::F1, Modifiers::SHIFT, false),
            Some(b"\x1b[1;2P".to_vec())
        );
        assert_eq!(
            encode_special_key(Key::F12, Modifiers::CTRL, false),
            Some(b"\x1b[24;5~".to_vec())
        );
    }
}
