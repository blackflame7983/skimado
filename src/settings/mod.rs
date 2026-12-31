//! 設定画面。`--settings` を付けて起動した、ドックとは別のプロセスで動く。
//!
//! `gpui-kit` を使うのは、ここだけ。ドックとのやり取りは、設定ファイルだけで行う。

mod about;
mod assistant;
mod board;
mod button;
mod calendars;
mod changed;
mod chooser;
mod drag;
mod dropped;
mod entry;
mod finger;
mod fonts;
mod general;
mod look;
mod mini;
mod page;
mod parts;
mod picture;
mod plugins;
mod preview;
pub mod style;
mod symbols;
#[cfg(test)]
mod tests;
mod themes;
mod tile;
mod update;
mod view;
mod whole;

use std::{cell::Cell, path::PathBuf, process::ExitCode, rc::Rc};

use async_channel::Sender;
use gpui::{
    App, AppContext as _, AsyncApp, KeyBinding, PlatformInput, TitlebarOptions, WindowBounds,
    WindowOptions, px, size,
};

use self::{
    finger::Finger,
    view::{Paste, Redo, Settings, Undo},
};
use crate::{
    config::{ConfigError, ConfigFile},
    platform::{
        key_recorder::Pressed,
        log_file,
        settings_window::{self, WindowEvent},
        single_instance,
    },
    text,
    widgets::source::Source,
};

/// 画面の外から届く知らせ。
#[derive(Debug)]
enum Event {
    Window(WindowEvent),
    /// 設定ファイルが変わったかもしれない。この画面が書いたときにも届く。
    FileChanged,
    /// ホットキーか、ボタンの送るキーを決めるためのキーが押された。
    Pressed(Pressed),
}

/// 設定画面を出し、閉じられるまで動かす。もう動いていれば、それを手前に出す。
///
/// `source` があれば、それを決めるページを見せる。
pub fn run(config_path: Result<PathBuf, ConfigError>, source: Option<Source>) -> ExitCode {
    match single_instance::acquire(single_instance::SETTINGS) {
        Ok(true) => log_file::init("settings"),
        Ok(false) => {
            settings_window::show_running(source.map(|source| source as usize));
            return ExitCode::SUCCESS;
        }
        Err(error) => {
            eprintln!("{}", text::app::single_instance_unknown(&error));
            return ExitCode::FAILURE;
        }
    }
    crate::exit_on_panic(|| {});
    let path = match config_path {
        Ok(path) => path,
        Err(error) => {
            log::error!("設定画面を出せません: {error}");
            return ExitCode::FAILURE;
        }
    };
    let exit_code = Rc::new(Cell::new(ExitCode::SUCCESS));
    let application = gpui_platform::application().with_assets(gpui_kit::assets::Assets);
    application.run({
        let exit_code = exit_code.clone();
        move |cx: &mut App| {
            gpui_kit::init(cx);
            gpui_kit::component::set_locale(text::language().key());
            style::apply(cx);
            cx.bind_keys([
                KeyBinding::new("ctrl-z", Undo, None),
                KeyBinding::new("ctrl-y", Redo, None),
                KeyBinding::new("ctrl-shift-z", Redo, None),
                KeyBinding::new("ctrl-v", Paste, None),
            ]);
            cx.on_window_closed(|cx, _| cx.quit()).detach();
            cx.spawn(async move |cx| {
                if let Err(error) = show(path, source, cx).await {
                    log::error!("設定画面を出せません: {error:#}");
                    exit_code.set(ExitCode::FAILURE);
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
        }
    });
    exit_code.get()
}

async fn show(path: PathBuf, source: Option<Source>, cx: &mut AsyncApp) -> gpui::Result<()> {
    let (events, received) = async_channel::unbounded();
    let opening = cx.update(|cx| {
        let (events, path) = (events.clone(), path.clone());
        gpui_kit::open_window(window_options(cx), cx, move |window, cx| {
            let touched = send(events.clone(), Event::Window);
            if let Err(error) = settings_window::install(window, style::SIDE_HEX, touched) {
                log::warn!("指の操作を受け取れません: {error}");
            }
            let settings = cx.new(|cx| Settings::new(path, events, window, cx));
            if let Some(source) = source {
                settings.update(cx, |settings, cx| {
                    settings.turn_to_source(source, window, cx)
                });
            }
            let closing = settings.downgrade();
            window.on_window_should_close(cx, move |window, cx| {
                // 文字は、欄を離れたときに書く。書いたまま閉じると、その前に終わってしまう。
                let may_close = closing.update(cx, |settings, cx| settings.may_close(window, cx));
                may_close.unwrap_or(true)
            });
            settings
        })
    });
    let (window, settings) = opening.await?;
    let watch = cx.background_spawn(async move {
        let changed = send(events, |_| Event::FileChanged);
        ConfigFile::new(path).watch(changed)
    });
    let _watch = watch
        .await
        .inspect_err(|error| log::error!("設定を読み直すスレッドを作れません: {error}"));

    let mut finger = Finger::default();
    while let Ok(event) = received.recv().await {
        log::debug!("{event:?}");
        let handled = window.update(cx, |_, window, cx| match event {
            Event::Window(WindowEvent::Touch(sample)) => {
                let touch = sample.to_event(window.scale_factor());
                let settings = settings.read(cx);
                let knob = settings.knob_at(touch.position, cx);
                let is_still = settings.is_still();
                for touch in finger.follow(touch, sample.primary, knob, is_still) {
                    window.dispatch_event(PlatformInput::Touch(touch), cx);
                }
            }
            event => settings.update(cx, |settings, cx| settings.receive(event, window, cx)),
        });
        if handled.is_err() {
            break;
        }
    }
    Ok(())
}

/// 受け取ったものを、`Event` にして送る関数。
fn send<T>(events: Sender<Event>, wrap: impl Fn(T) -> Event) -> impl Fn(T) {
    move |value| {
        // 受け手がなくなるのは、終了するときだけ。
        let _ = events.try_send(wrap(value));
    }
}

fn window_options(cx: &App) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::centered(None, size(px(1040.), px(760.)), cx)),
        window_min_size: Some(size(px(760.), px(560.))),
        titlebar: Some(TitlebarOptions {
            title: Some(text::app::settings_title().into()),
            ..Default::default()
        }),
        ..Default::default()
    }
}
