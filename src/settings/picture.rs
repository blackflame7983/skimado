//! 画像のタイルの設定。画像を選ぶ所と、選んだ画像の見本。

use std::path::Path;

use gpui::{Context, Div, Img, ParentElement as _, Pixels, Size, Styled as _, Window, div, px};

use super::{
    parts::{self, panel, pressable, row},
    view::{Field, Settings},
};
use crate::{
    config::{Kind, Picture, Setting, TileEdit, is_picture},
    ui::{
        icons::snap,
        pictures::{self, HasPictures, Pictures},
    },
    widgets::items::{self, about},
};

const NOT_A_PICTURE: &str = "画像のファイルではありません。JPEG、PNG、SVG などを選んでください";

impl Settings {
    pub fn picture_panel(
        &mut self,
        picture: &Picture,
        items: Vec<items::Item>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut pick = |id: &'static str, label: &'static str| {
            let name = format!("画像 {label}を選ぶ");
            pressable(id, name, parts::face(id, label), window, cx)
        };
        let (file, folder) = (
            pick("pick-picture", "ファイル"),
            pick("pick-pictures", "フォルダー"),
        );
        let picks = div()
            .flex()
            .flex_none()
            .gap(px(8.))
            .child(file.on_click(cx.listener(|settings, _, window, cx| {
                settings.ask_file(Field::Picture, Self::set_picture_file, window, cx);
            })))
            .child(folder.on_click(cx.listener(|settings, _, window, cx| {
                settings.ask_folder(Field::Picture, Self::set_picture, window, cx);
            })));
        let note = match picture.path.as_deref() {
            Some(path) if picture.is_folder() => {
                format!("{}。タイルを押すと、次の画像に進みます", name_of(path))
            }
            Some(path) => name_of(path),
            None => "選ぶと、いつも出しておけます".into(),
        };
        let choose = row(
            "出す画像",
            Some(note.into()),
            self.problem(Field::Picture),
            picks,
        );
        let items = items.iter().enumerate();
        // まだ選んでいないうちは、見せ方を決めても、何も変わらない。
        let items = items.filter(|_| picture.path.is_some());
        let items: Vec<_> = items
            .map(|(index, item)| self.item(index, item, window, cx))
            .collect();
        panel(about(Kind::Picture).name, [choose].into_iter().chain(items))
    }

    /// 選んだか、落としたファイルを出す。画像でなければ、理由を出す。
    pub fn set_picture_file(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        match is_picture(Path::new(&path)) {
            true => self.set_picture(path, window, cx),
            false => self.report(Field::Picture, NOT_A_PICTURE, cx),
        }
    }

    /// 落としたファイルか、フォルダーを出す。
    pub fn set_dropped_picture(
        &mut self,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match Path::new(&path).is_dir() {
            true => self.set_picture(path, window, cx),
            false => self.set_picture_file(path, window, cx),
        }
    }

    fn set_picture(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        self.edit_tile(TileEdit::set("path", Some(Setting::Text(path))), window, cx);
    }

    /// 見本のタイルに敷く画像。まだ読めていなければ `None`。
    pub fn picture_face(
        &mut self,
        picture: &Picture,
        size: Size<Pixels>,
        radius: Pixels,
        scale: f32,
        cx: &Context<Self>,
    ) -> Option<Img> {
        picture.path.as_ref()?;
        let size = [size.width, size.height].map(|side| snap(side, scale).0);
        let image = self.boards.pictures.get(picture, size, cx).image.clone()?;
        Some(pictures::draw(image, picture.fit, radius))
    }
}

impl HasPictures for Settings {
    fn pictures(&mut self) -> &mut Pictures {
        &mut self.boards.pictures
    }

    fn shows_picture(&self, picture: &Picture) -> bool {
        self.shown()
            .is_some_and(|shown| shown.page().has_picture(picture))
    }
}

/// `path` の、最後の名前。ドライブなら、そのまま。
fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}
