//! Windows の「アニメーション効果」。

use windows::{
    Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    },
    core::BOOL,
};

/// 「アニメーション効果」がオンか。読めなければ、既定のオンとみなす。
pub fn is_wanted() -> bool {
    let mut value = BOOL::from(true);
    let place = (&raw mut value).cast();
    let flags = SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0);
    // SAFETY: この値は BOOL で、書き込み先は、呼び出しの間生きているローカル変数。
    let read = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(place), flags) };
    if let Err(error) = read {
        log::debug!("アニメーション効果の設定を読めません: {error}");
    }
    value.as_bool()
}
