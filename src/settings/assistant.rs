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
    text,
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
        let is_on = self.config.assistant;
        let toggle = switch(
            text::assistant::title(),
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
            name: text::assistant::title(),
            note: text::assistant::intro(),
            toggle: toggle.into_any_element(),
            facts: vec![
                (text::assistant::need(), text::assistant::need_note()),
                (text::assistant::shown(), text::assistant::shown_note()),
                (text::assistant::sent(), text::assistant::sent_note()),
                (text::assistant::undo(), text::assistant::undo_note()),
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
            true => (text::assistant::copied(), text::assistant::copied_note()),
            false => (text::assistant::copy(), text::assistant::copy_note()),
        };
        let id = SharedString::from(format!("copy-{}", client.name()));
        let face = parts::face(id.clone(), label);
        let title = text::assistant::connect(client.name());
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
