//! ボタンで送るか、ホットキーにする、キーの組み合わせ。

use std::{fmt, str::FromStr};

/// 修飾キーと、最後に押すキー。`Ctrl+Shift+M` のように書く。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyChord {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub win: bool,
    pub key: Key,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Alphanumeric(Alphanumeric),
    Function(FunctionKey),
    Up,
    Down,
    Left,
    Right,
    Enter,
    Esc,
    Tab,
    Space,
    Backspace,
    Delete,
    Insert,
    Home,
    End,
    PageUp,
    PageDown,
    PlayPause,
    NextTrack,
    PreviousTrack,
    VolumeUp,
    VolumeDown,
    Mute,
}

/// `A`〜`Z` か `0`〜`9`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Alphanumeric(u8);

impl Alphanumeric {
    /// ASCII の文字コード。英字は大文字。
    pub fn code(self) -> u8 {
        self.0
    }
}

/// `F1`〜`F24`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FunctionKey(u8);

impl FunctionKey {
    /// 1〜24。
    pub fn number(self) -> u8 {
        self.0
    }
}

/// 英数字とファンクションキーのほかのキーの書き方。
const NAMED: [(&str, Key); 21] = [
    ("Up", Key::Up),
    ("Down", Key::Down),
    ("Left", Key::Left),
    ("Right", Key::Right),
    ("Enter", Key::Enter),
    ("Esc", Key::Esc),
    ("Tab", Key::Tab),
    ("Space", Key::Space),
    ("Backspace", Key::Backspace),
    ("Delete", Key::Delete),
    ("Insert", Key::Insert),
    ("Home", Key::Home),
    ("End", Key::End),
    ("PageUp", Key::PageUp),
    ("PageDown", Key::PageDown),
    ("PlayPause", Key::PlayPause),
    ("NextTrack", Key::NextTrack),
    ("PreviousTrack", Key::PreviousTrack),
    ("VolumeUp", Key::VolumeUp),
    ("VolumeDown", Key::VolumeDown),
    ("Mute", Key::Mute),
];

impl Key {
    /// 設定に書けるすべてのキー。
    pub fn all() -> impl Iterator<Item = Self> {
        let alphanumeric = (b'0'..=b'9').chain(b'A'..=b'Z');
        alphanumeric
            .map(|code| Self::Alphanumeric(Alphanumeric(code)))
            .chain((1..=24).map(|number| Self::Function(FunctionKey(number))))
            .chain(NAMED.map(|(_, key)| key))
    }

    fn from_name(name: &str) -> Option<Self> {
        if let [byte] = name.as_bytes()
            && byte.is_ascii_alphanumeric()
        {
            return Some(Self::Alphanumeric(Alphanumeric(byte.to_ascii_uppercase())));
        }
        if let Some(number) = name.strip_prefix(['F', 'f'])
            && let Ok(number @ 1..=24) = number.parse()
        {
            return Some(Self::Function(FunctionKey(number)));
        }
        NAMED
            .iter()
            .find(|(known, _)| known.eq_ignore_ascii_case(name))
            .map(|&(_, key)| key)
    }
}

impl KeyChord {
    /// Shift のほかの修飾キーが付いているか。なければ、ふだんの入力と見分けられない。
    pub fn has_modifier(&self) -> bool {
        self.ctrl || self.alt || self.win
    }
}

impl FromStr for KeyChord {
    /// 利用者に見せる文。
    type Err = String;

    /// 大文字と小文字は区別しない。
    fn from_str(text: &str) -> Result<Self, String> {
        let (modifiers, name) = match text.rsplit_once('+') {
            Some((modifiers, name)) => (Some(modifiers), name.trim()),
            None => (None, text.trim()),
        };
        let key = Key::from_name(name).ok_or_else(|| {
            let named = NAMED.map(|(name, _)| name).join("、");
            format!(
                "「{text}」の最後の「{name}」は、使えるキーではありません。\
                 使えるのは A〜Z、0〜9、F1〜F24、{named} です"
            )
        })?;
        let mut chord = Self {
            ctrl: false,
            shift: false,
            alt: false,
            win: false,
            key,
        };
        for name in modifiers.into_iter().flat_map(|names| names.split('+')) {
            let name = name.trim();
            let modifier = match name.to_ascii_lowercase().as_str() {
                "ctrl" => &mut chord.ctrl,
                "shift" => &mut chord.shift,
                "alt" => &mut chord.alt,
                "win" => &mut chord.win,
                _ => {
                    return Err(format!(
                        "「{text}」の「{name}」は、修飾キーではありません。\
                         使えるのは Ctrl、Shift、Alt、Win です"
                    ));
                }
            };
            *modifier = true;
        }
        Ok(chord)
    }
}

/// 設定ファイルにも書ける形。
impl fmt::Display for KeyChord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (pressed, name) in [
            (self.ctrl, "Ctrl"),
            (self.shift, "Shift"),
            (self.alt, "Alt"),
            (self.win, "Win"),
        ] {
            if pressed {
                write!(f, "{name}+")?;
            }
        }
        match self.key {
            Key::Alphanumeric(key) => write!(f, "{}", char::from(key.code())),
            Key::Function(key) => write!(f, "F{}", key.number()),
            key => {
                let named = NAMED.iter().find(|&&(_, named)| named == key);
                f.write_str(named.map_or("", |(name, _)| name))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN_M: KeyChord = KeyChord {
        ctrl: false,
        shift: false,
        alt: false,
        win: false,
        key: Key::Alphanumeric(Alphanumeric(b'M')),
    };

    #[test]
    fn modifiers_and_the_key_are_read_regardless_of_case_and_order() {
        let ctrl_shift_m = KeyChord {
            ctrl: true,
            shift: true,
            ..PLAIN_M
        };
        for text in ["Ctrl+Shift+M", "shift + CTRL + m"] {
            assert_eq!(text.parse(), Ok(ctrl_shift_m), "{text}");
        }
        assert_eq!("m".parse(), Ok(PLAIN_M));
        assert_eq!(
            "Win+Alt+volumeup".parse(),
            Ok(KeyChord {
                alt: true,
                win: true,
                key: Key::VolumeUp,
                ..PLAIN_M
            })
        );
    }

    #[test]
    fn every_chord_is_written_the_way_it_is_read() {
        for (text, written) in [
            ("win+alt+shift+ctrl+m", "Ctrl+Shift+Alt+Win+M"),
            ("f24", "F24"),
            ("Ctrl + 0", "Ctrl+0"),
            ("ctrl+pagedown", "Ctrl+PageDown"),
        ] {
            let chord: KeyChord = text.parse().unwrap();
            assert_eq!(chord.to_string(), written);
        }
        for (name, key) in NAMED {
            let chord = KeyChord { key, ..PLAIN_M };
            assert_eq!(chord.to_string(), name);
        }
    }

    #[test]
    fn function_keys_go_from_1_to_24() {
        let key = |text: &str| text.parse::<KeyChord>().map(|chord| chord.key);
        assert_eq!(key("F"), Ok(Key::Alphanumeric(Alphanumeric(b'F'))));
        assert_eq!(key("F1"), Ok(Key::Function(FunctionKey(1))));
        assert_eq!(key("f24"), Ok(Key::Function(FunctionKey(24))));
        assert!(key("F0").is_err());
        assert!(key("F25").is_err());
    }

    #[test]
    fn unknown_names_are_rejected_with_the_part_to_fix() {
        for (text, part) in [
            ("Ctl+M", "「Ctl」"),
            ("M+Ctrl", "「Ctrl」"),
            ("Ctrl+", "「」"),
            ("Ctrl++M", "「」"),
            ("Ctrl+あ", "「あ」"),
            ("", "「」"),
        ] {
            let error = text.parse::<KeyChord>().unwrap_err();
            assert!(error.contains(part), "{text}: {error}");
        }
    }
}
