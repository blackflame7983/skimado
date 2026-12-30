//! ページの設定。タイルを選んでいないときに出す。

use gpui::{
    Context, Div, ParentElement as _, SharedString, Styled as _, Window, div,
    prelude::FluentBuilder as _, px,
};

use super::{
    board::Shown,
    entry::Owner,
    parts::{self, panel, pressable, row},
    style,
    view::{Field, Settings},
};
use crate::{
    advice::{self, Sheet},
    config::{Action, Board, Change, Grid, Line, PageChange, PageEdit, Pages, TileEdit, Widget},
    theme::Theme,
};

impl Settings {
    /// 名前の欄を、見ているページに合わせる。
    pub fn follow_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let of = self.shown().map(|shown| {
            let owner = Owner {
                tile: None,
                ..shown.owner()
            };
            (owner, shown.page().id.clone())
        });
        self.boards.name.follow(of, window, cx);
    }

    /// 書いた名前を、設定に書く。使えない名前なら、理由を出して `false`。
    pub fn commit_name(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((Owner { board, .. }, name, written)) = self.boards.name.written(window, cx)
        else {
            return true;
        };
        let find = |id: &str| {
            let mut pages = self.config.pages_of(board)?.iter();
            pages.position(|page| page.id == id)
        };
        let Some(page) = find(&name) else { return true };
        let problem = match find(&written) {
            Some(_) => Some("同じ名前のページがあります"),
            None => written.is_empty().then_some("名前を入れてください"),
        };
        if let Some(problem) = problem {
            self.boards.name.refuse(Some(problem.into()), window, cx);
            cx.notify();
            return false;
        }
        let edit = PageEdit::Rename(written);
        let change = Change::Page(PageChange { board, page, edit });
        let is_written = self.change(Field::PageName, change, window, cx);
        if is_written {
            self.boards.name.accept(window, cx);
        } else {
            let reason = self.take_problem(Field::PageName);
            self.boards.name.refuse(reason, window, cx);
        }
        is_written
    }

    /// 見ているページの、列か行を1つ増やす。ドックに収まらなければ、理由を出す。
    fn add_line(&mut self, line: Line, window: &mut Window, cx: &mut Context<Self>) {
        let Some(shown) = self.shown() else { return };
        let grid = shown.page().grid;
        let grid = grid.with(line, grid.count(line) + 1);
        if shown.board == Board::Dock && !self.config.holds(grid) {
            let problem =
                "指で押しにくい細かさになります。先に「ドック全体」の「厚さ」を増やしてください";
            self.report(Field::Board, problem, cx);
        } else {
            self.edit(Field::Board, PageEdit::Grid(grid), window, cx);
        }
    }

    /// 見ているページの、空いている列か行を1つ取り除いて、後ろを詰める。空いていなければ、理由を出す。
    fn remove_line(&mut self, line: Line, window: &mut Window, cx: &mut Context<Self>) {
        let Some(shown) = self.shown().filter(|_| self.commit(window, cx)) else {
            return;
        };
        let page = shown.page();
        let Some(moved) = page.without(line) else {
            let problem = match line {
                Line::Column => {
                    "空いている列がありません。先にタイルを小さくするか、削除してください"
                }
                Line::Row => "空いている行がありません。先にタイルを小さくするか、削除してください",
            };
            return self.report(Field::Board, problem, cx);
        };
        let grid = page.grid.with(line, page.grid.count(line) - 1);
        let edits = moved
            .into_iter()
            .map(|(tile, place)| PageEdit::Tile(tile, TileEdit::Place(place)))
            .chain([PageEdit::Grid(grid)]);
        let (board, page) = (shown.board, shown.index);
        let changes = edits.map(|edit| Change::Page(PageChange { board, page, edit }));
        self.change(Field::Board, Change::All(changes.collect()), window, cx);
    }

    /// 見本の縁に置く、列か行の数と、増減のボタン。増える向きに並べる。
    pub fn line_control(
        &self,
        shown: &Shown,
        line: Line,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let count = shown.page().grid.count(line);
        let name = match line {
            Line::Column => "列",
            Line::Row => "行",
        };
        let mut button = |sign: &'static str, act: &str, is_disabled| {
            let id = format!("{name}{sign}");
            let face = parts::face(id.clone(), sign)
                .w(px(34.))
                .px_0()
                .justify_center()
                .when(is_disabled, |face| face.opacity(style::DISABLED));
            pressable(id, format!("{name}を{act}"), face, window, cx).disabled(is_disabled)
        };
        let more = button("＋", "追加", count == Grid::MAX);
        let less = button("−", "削除", count == 1);
        let more = more.on_click(
            cx.listener(move |settings, _, window, cx| settings.add_line(line, window, cx)),
        );
        let less = less.on_click(
            cx.listener(move |settings, _, window, cx| settings.remove_line(line, window, cx)),
        );
        let label = parts::small(format!("{count} {name}")).text_center();
        let control = div().flex().flex_none().items_center();
        match line {
            Line::Column => control
                .flex_col()
                .w(style::TOUCHABLE)
                .child(more)
                .child(label)
                .child(less),
            Line::Row => control
                .justify_center()
                .gap(px(8.))
                .child(less)
                .child(label)
                .child(more),
        }
    }

    /// 見ているページを、おすすめの大きさと並びにする。
    pub fn arrange(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(shown) = self.shown().filter(|_| self.commit(window, cx)) else {
            return;
        };
        let (page, theme) = (shown.page(), Theme::shown(&self.config.look, cx));
        let sheet = Sheet {
            grid: page.grid,
            area: advice::actual(&self.config, self.topology(), shown.board),
            gap: theme.tile_gap,
            theme: &theme,
        };
        let tiles: Vec<_> = page.tiles.iter().map(|tile| &tile.widget).collect();
        let places: Vec<_> = page.tiles.iter().map(|tile| tile.place).collect();
        let Some(plan) = sheet.improve(&tiles, &places) else {
            self.boards.advice = Some("すでに整列済みです".into());
            cx.notify();
            return;
        };
        let names = advice::new_names(shown.pages.iter().map(|page| &*page.id), plan.added());
        let moved = plan.places.iter().filter(|(page, _)| *page > 0).count();
        let note = match names.first() {
            Some(name) => {
                format!("整列しました。入りきらない {moved} 枚は「{name}」へ移動しました")
            }
            None => "整列しました".into(),
        };
        let edit = PageEdit::Arrange {
            places: plan.places,
            names,
        };
        if self.edit(Field::Board, edit, window, cx) {
            self.boards.advice = Some(note.into());
        }
    }

    /// `from` 番目のページを、`to` 番目に動かす。
    pub fn move_page(
        &mut self,
        from: usize,
        to: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(board) = self.board()
            && self.commit(window, cx)
        {
            let swaps = swaps(from, to).into_iter().map(|page| {
                let edit = PageEdit::SwapWithNext;
                Change::Page(PageChange { board, page, edit })
            });
            self.change(Field::PageOrder, Change::All(swaps.collect()), window, cx);
        }
    }

    /// 見ているページを消す。ほかのページのボタンの行き先なら、理由を出す。
    fn remove_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(shown) = self.shown() else { return };
        if let Some((page, button)) = opener(&shown.pages, shown.index) {
            let problem = format!(
                "「{page}」の「{button}」が、このページを開きます。先に、その行き先を変えてください"
            );
            self.report(Field::RemovePage, problem, cx);
        } else {
            self.edit(Field::RemovePage, PageEdit::Remove, window, cx);
        }
    }

    /// ページの名前と順番と、消すボタン。
    pub fn page_panel(
        &mut self,
        shown: &Shown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let (index, last) = (shown.index, shown.pages.last());
        let mut button = |label: &'static str, is_disabled| {
            let face =
                parts::face(label, label).when(is_disabled, |face| face.opacity(style::DISABLED));
            pressable(label, format!("ページを{label}"), face, window, cx).disabled(is_disabled)
        };
        let left = button("左へ", index == 0);
        let right = button("右へ", index == last);
        let is_last = last == 0;
        let remove =
            parts::danger("削除", "削除").when(is_last, |face| face.opacity(style::DISABLED));
        let remove = pressable("削除", "ページを削除", remove, window, cx).disabled(is_last);
        let buttons = div()
            .flex()
            .flex_none()
            .gap(px(8.))
            .child(left.on_click(cx.listener(move |settings, _, window, cx| {
                settings.move_page(index, index - 1, window, cx);
            })))
            .child(right.on_click(cx.listener(move |settings, _, window, cx| {
                settings.move_page(index, index + 1, window, cx);
            })));
        let remove = remove
            .on_click(cx.listener(|settings, _, window, cx| settings.remove_page(window, cx)));
        // 欄は1つなので、タブに出している間は、ここには出さない。
        let name = match self.boards.is_renaming {
            true => div().child(shown.page().id.clone()),
            false => self
                .boards
                .name
                .draw("ページの名前", window, cx)
                .w(px(220.)),
        };
        // 理由は、説明の代わりに出す。両方を出すと、行が高くなって、下のボタンが動く。
        let either = |label, note: SharedString, field, control| {
            let reason = self.problem(field);
            let note = reason.is_none().then_some(note);
            row(label, note, reason, control)
        };
        panel(
            "ページ",
            [
                row(
                    "名前",
                    Some("タブのダブルクリックでも可".into()),
                    self.boards.name.refusal(cx),
                    name,
                ),
                row("順番", None, self.problem(Field::PageOrder), buttons),
                either(
                    "ページの削除",
                    match is_last {
                        true => "最後の1ページは削除できません".into(),
                        false => "中のタイルも削除されます".into(),
                    },
                    Field::RemovePage,
                    remove,
                ),
            ],
        )
    }
}

/// `from` 番目を `to` 番目に動かすために、次のものと順に入れ替える番号。
fn swaps(from: usize, to: usize) -> Vec<usize> {
    match from < to {
        true => (from..to).collect(),
        false => (to..from).rev().collect(),
    }
}

/// `target` 番目のページを開くボタンがある、ほかのページの名前と、そのボタンの名前。
fn opener(pages: &Pages, target: usize) -> Option<(&str, &str)> {
    let others = pages
        .iter()
        .filter(|page| page.id != pages.get(pages.id(target)).id);
    others
        .flat_map(|page| page.tiles.iter().map(move |tile| (page, &tile.widget)))
        .find_map(|(page, widget)| match widget {
            Widget::Button(button) if button.action == Some(Action::Page(pages.id(target))) => {
                Some((page.id.as_str(), button.label.as_ref()))
            }
            _ => None,
        })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::config::parse;

    #[test]
    fn swaps_carry_a_page_to_its_new_place() {
        for (from, to, expected) in [
            (0, 2, ["b", "c", "a", "d"]),
            (3, 1, ["a", "d", "b", "c"]),
            (2, 2, ["a", "b", "c", "d"]),
        ] {
            let mut pages = ["a", "b", "c", "d"];
            for page in swaps(from, to) {
                pages.swap(page, page + 1);
            }
            assert_eq!(pages, expected);
        }
    }

    #[test]
    fn page_opened_by_a_button_is_named_with_it() {
        let opens = |id: &str, column, label: &str, to: &str| {
            format!(
                "[[pages]]\nid = \"{id}\"\n[[pages.tiles]]\nwidget = \"button\"\npos = [{column}, 1]\n\
                 label = \"{label}\"\naction = {{ type = \"page\", to = \"{to}\" }}\n"
            )
        };
        let text = [
            "version = 1\n",
            &opens("main", 2, "音楽", "music"),
            &opens("music", 1, "もう一度", "music"),
            &opens("alone", 1, "自分へ", "alone"),
        ]
        .concat();
        let config = parse(&text, Path::new("")).unwrap();
        let pages = config.pages_of(Board::Dock).unwrap();
        assert_eq!(opener(pages, 0), None);
        assert_eq!(opener(pages, 1), Some(("main", "音楽")));
        // 自分を開くボタンは、ページと一緒に消える。
        assert_eq!(opener(pages, 2), None);
    }
}
