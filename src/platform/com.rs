//! COM を、呼び出しの間だけ使えるようにする。

use std::marker::PhantomData;

use windows::{
    Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, COINIT_MULTITHREADED, CoInitializeEx,
        CoUninitialize,
    },
    core::Result,
};

/// 今のスレッドで COM を使えるようにする。破棄すると元に戻す。
///
/// 始めたスレッドで破棄しなければならないので、`Send` を外す。
pub(super) struct Apartment(PhantomData<*const ()>);

impl Apartment {
    /// STA にする。シェルの拡張には、STA でないと動かないものがある。
    pub(super) fn enter() -> Result<Self> {
        // SAFETY: ポインターを渡さない。成功した分だけ、Drop で CoUninitialize を呼ぶ。
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.ok()?;
        Ok(Self(PhantomData))
    }

    /// MTA にする。通知を、ウィンドウのメッセージを処理しないスレッドで受け取るときに使う。
    pub(super) fn enter_shared() -> Result<Self> {
        // SAFETY: enter と同じ。
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?;
        Ok(Self(PhantomData))
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: enter が成功したのと同じスレッドで、1回だけ呼ぶ。
        unsafe { CoUninitialize() };
    }
}
