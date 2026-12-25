//! Keymaps for the two virtual keyboards. Both use Linux key codes, without
//! the offset of 8 that XKB adds.
use std::fmt::Write;

/// A full US keymap, whatever the layout of the user is. Shortcuts then mean
/// the same everywhere.
pub(super) const BASE: &str = r#"xkb_keymap {
xkb_keycodes { include "evdev+aliases(qwerty)" };
xkb_types { include "complete" };
xkb_compat { include "complete" };
xkb_symbols { include "pc+us+inet(evdev)" };
};
"#;

/// First key code of a row, its characters, and the same keys with Shift.
const ROWS: [(u32, &str, &str); 4] = [
    (2, "1234567890-=", "!@#$%^&*()_+"),
    (16, "qwertyuiop[]", "QWERTYUIOP{}"),
    (30, "asdfghjkl;'`", "ASDFGHJKL:\"~"),
    (43, "\\zxcvbnm,./", "|ZXCVBNM<>?"),
];
const SPACE: u32 = 57;

pub(super) const SHIFT: u32 = 1;

/// The modifier that a key of the base keyboard holds down.
pub(super) fn modifier(code: u32) -> u32 {
    match code {
        42 => SHIFT,
        29 => 4,
        56 => 8,
        125 => 64,
        _ => 0,
    }
}

/// Key code of a printable ASCII character, and whether it needs Shift.
pub(super) fn ascii(ch: char) -> Option<(u32, bool)> {
    if ch == ' ' {
        return Some((SPACE, false));
    }
    ROWS.iter().find_map(|(first, plain, shifted)| {
        [(plain, false), (shifted, true)]
            .into_iter()
            .find_map(|(row, shift)| Some((first + row.find(ch)? as u32, shift)))
    })
}

/// Whether every application receives this character. Chromium keeps only 16
/// bits of a typed one, so most emoji would silently arrive as other text.
pub(super) fn typable(ch: char) -> bool {
    !ch.is_control() && u32::from(ch) <= 0xffff
}

/// Characters on the text keyboard. They only use keys that type a character
/// on a US keyboard. Applications act on the other codes themselves, so a
/// letter there would work as Backspace, Tab or Escape.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Symbols(Vec<char>);

impl Symbols {
    pub fn code(&self, ch: char) -> Option<u32> {
        let index = self.0.iter().position(|c| *c == ch)?;
        Self::codes().nth(index)
    }

    /// Add one character in order of first use. A full keyboard loses its
    /// oldest one.
    pub fn with(&self, ch: char) -> Self {
        let full = self.0.len() == Self::codes().count();
        let kept = self.0.iter().skip(usize::from(full));
        Self(kept.copied().chain([ch]).collect())
    }

    pub fn keymap(&self) -> String {
        let (mut codes, mut keys) = (String::new(), String::new());
        for (ch, code) in self.0.iter().zip(Self::codes()) {
            let _ = writeln!(codes, "<K{code}> = {};", code + 8);
            let _ = writeln!(keys, "key <K{code}> {{ [ U{:04X} ] }};", u32::from(*ch));
        }
        format!(
            "xkb_keymap {{\n\
             xkb_keycodes \"deskdive\" {{\nminimum = 8;\nmaximum = 255;\n{codes}}};\n\
             xkb_types {{ include \"complete\" }};\n\
             xkb_compat {{ include \"complete\" }};\n\
             xkb_symbols \"deskdive\" {{\n{keys}}};\n\
             }};\n"
        )
    }

    fn codes() -> impl Iterator<Item = u32> {
        ROWS.iter()
            .flat_map(|(first, row, _)| (0..row.len() as u32).map(move |i| first + i))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn printable_ascii_uses_the_us_layout() {
        // linux/input-event-codes.h, written out instead of derived.
        let expected = [
            (' ', 57, false),
            ('!', 2, true),
            ('"', 40, true),
            ('#', 4, true),
            ('$', 5, true),
            ('%', 6, true),
            ('&', 8, true),
            ('\'', 40, false),
            ('(', 10, true),
            (')', 11, true),
            ('*', 9, true),
            ('+', 13, true),
            (',', 51, false),
            ('-', 12, false),
            ('.', 52, false),
            ('/', 53, false),
            ('0', 11, false),
            ('1', 2, false),
            ('2', 3, false),
            ('3', 4, false),
            ('4', 5, false),
            ('5', 6, false),
            ('6', 7, false),
            ('7', 8, false),
            ('8', 9, false),
            ('9', 10, false),
            (':', 39, true),
            (';', 39, false),
            ('<', 51, true),
            ('=', 13, false),
            ('>', 52, true),
            ('?', 53, true),
            ('@', 3, true),
            ('[', 26, false),
            ('\\', 43, false),
            (']', 27, false),
            ('^', 7, true),
            ('_', 12, true),
            ('`', 41, false),
            ('{', 26, true),
            ('|', 43, true),
            ('}', 27, true),
            ('~', 41, true),
        ];
        let letters = [
            30, 48, 46, 32, 18, 33, 34, 35, 23, 36, 37, 38, 50, 49, 24, 25, 16, 19, 31, 20, 22, 47,
            17, 45, 21, 44,
        ];
        let letters = ('a'..='z')
            .zip(letters)
            .flat_map(|(ch, code)| [(ch, code, false), (ch.to_ascii_uppercase(), code, true)]);
        let mut all: Vec<_> = expected.into_iter().chain(letters).collect();
        all.sort();
        assert!(all.iter().map(|(ch, ..)| *ch).eq(' '..='~'));
        for (ch, code, shift) in all {
            assert_eq!(ascii(ch), Some((code, shift)), "{ch:?}");
        }
        for ch in ['\n', '\t', '\u{7f}', 'é'] {
            assert_eq!(ascii(ch), None);
        }
    }

    #[test]
    fn characters_that_chromium_would_change_are_not_typable() {
        for ch in ['a', ' ', 'é', '€', '界', '✅', '\u{ffff}'] {
            assert!(typable(ch));
        }
        for ch in ['\n', '\t', '\u{7f}', '\u{85}', '\u{10000}', '🦀'] {
            assert!(!typable(ch));
        }
    }

    #[test]
    fn text_symbols_stay_on_character_keys_in_a_stable_order() {
        let allowed: Vec<u32> = (2..=13)
            .chain(16..=27)
            .chain(30..=41)
            .chain(43..=53)
            .collect();
        assert!(Symbols::codes().eq(allowed.iter().copied()));
        // More distinct characters than there are keys.
        let text: Vec<char> = ('\u{4e00}'..).take(130).collect();
        let build = || {
            text.iter().fold(Symbols::default(), |symbols, ch| {
                let next = symbols.with(*ch);
                assert!(allowed.contains(&next.code(*ch).unwrap()));
                assert_eq!(next.0.len(), (symbols.0.len() + 1).min(47));
                next
            })
        };
        let symbols = build();
        assert_eq!(symbols.0, text[83..]);
        assert_eq!(symbols.code(text[83]), Some(2));
        assert_eq!(symbols.code(text[129]), Some(53));
        assert_eq!(symbols.code(text[82]), None);
        assert_eq!(symbols.keymap(), build().keymap());
        let keymap = Symbols::default().with('é').with('🦀').keymap();
        for line in [
            "<K2> = 10;",
            "<K3> = 11;",
            "key <K2> { [ U00E9 ] };",
            "key <K3> { [ U1F980 ] };",
        ] {
            assert!(keymap.lines().any(|l| l == line), "{keymap}");
        }
    }
}
