//! ホイールの、Windows での設定。

use std::ffi::c_void;

use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETWHEELSCROLLCHARS, SPI_GETWHEELSCROLLLINES, SYSTEM_PARAMETERS_INFO_ACTION,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};

/// 1目盛りで進む、横の文字数と、縦の行数。回しても動かない設定なら 0。
///
/// 「1画面ずつ」なら、`u32::MAX`。
pub fn notch() -> [u32; 2] {
    [SPI_GETWHEELSCROLLCHARS, SPI_GETWHEELSCROLLLINES].map(read)
}

fn read(what: SYSTEM_PARAMETERS_INFO_ACTION) -> u32 {
    // Windows の既定の値。
    let mut value: u32 = 3;
    let place: *mut c_void = (&raw mut value).cast();
    let flags = SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0);
    // SAFETY: どちらの値も u32 で、書き込み先は、呼び出しの間生きているローカル変数。
    if let Err(error) = unsafe { SystemParametersInfoW(what, 0, Some(place), flags) } {
        log::debug!("ホイールの設定を読めません: {error}");
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_read() {
        let [columns, rows] = notch();
        // どちらも、設定の画面では 100 までか、「1画面ずつ」。
        for value in [columns, rows] {
            assert!(value <= 100 || value == u32::MAX, "{value}");
        }
    }
}
