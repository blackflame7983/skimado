//! 起動と配線だけを行う。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod action;
mod advice;
mod app;
mod config;
mod date;
#[cfg(test)]
mod design;
mod events;
mod face;
mod holidays;
mod mcp;
mod picture;
mod platform;
mod plugin;
mod settings;
mod surface;
#[cfg(test)]
mod test_dir;
mod text;
mod theme;
mod ui;
mod widgets;

use std::{
    cell::Cell,
    env, future, panic,
    path::PathBuf,
    process::{self, ExitCode},
    rc::Rc,
    sync::mpsc,
};

use async_channel::Sender;
use gpui::{
    App, AppContext as _, AsyncApp, TitlebarOptions, WindowBackgroundAppearance, WindowKind,
    WindowOptions,
};

use crate::{
    app::AppEvent,
    config::ConfigError,
    platform::{
        appbar, autostart, language, log_file, package, single_instance, tray::Tray, window_hook,
    },
    ui::DockView,
    widgets::source::Source,
};

fn main() -> ExitCode {
    // 設定を読めたら、そこで選んだ言語に変える。
    language::follow(None);
    let mut args = env::args_os().skip(1).peekable();
    let is_flagged = args.next_if(|arg| arg == autostart::FLAG).is_some();
    let is_settings = args.next_if(|arg| arg == "--settings").is_some();
    if args.next_if(|arg| arg == "mcp").is_some() {
        return mcp::run(args.next());
    }
    let page = args.next_if(|arg| is_settings && arg == "--page");
    let source = page.and_then(|_| Source::from_key(args.next()?.to_str()?));
    let config_path = config::path(package::settings_dir(), args);
    if is_settings {
        return settings::run(config_path, source);
    }
    let by_user = !autostart::started_this(is_flagged);
    // ログのファイルは、動いている Skimado のものかもしれない。確認が済むまで触らない。
    match single_instance::acquire(single_instance::DOCK) {
        Ok(true) => log_file::init("skimado"),
        // ドックはもう出ているので、起動した人に見えるものを出す。
        Ok(false) if by_user => return settings::run(config_path, None),
        Ok(false) => {
            eprintln!("{}", text::app::already_running());
            return ExitCode::SUCCESS;
        }
        Err(error) => {
            eprintln!("{}", text::app::single_instance_unknown(&error));
            return ExitCode::FAILURE;
        }
    }
    exit_on_panic(appbar::release);
    appbar::release_stale();
    let exit_code = Rc::new(Cell::new(ExitCode::SUCCESS));

    gpui_platform::application().run({
        let exit_code = exit_code.clone();
        move |cx: &mut App| {
            cx.on_app_quit(|_| {
                appbar::release();
                future::ready(())
            })
            .detach();
            cx.spawn(async move |cx| {
                if let Err(error) = run_dock(config_path, by_user, cx).await {
                    log::error!("ドックを表示できません: {error:#}");
                    exit_code.set(ExitCode::FAILURE);
                    // ウィンドウがないと GPUI は自分では終了しない。
                    // process::exit は Drop を飛ばすので使わない。
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
        }
    });

    // 終了が遅いとき、GPUI の後始末と、そのあとのどちらで待っているかを見分ける。
    log::debug!("GPUI が終わりました");
    exit_code.get()
}

/// パニックしたら、`clean_up` を呼んでからプロセスを終わらせる。
///
/// UI の処理は OS のコールバックの内側で動くので、パニックしても `Drop` までは戻らない。
fn exit_on_panic(clean_up: impl Fn() + Send + Sync + 'static) {
    let report = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        clean_up();
        log::error!("{info}");
        report(info);
        // 予約だけが消えてドックが残ると、最大化したウィンドウと重なる。
        process::exit(101);
    }));
}

async fn run_dock(
    config_path: Result<PathBuf, ConfigError>,
    by_user: bool,
    cx: &mut AsyncApp,
) -> gpui::Result<()> {
    let (events, received) = async_channel::unbounded();
    let (installed, dock) = mpsc::channel();
    let view = cx
        .open_window(window_options(), {
            let events = events.clone();
            move |window, cx| {
                // 受け手は下の recv なので、送信は失敗しない。
                let _ = installed.send(window_hook::install(window, events.clone()));
                cx.new(|cx| DockView::new(events, cx))
            }
        })
        .await?;
    let dock = dock.recv()??;
    show_tray(events.clone(), cx);
    app::run(config_path, by_user, dock, view, (events, received), cx).await;
    Ok(())
}

/// 終了するまで、トレイのアイコンを出す。出せなくても、ドックは動かす。
fn show_tray(events: Sender<AppEvent>, cx: &mut AsyncApp) {
    let tray = Tray::start(move |command| {
        // 受け手がなくなるのは、終了するときだけ。
        let _ = events.try_send(AppEvent::Tray(command));
    });
    let mut tray = match tray {
        Ok(tray) => Some(tray),
        Err(error) => {
            log::error!("トレイのアイコンを出せません: {error}");
            return;
        }
    };
    cx.update(|cx| {
        cx.on_app_quit(move |_| {
            drop(tray.take());
            future::ready(())
        })
        .detach();
    });
}

/// 位置は `DockWindow::show_at` が決める。それまで表示しない。
fn window_options() -> WindowOptions {
    WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some("Skimado".into()),
            appears_transparent: true,
            ..Default::default()
        }),
        focus: false,
        show: false,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        // ドックは常に非アクティブなので、既定の約 30 fps の制限を外す。
        inactive_frame_interval: None,
        // ダッシュボードが滑り出る間、まだ覆っていない所に、下のウィンドウを見せる。
        window_background: WindowBackgroundAppearance::Transparent,
        ..Default::default()
    }
}
