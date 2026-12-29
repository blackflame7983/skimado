//! 「AI からの変更」の行。AI を、MCP でつなぐためのコマンドを渡す。

use std::path::Path;

use gpui::{ClipboardItem, Context, Div, IntoElement as _, SharedString, Styled as _, Window, px};

use super::{
    parts::{self, pressable, switch},
    plugins::Feature,
    view::{Field, Settings},
};
use crate::{
    config::{self, Change},
    platform::package,
};

/// つなげる AI。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Client {
    ClaudeCode,
    Codex,
}

impl Client {
    fn name(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
        }
    }

    /// `exe` の Skimado をつなぐコマンド。`config` は、設定ファイルがいつもの場所にないときだけ渡す。
    ///
    /// `--` で始まる引数は使わない。PowerShell は、`.ps1` で入った Codex に渡す前に、区切りの `--` を消す。
    fn command(self, exe: &str, config: Option<&str>) -> String {
        let add = match self {
            // 何も書かないと、今のフォルダーだけで使えるようになる。
            Self::ClaudeCode => "claude mcp add --scope user skimado",
            Self::Codex => "codex mcp add skimado",
        };
        let config = config
            .map(|config| format!(" \"{config}\""))
            .unwrap_or_default();
        format!("{add} \"{exe}\" mcp{config}")
    }
}

/// `path` の設定を使う Skimado を、`client` につなぐコマンド。
fn command(client: Client, path: &Path) -> Option<String> {
    let exe = package::lasting_exe()?;
    let usual = config::path(package::settings_dir(), []).ok();
    let config = (usual.as_deref() != Some(path)).then(|| path.to_string_lossy());
    Some(client.command(&exe.to_string_lossy(), config.as_deref()))
}

impl Settings {
    pub fn assistant_row(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        const NAME: &str = "AI からの変更";
        let is_on = self.config.assistant;
        let toggle = switch(
            NAME,
            is_on,
            |settings, is_on, window, cx| {
                let change = Change::Assistant(is_on);
                if settings.change(Field::Assistant, change, window, cx) && is_on {
                    // つなぐコマンドを見せる。
                    settings.explained = Some(Field::Assistant);
                }
            },
            window,
            cx,
        );
        let clients = is_on.then_some([Client::ClaudeCode, Client::Codex]);
        let clients = clients.into_iter().flatten();
        let feature = Feature {
            field: Field::Assistant,
            name: NAME,
            note: "Claude Code や Codex に「作業用に並べて」「夜の海の色にして」のように頼めます。\
                   変わると、ドックに「元に戻す」が出ます。",
            toggle: toggle.into_any_element(),
            facts: vec![
                (
                    "必要なこと",
                    "オンにすると出るコマンドで、使う AI を1回だけつなぎます。つないだあとは、AI の\
                     新しい会話から使えます",
                ),
                (
                    "見せるもの",
                    "ページの名前、タイルの並びと設定、ボタンの名前と開くものの種類、色とテーマ、保存した\
                     テーマの名前、入っているアプリの名前。予定、カレンダーの名前と URL、ボタンが開く\
                     場所、送るキーは見せません",
                ),
                (
                    "外へ送るもの",
                    "Skimado からはありません。AI に見せたものは、その AI の会社に届きます",
                ),
                (
                    "戻し方",
                    "ドックに 15 秒出る「元に戻す」か、この画面の左下の「元に戻す」。左下からは、\
                     24 時間以内のものを、1回分ずつ戻せます",
                ),
            ],
            more: clients
                .map(|client| self.connect(client, window, cx))
                .collect(),
            guide: None,
        };
        self.feature_row(feature, window, cx)
    }

    /// `client` をつなぐコマンドを、写すボタンの行。
    fn connect(&self, client: Client, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let is_copied = self.copied == Some(client);
        let (label, note) = match is_copied {
            true => ("コピーしました", "ターミナルに貼り付けて、実行してください"),
            false => ("コマンドをコピー", "ターミナルで実行します"),
        };
        let id = SharedString::from(format!("copy-{}", client.name()));
        let face = parts::face(id.clone(), label);
        let title = format!("{} につなぐ", client.name());
        let name = format!("{title} {label}");
        let copy = pressable(id, name, face.min_w(px(140.)).justify_center(), window, cx).on_click(
            cx.listener(move |settings, _, _, cx| {
                if let Some(command) = command(client, settings.path()) {
                    cx.write_to_clipboard(ClipboardItem::new_string(command));
                    settings.copied = Some(client);
                    cx.notify();
                }
            }),
        );
        parts::row(title, Some(note.into()), None, copy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_survives_any_shell() {
        let exe = r"C:\Users\a b\Skimado\skimado.exe";
        assert_eq!(
            Client::ClaudeCode.command(exe, None),
            r#"claude mcp add --scope user skimado "C:\Users\a b\Skimado\skimado.exe" mcp"#
        );
        assert_eq!(
            Client::Codex.command(exe, Some(r"D:\c d.toml")),
            r#"codex mcp add skimado "C:\Users\a b\Skimado\skimado.exe" mcp "D:\c d.toml""#
        );
        for client in [Client::ClaudeCode, Client::Codex] {
            let command = client.command(exe, None);
            // PowerShell が消す。
            assert!(!command.contains(" -- "), "{command}");
        }
    }
}
