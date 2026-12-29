//! AI に渡す道具。

use std::{ops::RangeInclusive, path::Path};

use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};

use super::{
    guide,
    layout::{self, Context},
    look,
    options::OPENS,
    revision,
};
use crate::{
    config::{
        self, ConfigError, IconStyle, Kind, Look, Material, ThemeFolder,
        trace::{self, Touched},
    },
    platform::{
        apps::{self, App},
        monitors,
    },
    widgets::items::ADDABLE,
};

const OFF: &str = "AI からの変更は、オフになっています。Skimado の設定の「追加機能」で、「AI からの変更」を\
                   オンにするよう、利用者に頼んでください";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Guide,
    Layout,
    Apps,
    ChangeLayout,
    Look,
    ChangeLook,
    Undo,
}

const TOOLS: [Tool; 7] = [
    Tool::Guide,
    Tool::Layout,
    Tool::Apps,
    Tool::ChangeLayout,
    Tool::Look,
    Tool::ChangeLook,
    Tool::Undo,
];

impl Tool {
    fn name(self) -> &'static str {
        match self {
            Self::Guide => "get_layout_guide",
            Self::Layout => "get_layout",
            Self::Apps => "list_apps",
            Self::ChangeLayout => "change_layout",
            Self::Look => "get_look",
            Self::ChangeLook => "change_look",
            Self::Undo => "undo_change",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Guide => "並べ方の手引きを読む",
            Self::Layout => "今の並びを読む",
            Self::Apps => "入っているアプリの名前を調べる",
            Self::ChangeLayout => "並びを変える",
            Self::Look => "今の見た目を読む",
            Self::ChangeLook => "色とテーマを変える",
            Self::Undo => "最後の変更を元に戻す",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::Guide => {
                "Skimado のドックとダッシュボードに、タイルをどう並べると使いやすいかの手引き。タイルの種類、\
                 ちょうどよい大きさ、目的ごとの並べ方、変えるときの手順が書いてある。並びを変える前に、1回読む。\
                 スキル arrange-dock-tiles を読んだなら、同じものなので要らない。"
            }
            Self::Layout => {
                "Skimado の、今のページとタイルの並びを JSON で返す。change_layout に渡す revision と、タイルの\
                 名前（tile）は、ここから取る。not_shown は、タイルが小さくて見えていないもの。empty_cells は、\
                 空いているマスの数。not_set_up は、利用者の支度がまだで、置いても中身の出ない種類。ボタンの\
                 opens の app、file_or_link、keys は、行き先の種類だけを見せたもの。行き先は、正しく付いている。"
            }
            Self::Apps => {
                "この PC に入っているアプリの名前の一覧。アプリを開くボタンを足すときに、名前を確かめる。"
            }
            Self::ChangeLayout => {
                "Skimado のタイルの並びを変える。すぐに利用者の画面に出る。1つの頼みは、1回にまとめる。\
                 pages には、変えるページだけを書き、そのページに残すタイルを全部並べる。並べ忘れたタイルがあると\
                 断るので、黙って消えることはない。おすすめの大きさと並びに任せるなら、arrange を true にする。"
            }
            Self::Look => {
                "Skimado の、今の色、質感、角の丸みと、選べるテーマを JSON で返す。change_look に渡す revision は、\
                 ここから取る。seen_colors は、実際に画面に出る色。"
            }
            Self::ChangeLook => {
                "Skimado の色とテーマを変える。すぐに利用者の画面に出る。書いたものだけが変わる。save_as は、\
                 取っておくように頼まれたときだけ書く。\n\
                 色の決め方: まず tile、text、accent を決める。text と tile のコントラストは 7 くらいを目指す。\
                 4.5 より低いか、accent と tile が 3 より低いと断る。background（板）は、tile より少し暗くするか\
                 明るくして、タイルの形が見えるようにする。暗い配色の tile は、真っ黒より少し明るい色にする。\
                 accent は、棒と今日の印に使う1色だけなので、鮮やかでよい。\n\
                 質感: flat は1色で塗る。soft は、板と同じ色のタイルを影で浮かせるので、background は書かず、\
                 tile を真っ黒でも真っ白でもない色にする。glass は、利用者の壁紙が透けるので、background と tile は\
                 null にして、text と accent だけで雰囲気を作る。\n\
                 フォントは変えられない。変えたいと言われたら、設定の「見た目」を案内する。"
            }
            Self::Undo => {
                "AI が最後に変えたところを、1回分だけ元に戻す。そのあとに利用者が設定を変えていれば、戻さない。"
            }
        }
    }

    fn schema(self) -> Value {
        let nothing = || json!({ "type": "object", "additionalProperties": false });
        match self {
            Self::Guide | Self::Layout | Self::Look | Self::Undo => nothing(),
            Self::Apps => json!({
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "名前の一部。省くと、すべての名前。",
                    },
                },
                "additionalProperties": false,
            }),
            Self::ChangeLayout => layout_schema(),
            Self::ChangeLook => look_schema(),
        }
    }

    /// 読むだけの道具か。
    fn reads(self) -> bool {
        matches!(self, Self::Guide | Self::Layout | Self::Apps | Self::Look)
    }

    fn define(self) -> Value {
        json!({
            "name": self.name(),
            "title": self.title(),
            "description": self.description(),
            "inputSchema": self.schema(),
            "annotations": {
                "title": self.title(),
                "readOnlyHint": self.reads(),
                // 足すだけでなく、消すこともできる。
                "destructiveHint": !self.reads() && self != Self::Undo,
                "openWorldHint": false,
            },
        })
    }
}

/// `change_layout` の引数の形。
fn layout_schema() -> Value {
    let pair = |description: &str| {
        json!({
            "type": "array",
            "items": { "type": "integer", "minimum": 1, "maximum": 24 },
            "minItems": 2,
            "maxItems": 2,
            "description": description,
        })
    };
    let count = |description: &str| json!({ "type": "integer", "minimum": 1, "maximum": 24, "description": description });
    let switch = |description: &str| json!({ "type": "boolean", "description": description });
    let options = json!({
        "type": "object",
        "description": "タイルの項目。書いたものだけが変わる。",
        "properties": {
            "label": { "type": "string", "maxLength": 40, "description": "button: 名前。" },
            "opens": {
                "type": "string",
                "description": format!(
                    "button: 足すときに必ず書く。{OPENS}。今あるボタンの行き先は変えられない。"
                ),
            },
            "show": {
                "type": "array",
                "items": { "type": "string" },
                "description": "system: cpu、gpu、memory、vram、network、disk、disk:D など。\
                                usage: claude、codex、antigravity、grok、cursor。出す順に並べる。",
            },
            "minutes": {
                "type": "array",
                "items": { "type": "integer", "minimum": 1, "maximum": 1440 },
                "description": "timer: 押して始める分数。",
            },
            "artwork": switch("media: ジャケットを出す。"),
            "date": switch("clock: 日付を出す。"),
            "seconds": switch("clock: 秒を出す。"),
            "holidays": switch("calendar: 祝日を出す。"),
            "events": switch("calendar: 予定のある日に点を出す。"),
            "location": switch("events: 場所を出す。"),
            "fit": {
                "type": "string",
                "enum": ["cover", "contain", "repeat"],
                "description": "picture: タイルを埋めるか、全体を収めるか、模様のように並べる。",
            },
            "every": {
                "type": "number",
                "minimum": 0.5,
                "maximum": 1440,
                "description": "picture: フォルダーのとき、次の画像に替えるまでの分数。",
            },
            "shuffle": switch("picture: フォルダーのとき、順番を混ぜる。"),
            "replies": switch("agents: 最後の返答の書き出しを出す。"),
        },
        "additionalProperties": false,
    });
    let tile = json!({
        "type": "object",
        "description": "今あるタイルなら tile を、足すタイルなら kind を、どちらか1つだけ書く。",
        "properties": {
            "tile": {
                "type": "string",
                "description": "get_layout の tile の値。別のページのものを書くと、そこから移る。",
            },
            "kind": {
                "type": "string",
                "enum": ADDABLE.map(Kind::name),
                "description": "足すタイルの種類。",
            },
            "pos": pair("左上のマスの [列, 行]。1 から数える。省くと、今あるタイルは動かさず、ほかは空いた所に置く。"),
            "span": pair("[幅, 高さ] のマスの数。"),
            "options": options,
        },
        "additionalProperties": false,
    });
    let page = json!({
        "type": "object",
        "properties": {
            "page": {
                "type": "string",
                "description": "「dock/名前」か「dashboard/名前」。今ない名前なら、新しいページを足す。",
            },
            "columns": count("列の数。省くと、今のまま。"),
            "rows": count("行の数。省くと、今のまま。ドックが薄いと、多くはできない。"),
            "arrange": switch(
                "true なら、大きさと場所をおすすめで決めて、書いた順をできるだけ保って並べる。pos と span は\
                 書かない。入りきらないタイルは、次に足すページへ移す。",
            ),
            "tiles": {
                "type": "array",
                "items": tile,
                "description": "このページに置くタイルの全部。",
            },
        },
        "required": ["page", "tiles"],
        "additionalProperties": false,
    });
    json!({
        "type": "object",
        "properties": {
            "revision": {
                "type": "string",
                "description": "get_layout か、前の change_layout が返した revision。",
            },
            "pages": { "type": "array", "items": page, "description": "変えるページだけ。" },
            "remove": {
                "type": "array",
                "items": { "type": "string" },
                "description": "消すタイルの tile の値。利用者が消すと言ったものだけにする。",
            },
            "remove_pages": {
                "type": "array",
                "items": { "type": "string" },
                "description": "消すページ。中のタイルは、先に別のページへ移すか、remove に入れる。",
            },
            "check_only": switch("true なら、書かずに、どうなるかだけを返す。"),
        },
        "required": ["revision"],
        "additionalProperties": false,
    })
}

/// `change_look` の引数の形。
fn look_schema() -> Value {
    let materials = [Material::Flat, Material::Soft, Material::Glass].map(Material::key);
    let icons = [IconStyle::Plain, IconStyle::Plate].map(IconStyle::key);
    let color = |description: &str| {
        json!({
            "type": ["string", "null"],
            "pattern": "^#[0-9A-Fa-f]{6}$",
            "description": format!("{description}\"#5B9DFF\" の形。null なら、元のテーマの色に戻す。"),
        })
    };
    let count = |range: RangeInclusive<u32>, description: &str| {
        json!({
            "type": "integer",
            "minimum": range.start(),
            "maximum": range.end(),
            "description": description,
        })
    };
    json!({
        "type": "object",
        "properties": {
            "revision": {
                "type": "string",
                "description": "get_look か、前の変更が返した revision。",
            },
            "base": {
                "type": "string",
                "description": "元にするテーマ。get_look の presets の base か、saved_themes の名前。書くと、\
                                色、質感、角の丸みがこのテーマのものになり、その上に、ほかの値を重ねる。",
            },
            "background": color("タイルの後ろの板。"),
            "tile": color("タイル。"),
            "text": color("文字。"),
            "accent": color("強調。棒と、今日の印。"),
            "material": {
                "type": "string",
                "enum": materials,
                "description": "タイルの質感。",
            },
            "icons": {
                "type": "string",
                "enum": icons,
                "description": "ボタンのアイコン。plain は絵のまま。plate は、同じ形の台に載せてそろえる。",
            },
            "radius": count(Look::RADIUS, "角の丸み。"),
            "gap": count(Look::GAP, "タイルとタイルの間。"),
            "save_as": {
                "type": "string",
                "maxLength": 40,
                "description": "この見た目を、この名前のテーマとして取っておく。元に戻しても、テーマは残る。",
            },
            "check_only": {
                "type": "boolean",
                "description": "true なら、書かずに、どうなるかだけを返す。",
            },
        },
        "required": ["revision"],
        "additionalProperties": false,
    })
}

pub fn list() -> Vec<Value> {
    TOOLS.into_iter().map(Tool::define).collect()
}

pub fn find(name: &str) -> Option<Tool> {
    TOOLS.into_iter().find(|tool| tool.name() == name)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Nothing {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Search {
    #[serde(default)]
    query: String,
}

/// `path` の設定に、道具を使う。`Err` は、AI に見せる理由。
pub fn run(tool: Tool, arguments: Value, path: &Path) -> Result<String, String> {
    let text = config::read(path).map_err(|error| {
        format!("設定ファイルを読めません（{error}）。Skimado を1回起動してください")
    })?;
    let folder = path.parent().unwrap_or(path);
    let config = config::parse(&text, folder).map_err(broken)?;
    if !config.assistant {
        return Err(OFF.into());
    }
    if tool == Tool::Undo {
        let Nothing {} = read(arguments)?;
        trace::undo(path, false).map_err(|error| error.message().to_owned())?;
        return Ok("最後の変更を元に戻しました".into());
    }
    let themes = ThemeFolder::of(path);
    if tool == Tool::Look {
        let Nothing {} = read(arguments)?;
        return Ok(look::describe(&text, &config, &themes).to_string());
    }
    if tool == Tool::ChangeLook {
        let wanted: look::Wanted = read(arguments)?;
        let (look, edited) = look::apply(&text, folder, &config, &themes, &wanted)?;
        let name = wanted.save_as.as_deref();
        if let Some(name) = name {
            look::check_name(&themes, name)?;
        }
        let mut done = write(&text, &edited, wanted.check_only, Touched::Look, path)?;
        done["look"] = look::shown(&look);
        if let Some(name) = name.filter(|_| !wanted.check_only) {
            // 見た目は、もう変わっている。
            done["saved_as"] = match themes.save(name, &look) {
                Ok(_) => name.into(),
                Err(error) => format!("取っておけませんでした: {}", error.message()).into(),
            };
        }
        return Ok(done.to_string());
    }
    let topology = monitors::topology().ok();
    let context = Context {
        text: &text,
        folder,
        topology: topology.as_ref(),
        apps: &installed,
    };
    match tool {
        Tool::Guide => read(arguments).map(|Nothing {}| guide::text()),
        Tool::Apps => search(&read(arguments)?),
        Tool::ChangeLayout => {
            let wanted: layout::Wanted = read(arguments)?;
            let edited = layout::apply(&context, &wanted)?;
            let changed = layout::differences(&context, &text, &edited)?;
            let mut done = write(&text, &edited, wanted.check_only, Touched::Layout, path)?;
            done["changed_pages"] = changed.into();
            Ok(done.to_string())
        }
        _ => {
            let Nothing {} = read(arguments)?;
            Ok(layout::describe(&context)?.to_string())
        }
    }
}

fn read<T: DeserializeOwned>(arguments: Value) -> Result<T, String> {
    serde_json::from_value(arguments).map_err(|error| format!("引数の形が違います: {error}"))
}

/// 設定ファイルに誤りがあるときの文。
///
/// 誤りの文は、書いてある値を含むことがある。起動先や URL かもしれないので、AI には、行の番号だけを見せる。
fn broken(error: ConfigError) -> String {
    let at = error.line().map(|line| format!("の {line} 行目"));
    format!(
        "設定ファイル{}に誤りがあるので、使えません。理由は、Skimado の設定画面に出ています。利用者に\
         直してもらってください",
        at.unwrap_or_default()
    )
}

fn installed() -> Result<Vec<App>, String> {
    let apps = apps::list();
    let mut apps = apps.map_err(|error| format!("アプリの一覧を調べられません: {error}"))?;
    apps.retain(is_program);
    Ok(apps)
}

/// `app` が、アプリそのものか。スタートメニューには、Web ページ、説明書、アンインストーラーも並ぶ。
fn is_program(app: &App) -> bool {
    const OTHERS: [&str; 18] = [
        "bat", "chm", "cmd", "doc", "docx", "hta", "htm", "html", "js", "md", "pdf", "ps1", "reg",
        "rtf", "txt", "url", "vbs", "xml",
    ];
    let (name, target) = (app.name.to_lowercase(), app.target.to_lowercase());
    let file = target.rsplit(['\\', '/']).next().unwrap_or_default();
    let kind = file.rsplit_once('.').map(|(_, kind)| kind);
    let removes = |text: &str| {
        ["uninst", "unins0", "アンインストール"]
            .iter()
            .any(|word| text.contains(word))
    };
    !target.contains("://")
        && !kind.is_some_and(|kind| OTHERS.contains(&kind))
        && !removes(&name)
        && !removes(file)
}

fn search(Search { query }: &Search) -> Result<String, String> {
    let query = query.trim().to_lowercase();
    let names = installed()?.into_iter().map(|app| app.name);
    let found: Vec<_> = names
        .filter(|name| name.to_lowercase().contains(&query))
        .collect();
    match found.is_empty() {
        true => Err("その名前のアプリはありません。別の言い方か、短い名前で探してください".into()),
        false => Ok(found.join("\n")),
    }
}

/// `before` から `after` に書き換える。`check_only` なら、書かない。
fn write(
    before: &str,
    after: &str,
    check_only: bool,
    touched: Touched,
    path: &Path,
) -> Result<Value, String> {
    let applied = before != after && !check_only;
    if applied {
        trace::rewrite(path, before, after, touched).map_err(|error| error.message().to_owned())?;
    }
    let now = if applied { after } else { before };
    Ok(json!({ "applied": applied, "revision": revision(now) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_programs_can_be_opened() {
        let app = |name: &str, target: &str| App {
            name: name.into(),
            target: format!(r"shell:AppsFolder\{target}"),
        };
        for (name, target) in [
            ("電卓", "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"),
            (
                "メモ帳",
                r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\notepad.exe",
            ),
            ("Chrome", "Chrome"),
            ("Node.js", r"C:\Program Files\nodejs\node.exe"),
            ("コンピューターの管理", r"{D65231B0}\compmgmt.msc"),
        ] {
            assert!(is_program(&app(name, target)), "{name}");
        }
        for (name, target) in [
            ("公式サイト", "https://example.com/"),
            ("Readme", r"C:\App\readme.txt"),
            ("Manual", r"C:\App\manual.PDF"),
            ("App のアンインストール", r"C:\App\setup.exe"),
            ("App", r"C:\App\unins000.exe"),
            ("Uninstall App", r"C:\App\remove.exe"),
            ("Install Tools", r"C:\App\install_tools.bat"),
        ] {
            assert!(!is_program(&app(name, target)), "{name}");
        }
    }
}
