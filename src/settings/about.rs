//! 「このアプリについて」のページ。

use std::{
    env,
    io::{self, ErrorKind},
    path::PathBuf,
    sync::{Arc, LazyLock},
};

use gpui::{
    Context, Div, FontWeight, Image, ImageFormat, ParentElement as _, Styled as _, Window, div,
    img, px,
};

use super::{
    parts::{self, card, pressable, small, title},
    style,
    view::{Field, Settings},
};
use crate::{platform::launch, text};

/// 猫の所は透けていて、板の色が見える。
static ICON: LazyLock<Arc<Image>> = LazyLock::new(|| {
    let bytes = include_bytes!("../../assets/icon/64.svg").to_vec();
    Arc::new(Image::from_bytes(ImageFormat::Svg, bytes))
});

/// このページから開くもの。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reference {
    Product,
    Source,
    License,
    Parts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    /// Web ページの URL。まだ決まっていなければ空。
    Web(&'static str),
    /// 実行ファイルと一緒に配るファイル。
    Beside(&'static str),
}

impl Reference {
    const ALL: [Self; 4] = [Self::Product, Self::Source, Self::License, Self::Parts];

    /// URL は `Cargo.toml` の `homepage` と `repository`。
    fn place(self) -> Place {
        match self {
            Self::Product => Place::Web(env!("CARGO_PKG_HOMEPAGE")),
            Self::Source => Place::Web(env!("CARGO_PKG_REPOSITORY")),
            Self::License => Place::Beside("LICENSE"),
            Self::Parts => Place::Beside("THIRD-PARTY-LICENSES.md"),
        }
    }

    /// 名前、説明、ボタンの文字。
    fn text(self) -> [&'static str; 3] {
        match self {
            Self::Product => [
                text::about::product(),
                text::about::product_note(),
                text::about::open(),
            ],
            Self::Source => [
                text::about::source(),
                text::about::source_note(),
                text::about::open(),
            ],
            Self::License => [
                text::about::license(),
                text::about::license_note(),
                text::about::open(),
            ],
            Self::Parts => [
                text::about::parts(),
                text::about::parts_note(),
                text::about::parts_open(),
            ],
        }
    }
}

impl Place {
    /// 開くものが、もう決まっているか。
    fn is_set(self) -> bool {
        self != Self::Web("")
    }

    fn open(self) -> gpui::Result<()> {
        match self {
            Self::Web(url) => launch::launch(url, &[])?,
            Self::Beside(name) => launch::open_text(&beside(name)?)?,
        }
        Ok(())
    }
}

/// 実行ファイルと同じフォルダーにある、`name` のファイル。
fn beside(name: &str) -> io::Result<PathBuf> {
    let path = env::current_exe()?.with_file_name(name);
    if path.try_exists()? {
        return Ok(path);
    }
    let missing = text::about::file_missing(name);
    Err(io::Error::new(ErrorKind::NotFound, missing))
}

impl Settings {
    pub fn about(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let shown = Reference::ALL
            .into_iter()
            .filter(|reference| reference.place().is_set());
        let rows: Vec<_> = shown
            .map(|reference| self.reference_row(reference, window, cx))
            .collect();
        let update = self.update_row(window, cx);
        div()
            .child(title(text::about::title()))
            .child(card([head()].into_iter().chain(update)).mb(px(12.)))
            .child(card(rows))
    }

    fn reference_row(
        &self,
        reference: Reference,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let [name, note, label] = reference.text();
        let field = Field::Reference(reference);
        let open = pressable(
            name,
            format!("{name} {label}"),
            parts::face(name, label),
            window,
            cx,
        )
        .on_click(cx.listener(move |settings, _, _, cx| {
            settings.open(
                field,
                text::about::open_failed(),
                move || reference.place().open(),
                cx,
            );
        }));
        parts::row(name, Some(note.into()), self.problem(field), open)
    }
}

/// アイコン、名前、版。
fn head() -> Div {
    let name = div()
        .text_size(style::TITLE)
        .font_weight(FontWeight::SEMIBOLD)
        .child(parts::spoken("Skimado"));
    let version = small(text::about::version(env!("CARGO_PKG_VERSION")));
    div()
        .flex()
        .items_center()
        // 絵の縁に 4 px の余白があるので、足して、下の行の文字と左端がそろう。
        .gap(px(12.))
        .p(px(12.))
        .child(img(ICON.clone()).size(px(64.)).flex_none())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(name)
                .child(version.mt(px(2.)))
                .child(div().mt(px(8.)).child(parts::spoken(text::about::motto()))),
        )
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn undecided_pages_are_not_offered() {
        assert!(!Place::Web("").is_set());
        assert!(Place::Web("https://example.com/").is_set());
        assert!(Place::Beside("LICENSE").is_set());
    }

    #[test]
    fn web_pages_open_over_https() {
        for reference in Reference::ALL {
            if let Place::Web(url) = reference.place() {
                assert!(url.is_empty() || url.starts_with("https://"), "{url}");
            }
        }
    }

    /// 名前を変えたり消したりすると、配るものに入らなくなる。
    #[test]
    fn shipped_files_are_in_the_repository() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        for reference in Reference::ALL {
            if let Place::Beside(name) = reference.place() {
                assert!(root.join(name).is_file(), "{name}");
            }
        }
    }

    #[test]
    fn missing_file_is_named() {
        let error = beside("ない.txt").unwrap_err().to_string();
        assert_eq!(
            error,
            "ない.txt が、skimado.exe と同じフォルダーにありません"
        );
    }
}
