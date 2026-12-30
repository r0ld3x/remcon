//! Key names used by the protocol, mapped to Linux evdev key codes.
//!
//! Codes describe physical keys, so the laptop's own keyboard layout decides
//! which character a key produces.

/// evdev codes from `linux/input-event-codes.h`.
const KEYS: &[(&str, u16)] = &[
    ("ESC", 1),
    ("1", 2),
    ("2", 3),
    ("3", 4),
    ("4", 5),
    ("5", 6),
    ("6", 7),
    ("7", 8),
    ("8", 9),
    ("9", 10),
    ("0", 11),
    ("MINUS", 12),
    ("EQUAL", 13),
    ("BACKSPACE", 14),
    ("TAB", 15),
    ("Q", 16),
    ("W", 17),
    ("E", 18),
    ("R", 19),
    ("T", 20),
    ("Y", 21),
    ("U", 22),
    ("I", 23),
    ("O", 24),
    ("P", 25),
    ("LBRACKET", 26),
    ("RBRACKET", 27),
    ("ENTER", 28),
    ("CTRL", 29),
    ("A", 30),
    ("S", 31),
    ("D", 32),
    ("F", 33),
    ("G", 34),
    ("H", 35),
    ("J", 36),
    ("K", 37),
    ("L", 38),
    ("SEMICOLON", 39),
    ("APOSTROPHE", 40),
    ("GRAVE", 41),
    ("SHIFT", 42),
    ("BACKSLASH", 43),
    ("Z", 44),
    ("X", 45),
    ("C", 46),
    ("V", 47),
    ("B", 48),
    ("N", 49),
    ("M", 50),
    ("COMMA", 51),
    ("DOT", 52),
    ("SLASH", 53),
    ("RSHIFT", 54),
    ("ALT", 56),
    ("SPACE", 57),
    ("CAPSLOCK", 58),
    ("F1", 59),
    ("F2", 60),
    ("F3", 61),
    ("F4", 62),
    ("F5", 63),
    ("F6", 64),
    ("F7", 65),
    ("F8", 66),
    ("F9", 67),
    ("F10", 68),
    ("F11", 87),
    ("F12", 88),
    ("RCTRL", 97),
    ("PRINT", 99),
    ("ALTGR", 100),
    ("HOME", 102),
    ("UP", 103),
    ("PAGEUP", 104),
    ("LEFT", 105),
    ("RIGHT", 106),
    ("END", 107),
    ("DOWN", 108),
    ("PAGEDOWN", 109),
    ("INSERT", 110),
    ("DELETE", 111),
    ("MUTE", 113),
    ("VOLUMEDOWN", 114),
    ("VOLUMEUP", 115),
    ("PAUSE", 119),
    ("META", 125),
    ("RMETA", 126),
    ("MENU", 127),
    ("NEXTSONG", 163),
    ("PLAYPAUSE", 164),
    ("PREVIOUSSONG", 165),
    ("STOPCD", 166),
    ("BRIGHTNESSDOWN", 224),
    ("BRIGHTNESSUP", 225),
];

pub const CTRL: u16 = 29;

/// Look up a key by protocol name, ignoring case.
pub fn code(name: &str) -> Option<u16> {
    let name = match name {
        n if n.eq_ignore_ascii_case("SUPER") || n.eq_ignore_ascii_case("WIN") => "META",
        n if n.eq_ignore_ascii_case("ESCAPE") => "ESC",
        n if n.eq_ignore_ascii_case("RETURN") => "ENTER",
        n => n,
    };
    KEYS.iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, c)| *c)
}

/// The PC scan code of an evdev key, and whether it carries the extended prefix.
#[cfg(any(windows, test))]
pub fn windows_scan(code: u16) -> Option<(u16, bool)> {
    let extended = match code {
        // evdev took these codes over from the scan codes.
        1..=88 => return Some((code, false)),
        97 => 0x1d,  // right Ctrl
        99 => 0x37,  // Print
        100 => 0x38, // AltGr
        102 => 0x47, // Home
        103 => 0x48, // Up
        104 => 0x49, // Page Up
        105 => 0x4b, // Left
        106 => 0x4d, // Right
        107 => 0x4f, // End
        108 => 0x50, // Down
        109 => 0x51, // Page Down
        110 => 0x52, // Insert
        111 => 0x53, // Delete
        125 => 0x5b, // left Windows
        126 => 0x5c, // right Windows
        127 => 0x5d, // menu
        _ => return None,
    };
    Some((extended, true))
}

/// Keys Windows is told by name: not every layout has their scan codes, and Pause
/// has none of its own.
#[cfg(any(windows, test))]
pub fn windows_virtual_key(code: u16) -> Option<u16> {
    Some(match code {
        113 => 0xad, // VK_VOLUME_MUTE
        114 => 0xae, // VK_VOLUME_DOWN
        115 => 0xaf, // VK_VOLUME_UP
        119 => 0x13, // VK_PAUSE
        163 => 0xb0, // VK_MEDIA_NEXT_TRACK
        164 => 0xb3, // VK_MEDIA_PLAY_PAUSE
        165 => 0xb1, // VK_MEDIA_PREV_TRACK
        166 => 0xb2, // VK_MEDIA_STOP
        _ => return None,
    })
}

/// The X11 keysym that produces `c`.
#[cfg(any(target_os = "linux", test))]
pub fn keysym(c: char) -> u32 {
    match c {
        '\n' => 0xff0d,
        '\t' => 0xff09,
        ' '..='~' | '\u{a0}'..='\u{ff}' => c as u32,
        _ => 0x0100_0000 | c as u32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique_and_case_insensitive() {
        let mut names: Vec<_> = KEYS.iter().map(|(n, _)| n).collect();
        let mut codes: Vec<_> = KEYS.iter().map(|(_, c)| c).collect();
        names.sort();
        names.dedup();
        codes.sort();
        codes.dedup();
        assert_eq!((names.len(), codes.len()), (KEYS.len(), KEYS.len()));
        assert_eq!(code("ctrl"), Some(CTRL));
        assert_eq!(code("Super"), code("META"));
        assert_eq!(code(""), None);
    }

    #[test]
    fn windows_knows_every_key_but_brightness_exactly_one_way() {
        for (name, code) in KEYS {
            let ways = usize::from(windows_scan(*code).is_some())
                + usize::from(windows_virtual_key(*code).is_some());
            let expected = usize::from(!name.starts_with("BRIGHTNESS"));
            assert_eq!(ways, expected, "{name}");
        }
        assert_eq!(windows_scan(code("META").unwrap()), Some((0x5b, true)));
    }

    #[test]
    fn keysyms() {
        assert_eq!(keysym('a'), 0x61);
        assert_eq!(keysym('é'), 0xe9);
        assert_eq!(keysym('€'), 0x0100_20ac);
    }
}
