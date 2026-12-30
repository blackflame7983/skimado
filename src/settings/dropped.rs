//! ほかのアプリから見本に落としたファイルとフォルダーを、開くボタンにする。

use std::path::PathBuf;

use gpui::{App, AppContext as _, Context, Pixels, Point, Window};

use super::{
    board::{Shown, button_fields},
    button::{UNWRITABLE, place_name},
    mini::Mini,
    view::{Field, Settings},
};
use crate::config::{Action, Change, Kind, Page, PageChange, PageEdit, Place, Widget};

/// 見本の上に引いてきたファイル。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Over {
    /// 見本の左上から数えた位置。
    pub position: Point<Pixels>,
    pub count: usize,
}

/// 離すと、ファイルが行く所。
#[derive(Debug, PartialEq)]
pub enum Aim {
    /// この番号のボタンの開くものか、画像のタイルの画像を差し替える。
    Tile(usize),
    /// ここに、順に足す。
    Places(Vec<Place>),
}

impl Aim {
    /// `cell` の列と行に、`count` 個を落としたとき。全部は入らなければ `None`。
    fn at(page: &Page, cell: [u8; 2], count: usize, size: (u8, u8)) -> Option<Self> {
        let [column, row] = cell;
        let place = Place {
            column,
            row,
            width: 1,
            height: 1,
        };
        let takes = |tile: &crate::config::Tile| {
            matches!(tile.widget, Widget::Button(_) | Widget::Picture(_))
                && tile.place.overlaps(place)
        };
        // いくつかをまとめて落としたら、どれに差し替えるのか決められない。
        match page.tiles.iter().position(takes) {
            Some(tile) if count == 1 => Some(Self::Tile(tile)),
            _ => page.vacancies(size, count, Some(cell)).map(Self::Places),
        }
    }
}

impl Settings {
    /// 引いてきたファイルが、見本の上で動いたか、見本から出た。
    pub fn fly_over(&mut self, over: Option<Over>, cx: &mut Context<Self>) {
        if self.boards.over != over {
            self.boards.over = over;
            cx.notify();
        }
    }

    /// 今離すと、引いてきたファイルが行く所。
    pub fn aimed(&self, shown: &Shown, mini: &Mini, cx: &App) -> Option<Aim> {
        // ウィンドウの外へ出たときは、`fly_over` が呼ばれない。
        let over = self.boards.over.filter(|_| cx.has_active_drag())?;
        self.aim(shown, mini, over)
    }

    fn aim(&self, shown: &Shown, mini: &Mini, over: Over) -> Option<Aim> {
        let size = self.button_size(shown.board);
        Aim::at(shown.page(), mini.cell(over.position), over.count, size)
    }

    pub fn drop_files(&mut self, files: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        let Some(over) = self.boards.over.take() else {
            return;
        };
        cx.notify();
        if !self.commit(window, cx) {
            return;
        }
        let paths = files.iter().map(|path| path.to_str().map(str::to_owned));
        let Some(paths) = paths.collect::<Option<Vec<_>>>() else {
            return self.report(Field::Board, UNWRITABLE, cx);
        };
        let naming = cx.background_spawn(async move {
            let named = paths.into_iter().map(|path| (place_name(&path), path));
            named.collect::<Vec<_>>()
        });
        self.then(naming, window, cx, move |settings, files, window, cx| {
            settings.place_files(over, files, window, cx);
        });
    }

    /// `files` は、名前と場所。
    fn place_files(
        &mut self,
        over: Over,
        mut files: Vec<(String, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(shown) = self.shown() else { return };
        let aim = self.aim(&shown, &self.mini(&shown, window), over);
        match aim {
            Some(Aim::Tile(tile)) => {
                let is_picture = matches!(shown.page().tiles[tile].widget, Widget::Picture(_));
                if let Some((name, path)) = files.pop()
                    && self.choose(Some(tile), window, cx)
                {
                    match is_picture {
                        true => self.set_dropped_picture(path, window, cx),
                        false => self.set_target(path, &name, window, cx),
                    }
                }
            }
            Some(Aim::Places(places)) => {
                let adds = places.into_iter().zip(files).map(|(place, (name, path))| {
                    let args = Vec::new();
                    let action = Action::Launch { path, args };
                    let fields = button_fields(&name, Some(&action), &shown.pages);
                    Change::Page(PageChange {
                        board: shown.board,
                        page: shown.index,
                        edit: PageEdit::Add(Kind::Button, place, fields),
                    })
                });
                let change = Change::All(adds.collect());
                if self.change(Field::Board, change, window, cx) {
                    self.choose(Some(shown.page().tiles.len()), window, cx);
                    self.boards.focus.focus(window, cx);
                }
            }
            None => {
                let problem = match over.count {
                    1 => {
                        "空いているマスがありません。列か行を追加するか、タイルを小さくしてください"
                            .into()
                    }
                    count => format!(
                        "{count} 個を置けるだけの、空いているマスがありません。数を減らすか、タイルを削除してください"
                    ),
                };
                self.report(Field::Board, problem, cx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::config;

    #[test]
    fn one_file_on_a_button_replaces_what_it_opens_and_the_rest_is_added() {
        let text = "version = 1
[[pages]]
id = \"a\"
grid = { columns = 4, rows = 2 }
[[pages.tiles]]
widget = \"clock\"
pos = [1, 1]
span = [1, 2]
[[pages.tiles]]
widget = \"button\"
pos = [2, 1]
span = [1, 2]
label = \"\"
";
        let config = config::parse(text, Path::new("")).unwrap();
        let page = config.pages.get(config.pages.id(0));
        let aim = |cell, count| Aim::at(page, cell, count, (1, 2));
        let at = |column| Place {
            column,
            row: 1,
            width: 1,
            height: 2,
        };
        assert_eq!(aim([2, 2], 1), Some(Aim::Tile(1)));
        assert_eq!(aim([4, 2], 1), Some(Aim::Places(vec![at(4)])));
        assert_eq!(aim([2, 2], 2), Some(Aim::Places(vec![at(3), at(4)])));
        // ボタンでないタイルの上なら、空いている所に足す。
        assert_eq!(aim([1, 1], 1), Some(Aim::Places(vec![at(3)])));
        assert_eq!(aim([3, 1], 5), None);
    }
}
