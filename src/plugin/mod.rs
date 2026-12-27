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

use skimado_plugin::Message;

use crate::config::Plugin;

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
        Some(Message::Problem(problem)) => Err(problem),
        _ => Err("追加機能を確かめられませんでした".into()),
    }
}

/// 起動できない理由。
fn reason(error: io::Error) -> String {
    match error.kind() {
        ErrorKind::NotFound => "追加機能のファイルが見つかりません".into(),
        _ => format!("追加機能を起動できません: {error}"),
    }
}
