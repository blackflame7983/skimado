//! ダッシュボードを開いている間に、利用者がその下のウィンドウへ移ったかを見分ける。

use windows::{
    Win32::{
        Foundation::HWND,
        Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromWindow},
        UI::WindowsAndMessaging::{GetForegroundWindow, WS_EX_TOOLWINDOW, WS_EX_TOPMOST},
    },
    core::Result,
};

use super::{
    fullscreen::{class_name, ex_style, look, windows_front_to_back},
    window_hook::{DockWindow, window_rect},
};

/// 前面のウィンドウの、ダッシュボードとの関係。
#[derive(Debug, Clone, Copy)]
enum Place {
    /// ダッシュボードの下に隠れている。
    Beneath,
    /// 別のモニターにある、アプリのウィンドウかデスクトップ。
    Elsewhere,
    /// スタートメニューやタスクバーなど。用が済むと、前のウィンドウが前面に戻る。
    Passing,
}

/// 開いている間の、前面のウィンドウの見張り。
#[derive(Debug)]
pub struct FrontWatch {
    /// 開いたときに前面で、利用者がまだほかのアプリに移っていないウィンドウ。
    kept: Option<HWND>,
}

impl FrontWatch {
    /// ダッシュボードを開くときに呼ぶ。
    pub fn start() -> Self {
        Self {
            kept: Some(foreground()),
        }
    }

    /// 次に調べるときは、開いたときから前面のウィンドウでも、移ったものとして扱う。
    pub fn forget(&mut self) {
        self.kept = None;
    }

    /// 利用者が、`dashboard` の下に隠れたウィンドウへ移ったか。前面が変わるたびに呼ぶ。
    pub fn moved_beneath(&mut self, dashboard: &DockWindow) -> Result<bool> {
        let front = foreground();
        let place = place(front, dashboard.0)?;
        log::debug!("前面のウィンドウ: {place:?} {front:?} {self:?}");
        Ok(self.update(front, place))
    }

    fn update(&mut self, front: HWND, place: Place) -> bool {
        match place {
            Place::Beneath => self.kept != Some(front),
            Place::Elsewhere => {
                self.kept = None;
                false
            }
            Place::Passing => false,
        }
    }
}

fn foreground() -> HWND {
    // SAFETY: 引数がなく、HWND を値で返す。
    unsafe { GetForegroundWindow() }
}

fn place(window: HWND, dashboard: HWND) -> Result<Place> {
    // 切り替わる途中では、前面のウィンドウがない。
    if window.is_invalid() {
        return Ok(Place::Passing);
    }
    let look = look(window, window_rect(window)?, &class_name(window));
    if look.desktop {
        return Ok(Place::Elsewhere);
    }
    let windows = windows_front_to_back()?;
    let depth = |wanted| windows.iter().position(|&hwnd| hwnd == wanted);
    // スタートメニューや通知センターは、列挙に出ない。
    let (true, Some(depth), Some(dashboard_depth)) =
        (look.is_shown(), depth(window), depth(dashboard))
    else {
        return Ok(Place::Passing);
    };
    // SAFETY: どちらの HWND も、無効なものを渡してもよい関数。
    let [monitor, dashboard_monitor] =
        [window, dashboard].map(|hwnd| unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL) });
    Ok(if monitor == dashboard_monitor {
        match depth > dashboard_depth {
            true => Place::Beneath,
            false => Place::Passing,
        }
    } else if ex_style(window).contains(WS_EX_TOOLWINDOW)
        || ex_style(window).contains(WS_EX_TOPMOST)
    {
        // タスクバー、ウィンドウの切り替え、範囲の撮影など。
        Place::Passing
    } else {
        Place::Elsewhere
    })
}

#[cfg(test)]
mod tests {
    use super::{Place::*, *};

    const BROWSER: HWND = HWND(1 as _);
    const EDITOR: HWND = HWND(2 as _);
    const START: HWND = HWND(3 as _);

    /// 前面が `BROWSER` のときに開き、`moves` の順に前面が変わったら、それぞれで閉じるか。
    fn closes(moves: &[(HWND, Place)]) -> Vec<bool> {
        let mut watch = FrontWatch {
            kept: Some(BROWSER),
        };
        let moves = moves.iter();
        moves
            .map(|&(front, place)| watch.update(front, place))
            .collect()
    }

    #[test]
    fn coming_back_from_the_start_menu_is_not_a_move() {
        let moves = [(START, Passing), (BROWSER, Beneath)];
        assert_eq!(closes(&moves), [false, false]);
    }

    #[test]
    fn returning_after_using_another_app_is_a_move() {
        let moves = [(EDITOR, Elsewhere), (START, Passing), (BROWSER, Beneath)];
        assert_eq!(closes(&moves), [false, false, true]);
    }

    #[test]
    fn another_hidden_window_is_always_a_move() {
        assert_eq!(closes(&[(EDITOR, Beneath)]), [true]);
        assert_eq!(
            closes(&[(START, Passing), (EDITOR, Beneath)]),
            [false, true]
        );
    }

    #[test]
    fn the_first_window_counts_once_it_is_forgotten() {
        let mut watch = FrontWatch {
            kept: Some(BROWSER),
        };
        assert!(!watch.update(BROWSER, Beneath));
        watch.forget();
        assert!(watch.update(BROWSER, Beneath));
    }
}
