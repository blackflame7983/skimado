//! AppBar として作業領域を予約し、どの終わり方でも解放する。

use std::{
    env, fs, io,
    num::NonZeroIsize,
    path::PathBuf,
    sync::atomic::{AtomicIsize, Ordering},
};

use windows::{
    Win32::{
        Foundation::{E_FAIL, HWND},
        UI::{
            Shell::{
                ABE_BOTTOM, ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_ACTIVATE, ABM_NEW, ABM_QUERYPOS,
                ABM_REMOVE, ABM_SETPOS, ABM_WINDOWPOSCHANGED, APPBARDATA, SHAppBarMessage,
            },
            WindowsAndMessaging::IsWindow,
        },
    },
    core::{Error, Result},
};

use super::window_hook::{DockWindow, WM_APPBAR};
use crate::{config::Edge, surface::PhysRect};

/// 予約しているウィンドウの `HWND`。予約がなければ 0。
static REGISTERED: AtomicIsize = AtomicIsize::new(0);

/// 作業領域の予約。破棄すると解放する。
///
/// `SHAppBarMessage` の呼び出し中にもウィンドウへメッセージが届く。`release` のほかは、
/// `App` を借用していないフォアグラウンドタスクから呼ぶ。
pub struct Reservation(HWND);

impl Reservation {
    /// `window` を AppBar として登録する。作業領域は `set` を呼ぶまで変わらない。
    pub fn new(window: &DockWindow) -> Result<Self> {
        let hwnd = window.0;
        // 登録した直後に落ちても次の起動で解放できるように、登録より先に残す。
        if let Err(error) = save_record(hwnd) {
            log::warn!("予約の記録を残せませんでした: {error}");
        }
        REGISTERED.store(hwnd.0 as isize, Ordering::Release);
        let reservation = Self(hwnd);
        let mut data = APPBARDATA {
            uCallbackMessage: WM_APPBAR,
            ..data(hwnd)
        };
        if send(ABM_NEW, &mut data) == 0 {
            return Err(Error::new(E_FAIL, "AppBar を登録できませんでした"));
        }
        Ok(reservation)
    }

    /// 今なら認められる矩形を聞く。厚さは `wanted` のまま変えない。
    pub fn query(&self, edge: Edge, wanted: PhysRect) -> PhysRect {
        // Explorer はタスクバーなどを避けて端だけを動かすので、返る矩形は薄くなることがある。
        self.position(ABM_QUERYPOS, edge, wanted)
            .strip(edge, wanted.depth(edge))
    }

    /// `rect` を予約し、Explorer が決めた矩形を返す。
    pub fn set(&self, edge: Edge, rect: PhysRect) -> PhysRect {
        let granted = self.position(ABM_SETPOS, edge, rect);
        log::info!("作業領域を予約: {granted:?}");
        granted
    }

    pub fn window_pos_changed(&self) {
        send(ABM_WINDOWPOSCHANGED, &mut data(self.0));
    }

    pub fn activation_changed(&self) {
        send(ABM_ACTIVATE, &mut data(self.0));
    }

    fn position(&self, message: u32, edge: Edge, rect: PhysRect) -> PhysRect {
        let mut data = APPBARDATA {
            uEdge: match edge {
                Edge::Bottom => ABE_BOTTOM,
                Edge::Top => ABE_TOP,
                Edge::Left => ABE_LEFT,
                Edge::Right => ABE_RIGHT,
            },
            rc: rect.into(),
            ..data(self.0)
        };
        send(message, &mut data);
        data.rc.into()
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        release();
    }
}

/// 予約を解放する。Drop、終了処理、パニックフックのどこから、何度呼んでもよい。
pub fn release() {
    let raw = REGISTERED.swap(0, Ordering::AcqRel);
    if raw != 0 {
        send(ABM_REMOVE, &mut data(HWND(raw as _)));
        // 消せずに残っても、次の起動でもう一度 ABM_REMOVE を送るだけで済む。
        let _ = record_path().map(fs::remove_file);
    }
}

/// 前回の起動が解放できなかった予約を解放する。
///
/// 動いている Skimado の予約を消さないように、二重起動の確認のあとで呼ぶ。
pub fn release_stale() {
    let Some(path) = record_path() else {
        return;
    };
    let Ok(text) = fs::read_to_string(&path) else {
        return;
    };
    // 消せずに残っても、次の起動で同じことをするだけで済む。
    let _ = fs::remove_file(path);
    let Ok(raw) = text.trim().parse::<NonZeroIsize>() else {
        log::warn!("予約の記録を読めません: {text:?}");
        return;
    };
    let hwnd = HWND(raw.get() as _);
    // SAFETY: 無効な HWND を渡してもよい関数。
    if unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        // Skimado は動いていないので、番号を使い回した別のウィンドウ。
        return;
    }
    log::info!("前回の起動が残した予約を解放: {raw:#x}");
    send(ABM_REMOVE, &mut data(hwnd));
}

fn save_record(hwnd: HWND) -> io::Result<()> {
    let path = record_path().ok_or(io::ErrorKind::NotFound)?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(path, format!("{}\n", hwnd.0 as isize))
}

/// 予約中の `HWND` を1行だけ残すファイル。
fn record_path() -> Option<PathBuf> {
    let dir = PathBuf::from(env::var_os("LOCALAPPDATA")?);
    Some(dir.join("Skimado").join("appbar.hwnd"))
}

fn data(hwnd: HWND) -> APPBARDATA {
    APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        hWnd: hwnd,
        ..Default::default()
    }
}

fn send(message: u32, data: &mut APPBARDATA) -> usize {
    // SAFETY: cbSize は data の大きさと同じ。hWnd は Explorer が番号として扱うだけで、
    // ウィンドウがもうなくてもよい。
    unsafe { SHAppBarMessage(message, data) }
}
