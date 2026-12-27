//! 前面のウィンドウにキー入力を送る。設定に書くキーと、仮想キーを対応させる。

use windows::{
    Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
        KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, MapVirtualKeyW, SendInput, VIRTUAL_KEY, VK_BACK,
        VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_F1, VK_HOME, VK_INSERT, VK_LEFT,
        VK_LWIN, VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK, VK_MENU, VK_NEXT,
        VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP, VK_VOLUME_DOWN,
        VK_VOLUME_MUTE, VK_VOLUME_UP,
    },
    core::{Error, Result},
};

use crate::config::{Key, KeyChord};

/// 修飾キーを押したまま、キーを押して離す。
///
/// 前面のウィンドウが管理者権限で動いていると届かない。そのときも `Ok` が返る。
pub fn press(chord: &KeyChord) -> Result<()> {
    let inputs = inputs(chord, scan_code);
    // SAFETY: 渡す大きさは INPUT の大きさと同じ。
    let send = |inputs: &[INPUT]| unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
    if send(&inputs) as usize == inputs.len() {
        return Ok(());
    }
    let error = Error::from_thread();
    // 途中まで届いていると、修飾キーが押されたままになる。後ろの半分は、すべてのキーを離す入力。
    send(&inputs[inputs.len() / 2..]);
    Err(error)
}

fn scan_code(key: VIRTUAL_KEY) -> u16 {
    // SAFETY: 値を渡して値を受け取るだけ。
    unsafe { MapVirtualKeyW(key.0.into(), MAPVK_VK_TO_VSC) as u16 }
}

/// `chord` を押して離す入力の並び。
fn inputs(chord: &KeyChord, scan_code: impl Fn(VIRTUAL_KEY) -> u16) -> Vec<INPUT> {
    let modifiers = [
        (chord.ctrl, VK_CONTROL),
        (chord.shift, VK_SHIFT),
        (chord.alt, VK_MENU),
        (chord.win, VK_LWIN),
    ];
    let keys: Vec<_> = modifiers
        .into_iter()
        .filter_map(|(pressed, key)| pressed.then_some(key))
        .chain([virtual_key(chord.key)])
        .collect();
    let down = keys.iter().map(|&key| (key, KEYBD_EVENT_FLAGS(0)));
    let up = keys.iter().rev().map(|&key| (key, KEYEVENTF_KEYUP));
    down.chain(up)
        .map(|(key, flags)| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: key,
                    // 仮想キーではなくスキャンコードを読むアプリもあるので、両方を入れる。
                    wScan: scan_code(key),
                    dwFlags: if is_extended(key) {
                        flags | KEYEVENTF_EXTENDEDKEY
                    } else {
                        flags
                    },
                    ..Default::default()
                },
            },
        })
        .collect()
}

pub(super) fn virtual_key(key: Key) -> VIRTUAL_KEY {
    match key {
        // 英数字の仮想キーは、大文字の文字コードと同じ。
        Key::Alphanumeric(key) => VIRTUAL_KEY(key.code().into()),
        Key::Function(key) => VIRTUAL_KEY(VK_F1.0 + u16::from(key.number()) - 1),
        Key::Up => VK_UP,
        Key::Down => VK_DOWN,
        Key::Left => VK_LEFT,
        Key::Right => VK_RIGHT,
        Key::Enter => VK_RETURN,
        Key::Esc => VK_ESCAPE,
        Key::Tab => VK_TAB,
        Key::Space => VK_SPACE,
        Key::Backspace => VK_BACK,
        Key::Delete => VK_DELETE,
        Key::Insert => VK_INSERT,
        Key::Home => VK_HOME,
        Key::End => VK_END,
        Key::PageUp => VK_PRIOR,
        Key::PageDown => VK_NEXT,
        Key::PlayPause => VK_MEDIA_PLAY_PAUSE,
        Key::NextTrack => VK_MEDIA_NEXT_TRACK,
        Key::PreviousTrack => VK_MEDIA_PREV_TRACK,
        Key::VolumeUp => VK_VOLUME_UP,
        Key::VolumeDown => VK_VOLUME_DOWN,
        Key::Mute => VK_VOLUME_MUTE,
    }
}

/// `virtual_key` の逆。設定に書く名前がないキーなら `None`。
pub(super) fn key(key: VIRTUAL_KEY) -> Option<Key> {
    Key::all().find(|&named| virtual_key(named) == key)
}

/// スキャンコードだけでは、テンキーなどほかのキーと区別できないキー。
fn is_extended(key: VIRTUAL_KEY) -> bool {
    matches!(
        key,
        VK_UP
            | VK_DOWN
            | VK_LEFT
            | VK_RIGHT
            | VK_INSERT
            | VK_DELETE
            | VK_HOME
            | VK_END
            | VK_PRIOR
            | VK_NEXT
            | VK_LWIN
            | VK_MEDIA_PLAY_PAUSE
            | VK_MEDIA_NEXT_TRACK
            | VK_MEDIA_PREV_TRACK
            | VK_VOLUME_UP
            | VK_VOLUME_DOWN
            | VK_VOLUME_MUTE
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOWN: KEYBD_EVENT_FLAGS = KEYBD_EVENT_FLAGS(0);
    const UP: KEYBD_EVENT_FLAGS = KEYEVENTF_KEYUP;
    const EXTENDED: KEYBD_EVENT_FLAGS = KEYEVENTF_EXTENDEDKEY;

    /// `text` を送るときの、仮想キー、スキャンコード、フラグの並び。
    ///
    /// スキャンコードは、仮想キーに 0x100 を足した値で代用する。
    fn sent(text: &str) -> Vec<(u16, u16, KEYBD_EVENT_FLAGS)> {
        let chord = text.parse().unwrap();
        inputs(&chord, |key| key.0 + 0x100)
            .into_iter()
            .map(|input| {
                assert_eq!(input.r#type, INPUT_KEYBOARD);
                // SAFETY: INPUT_KEYBOARD なので、ki が入っている。
                let key = unsafe { input.Anonymous.ki };
                (key.wVk.0, key.wScan, key.dwFlags)
            })
            .collect()
    }

    #[test]
    fn modifiers_are_held_around_the_key_and_released_in_reverse() {
        assert_eq!(
            sent("Ctrl+Shift+Alt+Win+M"),
            [
                (0x11, 0x111, DOWN),
                (0x10, 0x110, DOWN),
                (0x12, 0x112, DOWN),
                (0x5B, 0x15B, EXTENDED),
                (0x4D, 0x14D, DOWN),
                (0x4D, 0x14D, UP),
                (0x5B, 0x15B, UP | EXTENDED),
                (0x12, 0x112, UP),
                (0x10, 0x110, UP),
                (0x11, 0x111, UP),
            ]
        );
    }

    #[test]
    fn each_key_sends_its_own_virtual_key() {
        for (text, key, flags) in [
            ("0", 0x30, DOWN),
            ("9", 0x39, DOWN),
            ("a", 0x41, DOWN),
            ("Z", 0x5A, DOWN),
            ("F1", 0x70, DOWN),
            ("F24", 0x87, DOWN),
            ("Enter", 0x0D, DOWN),
            ("Esc", 0x1B, DOWN),
            ("Tab", 0x09, DOWN),
            ("Space", 0x20, DOWN),
            ("Backspace", 0x08, DOWN),
            ("Left", 0x25, EXTENDED),
            ("Up", 0x26, EXTENDED),
            ("Right", 0x27, EXTENDED),
            ("Down", 0x28, EXTENDED),
            ("PageUp", 0x21, EXTENDED),
            ("PageDown", 0x22, EXTENDED),
            ("End", 0x23, EXTENDED),
            ("Home", 0x24, EXTENDED),
            ("Insert", 0x2D, EXTENDED),
            ("Delete", 0x2E, EXTENDED),
            ("Mute", 0xAD, EXTENDED),
            ("VolumeDown", 0xAE, EXTENDED),
            ("VolumeUp", 0xAF, EXTENDED),
            ("NextTrack", 0xB0, EXTENDED),
            ("PreviousTrack", 0xB1, EXTENDED),
            ("PlayPause", 0xB3, EXTENDED),
        ] {
            assert_eq!(
                sent(text),
                [(key, key + 0x100, flags), (key, key + 0x100, flags | UP),],
                "{text}"
            );
        }
    }
}
