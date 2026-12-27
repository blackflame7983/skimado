//! 実行: `cargo test --test work_area -- --ignored --nocapture`（Skimado を終了してから。画面が動く）
//!
//! 設定を保存すると作業領域が変わり、ドックがどう終わっても起動前の値に戻ることを、実機で
//! 確かめる。ダッシュボードの開閉では変わらないことと、縁を引くと離したときに1回だけ変わること、
//! 触れてドックに当たる範囲、全画面のウィンドウとの重なり順も見る。
//! 倍率 100% のタッチモニターがつながっている必要がある。

#![allow(unsafe_code, reason = "作業領域を読み、ドックへメッセージを送るため")]

use std::{
    env, fs,
    os::windows::process::CommandExt as _,
    path::{Path, PathBuf},
    process::{self, Child, Command, Stdio},
    sync::{Mutex, PoisonError},
    thread::sleep,
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, RECT, WPARAM},
        Graphics::Gdi::{
            EnumDisplayMonitors, GetMonitorInfoW, GetWindowRgnBox, HDC, HMONITOR,
            MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromWindow, RGN_ERROR,
        },
        System::Threading::CREATE_NO_WINDOW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, FindWindowW, GetWindowRect, GetWindowThreadProcessId,
            HWND_NOTOPMOST, HWND_TOPMOST, PostMessageW, SW_SHOWNOACTIVATE, SWP_NOACTIVATE,
            SWP_NOMOVE, SWP_NOSIZE, SetWindowPos, ShowWindow, WM_APP, WM_HOTKEY, WM_LBUTTONDOWN,
            WM_LBUTTONUP, WM_MOUSEMOVE, WS_EX_NOACTIVATE, WS_POPUP, WindowFromPoint,
        },
    },
    core::{BOOL, Result, w},
};

const ROUNDS: usize = 5;
const LIMIT: Duration = Duration::from_secs(1);

// `src/platform/window_hook.rs` と同じ値。
const WM_TEST_PANIC: u32 = WM_APP + 1;
const WM_TEST_QUIT: u32 = WM_APP + 2;

/// `src/platform/hotkey.rs` と同じ値。
const DASHBOARD_HOTKEY: usize = 1;

/// ドックは同時に1つしか動かないので、テストも1つずつ動かす。
static TURN: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Copy)]
enum Ending {
    /// トレイの「終了」。
    Quit,
    Panic,
    Kill,
}

#[test]
#[ignore = "実際に作業領域を動かす"]
fn work_areas_return_however_the_dock_ends() {
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let before = work_areas();
    // 強制終了は予約の記録を残すので、最後にしない。
    for (ending, exit_code) in [(Ending::Kill, 1), (Ending::Panic, 101), (Ending::Quit, 0)] {
        for (round, open) in (1..=ROUNDS).flat_map(|round| [(round, false), (round, true)]) {
            // 利用者の設定を読まず、なければ作ることもしない。
            let mut dock = Dock::start(Path::new("src/config/example.toml"));
            wait_until(Duration::from_secs(10), || work_areas() != before)
                .expect("ドックが作業領域を予約しない");
            // 起動の処理が続いている間は、戻るのが遅い。ふだんの終わり方を測る。
            sleep(Duration::from_millis(500));
            if open {
                dock.toggle_dashboard();
                wait_until(LIMIT, || dock.visible() == dock.screen())
                    .expect("ダッシュボードが開かない");
            }

            let ended = Instant::now();
            dock.end(ending);
            wait_until(LIMIT, || work_areas() == before).expect("作業領域が1秒以内に戻らない");
            let time = ended.elapsed().as_millis();
            println!("{ending:?} {round}回目、ダッシュボード={open}: {time} ms");

            let status = dock.0.wait().expect("ドックの終了を待てない");
            assert_eq!(status.code(), Some(exit_code), "想定した終わり方ではない");
            assert_eq!(work_areas(), before, "終了したあとで作業領域が変わった");
        }
    }
}

#[test]
#[ignore = "サブモニターを数秒覆う"]
fn the_dashboard_fills_the_screen_and_leaves_the_work_area_alone() {
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let before = work_areas();
    let mut dock = Dock::start(Path::new("src/config/example.toml"));
    wait_until(Duration::from_secs(10), || dock.is_on_top()).expect("ドックが現れない");
    let (strip, screen, reserved) = (dock.visible(), dock.screen(), work_areas());
    // 例の設定では、ドックは下端にある。
    let outside = (screen.left..screen.right)
        .step_by(97)
        .flat_map(|x| [screen.top, strip.top - 1].map(|y| POINT { x, y }));

    for _ in 0..ROUNDS {
        assert!(
            !outside.clone().any(|point| dock.is_at(point)),
            "閉じているのに、帯の外に触れるとドックに当たる"
        );
        dock.toggle_dashboard();
        wait_until(LIMIT, || dock.visible() == screen).expect("モニターいっぱいに広がらない");
        assert!(outside.clone().all(|point| dock.is_at(point)));
        assert_eq!(work_areas(), reserved, "開くと、作業領域が変わった");
        dock.toggle_dashboard();
        wait_until(LIMIT, || dock.visible() == strip).expect("元の帯に戻らない");
        assert_eq!(work_areas(), reserved, "閉じると、作業領域が変わった");
    }

    dock.end(Ending::Quit);
    wait_until(LIMIT, || work_areas() == before).expect("作業領域が1秒以内に戻らない");
    dock.0.wait().expect("ドックの終了を待てない");
}

#[test]
#[ignore = "実際に作業領域を動かす"]
fn saving_the_config_changes_the_thickness() {
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let config = Config::new();
    let before = work_areas();
    let reserved = || -> i32 {
        let bottoms = before.iter().zip(work_areas());
        bottoms
            .map(|(before, now)| before.bottom - now.bottom)
            .sum()
    };

    config.write("thickness = 240");
    let mut dock = Dock::start(&config.0);
    wait_until(Duration::from_secs(10), || reserved() == 240).expect("240 px を予約しない");
    config.write("thickness = 300");
    wait_until(LIMIT, || reserved() == 300).expect("300 px に広がらない");
    config.write("thickness = 1");
    sleep(LIMIT);
    assert_eq!(reserved(), 300, "読めない設定で、配置が変わった");
    config.write("thickness = 240");
    wait_until(LIMIT, || reserved() == 240).expect("240 px に戻らない");

    dock.end(Ending::Quit);
    wait_until(LIMIT, || work_areas() == before).expect("作業領域が1秒以内に戻らない");
    dock.0.wait().expect("ドックの終了を待てない");
}

#[test]
#[ignore = "実際に作業領域を動かす"]
fn dragging_the_edge_changes_the_thickness_once() {
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let config = Config::new();
    let before = work_areas();
    for has_dashboard in [true, false] {
        config.write_with("thickness = 240 # 縁を引く前", has_dashboard);
        let mut dock = Dock::start(&config.0);
        wait_until(Duration::from_secs(10), || {
            dock.is_on_top() && work_areas() != before
        })
        .expect("ドックが現れないか、作業領域を予約しない");
        // 起動の処理が続いている間は、配置が変わることがある。
        sleep(Duration::from_millis(500));
        for (length, thickness) in [(60, 300), (-100, 200)] {
            drag_the_edge(&dock, length, thickness, has_dashboard);
            let written = fs::read_to_string(&config.0).expect("設定を読めない");
            let line = format!("thickness = {thickness} # 縁を引く前");
            assert!(written.contains(&line), "{written}");
        }
        dock.end(Ending::Quit);
        wait_until(LIMIT, || work_areas() == before).expect("作業領域が1秒以内に戻らない");
        dock.0.wait().expect("ドックの終了を待てない");
    }
}

/// 縁を `length` だけ引き、離したときに1回だけ `thickness` になることを確かめる。
fn drag_the_edge(dock: &Dock, length: i32, thickness: i32, has_dashboard: bool) {
    let (strip, screen, reserved) = (dock.visible(), dock.screen(), work_areas());
    // ダッシュボードがなければ、引き始めるまでは、ウィンドウもドックの帯だけ。
    let shift = strip.top - screen.top;
    let (x, start) = (900, 8);
    let first = if has_dashboard { shift + start } else { start };
    dock.mouse(WM_MOUSEMOVE, false, x, first);
    sleep(Duration::from_millis(50));
    dock.mouse(WM_LBUTTONDOWN, true, x, first);
    sleep(Duration::from_millis(100));
    assert_eq!(dock.visible(), strip, "押しただけで、帯の外まで広がった");
    // 初めの 2 px は、引いた長さに数えない。
    let slack = 2 * length.signum();
    dock.mouse(WM_MOUSEMOVE, true, x, first - slack);
    wait_until(LIMIT, || dock.visible() == screen).expect("線を描く広さにならない");
    for step in 1..=10 {
        let y = shift + start - slack - length * step / 10;
        dock.mouse(WM_MOUSEMOVE, true, x, y);
        sleep(Duration::from_millis(16));
    }
    assert_eq!(work_areas(), reserved, "引いている間に、作業領域が変わった");

    let released = Instant::now();
    dock.mouse(WM_LBUTTONUP, false, x, shift + start - slack - length);
    wait_until(LIMIT, || work_areas() != reserved).expect("離しても、作業領域が変わらない");
    let time = released.elapsed().as_millis();
    let changed = work_areas();
    println!("{length} px、ダッシュボード={has_dashboard}: 離してから {time} ms");
    let expected = RECT {
        top: screen.bottom - thickness,
        ..screen
    };
    wait_until(LIMIT, || dock.visible() == expected).expect("新しい厚さの帯にならない");
    // 書いた設定を読み直しても、もう一度は変わらない。
    let since = Instant::now();
    while since.elapsed() < Duration::from_millis(800) {
        assert_eq!(work_areas(), changed, "離したあとに、もう一度変わった");
        sleep(Duration::from_millis(5));
    }
}

#[test]
#[ignore = "サブモニターを数秒覆う"]
fn the_dock_gives_way_to_a_full_screen_window() {
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let before = work_areas();
    let config = Config::new();
    config.write("thickness = 240");
    let mut dock = Dock::start(&config.0);
    wait_until(Duration::from_secs(10), || dock.is_on_top()).expect("ドックが現れない");

    let full_screen = FullScreen::show(&dock);
    wait_until(LIMIT, || !dock.is_on_top()).expect("全画面のウィンドウに譲らない");
    config.write("thickness = 300");
    assert!(
        wait_until(LIMIT, || dock.is_on_top()).is_none(),
        "設定を保存すると、前に出た"
    );
    let reserved = work_areas();
    dock.toggle_dashboard();
    wait_until(LIMIT, || dock.is_on_top()).expect("ダッシュボードが、全画面の前に出ない");
    dock.toggle_dashboard();
    wait_until(LIMIT, || !dock.is_on_top()).expect("ダッシュボードを閉じても、譲らない");
    assert_eq!(work_areas(), reserved, "譲ると、作業領域が変わった");
    drop(full_screen);
    wait_until(LIMIT, || dock.is_on_top()).expect("全画面が終わっても戻らない");

    dock.end(Ending::Quit);
    wait_until(LIMIT, || work_areas() == before).expect("作業領域が1秒以内に戻らない");
    dock.0.wait().expect("ドックの終了を待てない");
}

/// 開けるダッシュボードがある、試験用の設定ファイル。破棄すると消える。
struct Config(PathBuf);

impl Config {
    fn new() -> Self {
        let name = format!("skimado-work-area-{}.toml", process::id());
        Self(env::temp_dir().join(name))
    }

    fn write(&self, dock: &str) {
        self.write_with(dock, true);
    }

    fn write_with(&self, dock: &str, has_dashboard: bool) {
        let mut pages = "[[pages]]\nid = \"main\"\n".to_owned();
        if has_dashboard {
            pages.push_str("[[dashboard.pages]]\nid = \"board\"\n");
        }
        let text = format!("version = 1\n[dock]\n{dock}\n{pages}");
        fs::write(&self.0, text).expect("設定を書けない");
    }
}

impl Drop for Config {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// ドックのモニター全体を覆う、活性化しないウィンドウ。
struct FullScreen(HWND);

impl FullScreen {
    fn show(dock: &Dock) -> Self {
        let screen = dock.screen();
        // SAFETY: クラス名は、Windows が持つクラスの定数。
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_NOACTIVATE,
                w!("Edit"),
                None,
                WS_POPUP,
                screen.left,
                screen.top,
                screen.right - screen.left,
                screen.bottom - screen.top,
                None,
                None,
                None,
                None,
            )
            .expect("全画面のウィンドウを作れない");
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            // 活性化しない窓は、利用者が最大化した窓の後ろに出ることがある。後ろの全画面には、ドックは
            // 譲らない。一度だけ最前面にすると、ふつうの窓のいちばん手前に出る。
            for order in [HWND_TOPMOST, HWND_NOTOPMOST] {
                let keep = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE;
                SetWindowPos(hwnd, Some(order), 0, 0, 0, 0, keep)
                    .expect("全画面のウィンドウを手前に出せない");
            }
            Self(hwnd)
        }
    }
}

impl Drop for FullScreen {
    fn drop(&mut self) {
        // SAFETY: 同じスレッドで作ったウィンドウ。
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

struct Dock(Child);

impl Dock {
    fn start(config: &Path) -> Self {
        Self(
            Command::new(env!("CARGO_BIN_EXE_skimado"))
                .arg("--config")
                .arg(config)
                .creation_flags(CREATE_NO_WINDOW.0)
                .stderr(Stdio::null())
                .spawn()
                .expect("ドックを起動できない"),
        )
    }

    fn end(&mut self, ending: Ending) {
        match ending {
            Ending::Quit => self.post(WM_TEST_QUIT, 0),
            Ending::Panic => self.post(WM_TEST_PANIC, 0),
            Ending::Kill => self.0.kill().expect("ドックを止められない"),
        }
    }

    /// ホットキーを押したときと同じ通知を送る。実際のキーは送らない。
    fn toggle_dashboard(&self) {
        self.post(WM_HOTKEY, DASHBOARD_HOTKEY);
    }

    fn post(&self, message: u32, wparam: usize) {
        // SAFETY: 受け取り先は自分で起動したドックで、ポインターを渡さない。
        unsafe { PostMessageW(Some(self.window()), message, WPARAM(wparam), LPARAM(0)) }
            .expect("ドックへ送れない");
    }

    /// マウスの通知を送る。実際のカーソルは動かさない。位置は、ウィンドウの左上から数える。
    fn mouse(&self, message: u32, is_held: bool, x: i32, y: i32) {
        let position = LPARAM(((y as isize) << 16) | x as isize);
        let held = WPARAM(is_held.into());
        // SAFETY: 受け取り先は自分で起動したドックで、ポインターを渡さない。
        unsafe { PostMessageW(Some(self.window()), message, held, position) }
            .expect("ドックへ送れない");
    }

    /// ドックのウィンドウのうち、見えて、触れられる範囲。
    fn visible(&self) -> RECT {
        visible(self.window()).expect("ドックの位置がわからない")
    }

    /// `point` に触れると、ドックに当たるか。
    fn is_at(&self, point: POINT) -> bool {
        // SAFETY: 値だけを渡す。
        unsafe { WindowFromPoint(point) == self.window() }
    }

    /// ドックのモニター全体。
    fn screen(&self) -> RECT {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: info は cbSize どおりの大きさ。
        unsafe {
            let monitor = MonitorFromWindow(self.window(), MONITOR_DEFAULTTONULL);
            GetMonitorInfoW(monitor, &mut info)
        }
        .ok()
        .expect("ドックのモニターがわからない");
        info.rcMonitor
    }

    /// ドックの中央に見えているのが、ドック自身か。
    fn is_on_top(&self) -> bool {
        // SAFETY: クラス名とタイトルは NUL で終わる定数。
        let Ok(hwnd) = (unsafe { FindWindowW(w!("Zed::Window"), w!("Skimado")) }) else {
            return false;
        };
        visible(hwnd).is_ok_and(|rect| {
            let center = POINT {
                x: (rect.left + rect.right) / 2,
                y: (rect.top + rect.bottom) / 2,
            };
            // SAFETY: 値だけを渡す。
            unsafe { WindowFromPoint(center) == hwnd }
        })
    }

    fn window(&self) -> HWND {
        // SAFETY: クラス名とタイトルは NUL で終わる定数。
        let hwnd = unsafe { FindWindowW(w!("Zed::Window"), w!("Skimado")) }
            .expect("ドックのウィンドウがない");
        let mut owner = 0;
        // SAFETY: 書き込み先はローカル変数。
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut owner)) };
        assert_eq!(owner, self.0.id(), "別のプロセスのドックが動いている");
        hwnd
    }
}

impl Drop for Dock {
    fn drop(&mut self) {
        // すでに終わっていれば何もしない。
        let _ = self.0.kill();
    }
}

/// `hwnd` の見える範囲。絞っていなければ、ウィンドウ全体。
fn visible(hwnd: HWND) -> Result<RECT> {
    let (mut window, mut region) = (RECT::default(), RECT::default());
    // SAFETY: 書き込み先はローカル変数。
    let kind = unsafe {
        GetWindowRect(hwnd, &mut window)?;
        GetWindowRgnBox(hwnd, &mut region)
    };
    if kind == RGN_ERROR {
        return Ok(window);
    }
    Ok(RECT {
        left: window.left + region.left,
        top: window.top + region.top,
        right: window.left + region.right,
        bottom: window.top + region.bottom,
    })
}

fn wait_until(limit: Duration, done: impl Fn() -> bool) -> Option<()> {
    let start = Instant::now();
    while start.elapsed() < limit {
        if done() {
            return Some(());
        }
        sleep(Duration::from_millis(1));
    }
    None
}

/// つながっているすべてのモニターの `rcWork`。
fn work_areas() -> Vec<RECT> {
    unsafe extern "system" fn push(monitor: HMONITOR, _: HDC, _: *mut RECT, areas: LPARAM) -> BOOL {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: info は cbSize どおりの大きさ。areas は下の呼び出しが渡した Vec を指す。
        unsafe {
            if GetMonitorInfoW(monitor, &mut info).as_bool() {
                (*(areas.0 as *mut Vec<RECT>)).push(info.rcWork);
            }
        }
        true.into()
    }

    let mut areas = Vec::new();
    // SAFETY: push は呼び出しの間だけ呼ばれ、areas はその間生きている。
    unsafe { EnumDisplayMonitors(None, None, Some(push), LPARAM(&raw mut areas as isize)) }
        .ok()
        .expect("モニターを列挙できない");
    areas
}
