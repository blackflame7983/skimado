//! 追加機能。別のプログラムとして動かし、データだけを受け取る。描くのはドック。
//!
//! 落ちても固まっても、ドックと予約した作業領域には影響しない。

pub mod agents;
pub mod fill;
pub mod music;
pub mod process;

use std::{
    env,
    io::{self, ErrorKind},
    process::Command,
};

use skimado_plugin::{Message, Problem};

use crate::{config::Plugin, text};

/// `plugin` を動かすコマンド。本体と同じフォルダーに置く。
fn command(plugin: Plugin) -> io::Result<Command> {
    let file = match plugin {
        Plugin::AmazonMusic => "skimado-amazon-music.exe",
        Plugin::ClaudeCode => "skimado-claude-code.exe",
        Plugin::Codex => "skimado-codex.exe",
        Plugin::Orca => "skimado-orca.exe",
        Plugin::T3Code => "skimado-t3-code.exe",
    };
    Ok(process::hidden(env::current_exe()?.with_file_name(file)))
}

/// `plugin` を使えるかを確かめる。要る許可がまだなら、Windows の画面が出て、選ぶまで戻らない。
///
/// `Err` は、利用者に見せる文。
pub fn check(plugin: Plugin) -> Result<(), String> {
    let output = command(plugin)
        .and_then(|mut command| command.arg("check").output())
        .map_err(reason)?;
    if output.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&output.stdout);
    match said.lines().find_map(|line| Message::parse(line).ok()) {
        Some(Message::Problem(problem)) => Err(explain(plugin, problem)),
        _ => Err(text::plugin::unverified().into()),
    }
}

/// `plugin` が知らせた `problem` を、利用者に見せる文にする。
fn explain(plugin: Plugin, problem: Problem) -> String {
    let text = match (problem, plugin) {
        (Problem::Other(reason), _) => return reason,
        (Problem::Missing, Plugin::ClaudeCode) => text::plugin::claude_missing(),
        (Problem::Missing, Plugin::Codex) => text::plugin::codex_missing(),
        (Problem::Missing, Plugin::Orca) => text::plugin::orca_missing(),
        (Problem::Missing, Plugin::T3Code) => text::plugin::t3_missing(),
        (Problem::Unreadable, Plugin::ClaudeCode) => text::plugin::claude_unreadable(),
        (Problem::Unreadable, Plugin::Codex) => text::plugin::codex_unreadable(),
        (Problem::Unreadable, Plugin::Orca) => text::plugin::orca_unreadable(),
        (Problem::Unreadable, Plugin::T3Code) => text::plugin::t3_unreadable(),
        (Problem::Stopped, Plugin::T3Code) => text::plugin::t3_stopped(),
        (Problem::Denied, Plugin::AmazonMusic) => text::plugin::amazon_denied(),
        // ほかの組み合わせは、送ってこない。
        _ => text::plugin::unverified(),
    };
    text.into()
}

/// 起動できない理由。
fn reason(error: io::Error) -> String {
    match error.kind() {
        ErrorKind::NotFound => text::plugin::file_missing().into(),
        _ => text::plugin::launch_failed(&error),
    }
}
