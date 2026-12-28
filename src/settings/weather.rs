//! 天気のタイルの設定。天気を見る場所を、地名から探して選ぶ。
//!
//! 場所は、どの天気のタイルでも同じ。探すボタンを押すまで、何も送らない。

use gpui::{
    AppContext as _, Context, Div, Entity, Focusable as _, InteractiveElement as _,
    ParentElement as _, SharedString, Styled as _, Subscription, Task, Window, div,
    prelude::FluentBuilder as _, px,
};
use gpui_kit::component::input::{InputEvent, InputState};

use super::{
    parts::{self, panel, pressable, row},
    style,
    view::{Field, Settings},
};
use crate::{
    config::{Change, Kind, Spot},
    platform::{http, launch},
    weather::{
        CREDIT,
        place::{self, Found},
    },
    widgets::items::about,
};

const NOT_FOUND: &str = "見つかりません。市や町の名前で探してください";
const FAILED: &str =
    "天気のサーバーにつながりません。インターネットを確かめて、もう一度探してください";

/// 場所を探す所。
pub struct Places {
    input: Entity<InputState>,
    /// 探している間だけある。
    finding: Option<Task<()>>,
    found: Vec<Found>,
    _subscription: Subscription,
}

impl Places {
    pub fn new(window: &mut Window, cx: &mut Context<Settings>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("市や町の名前"));
        let search = |settings: &mut Settings,
                      _: &Entity<InputState>,
                      event: &InputEvent,
                      _: &mut Window,
                      cx: &mut Context<Settings>| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                settings.find_places(cx);
            }
        };
        Self {
            _subscription: cx.subscribe_in(&input, window, search),
            input,
            finding: None,
            found: Vec::new(),
        }
    }

    /// 欄にいれば、書きかけの文字を捨てる。
    pub fn restore(&mut self, window: &mut Window, cx: &mut Context<Settings>) {
        if self.input.focus_handle(cx).is_focused(window) {
            self.clear(window, cx);
        }
    }

    fn clear(&mut self, window: &mut Window, cx: &mut Context<Settings>) {
        self.finding = None;
        self.found.clear();
        self.input
            .update(cx, |input, cx| input.set_value("", window, cx));
    }
}

impl Settings {
    /// 今の場所、探す欄、見つかった場所、天気の提供元。
    pub fn weather_panel(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let now = self.config.weather.as_ref();
        let is_missing = now.is_none();
        let name = now.map_or("まだ選んでいません".into(), |spot| {
            spot.name.clone()
        });
        let name = div()
            .when(is_missing, |name| name.text_color(style::MUTED))
            .child(parts::spoken(name));
        let shared = "どの天気のタイルにも、同じ場所の天気が出ます";

        let is_finding = self.places.finding.is_some();
        let label = if is_finding {
            "探しています"
        } else {
            "探す"
        };
        let find = parts::face("weather-find", label).when(is_missing && !is_finding, |face| {
            parts::chosen("weather-find", face)
        });
        let find = pressable("weather-find", "場所を探す", find, window, cx)
            .disabled(is_finding)
            .on_click(cx.listener(|settings, _, _, cx| settings.find_places(cx)));
        let field = parts::text_field(&self.places.input, "場所の名前", window, cx).w(px(150.));
        let search = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(field)
            .child(find);

        let mut rows = vec![
            row("今の場所", Some(shared.into()), None, name),
            row("場所を探す", None, self.problem(Field::Weather), search),
        ];
        for (index, found) in self.places.found.iter().enumerate() {
            rows.push(self.found_row(index, found, window, cx));
        }
        rows.push(self.credit_row(window, cx));
        panel(about(Kind::Weather).name, rows)
    }

    fn found_row(
        &self,
        index: usize,
        found: &Found,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let Found { spot, region } = found;
        let id = format!("weather-place-{index}");
        let face = parts::face(id.clone(), "選ぶ");
        let name = format!("{region} {} を選ぶ", spot.name);
        let chosen = spot.clone();
        let choose = pressable(id, name, face, window, cx).on_click(cx.listener(
            move |settings, _, window, cx| settings.choose_place(chosen.clone(), window, cx),
        ));
        let region = (!region.is_empty()).then(|| SharedString::from(region.clone()));
        let row = row(spot.name.clone(), region, None, choose);
        // 同じ名前の町が並ぶことがある。読み上げる文の ID を、行ごとに分ける。
        div().child(div().id(("weather-place", index)).child(row))
    }

    /// 何を、どこへ送るか。
    fn credit_row(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let (name, url) = CREDIT;
        let face = parts::face("weather-credit", name);
        let open = pressable("weather-credit", format!("{name} を開く"), face, window, cx)
            .on_click(cx.listener(move |settings, _, _, cx| {
                let open = move || Ok(launch::launch(url, &[])?);
                settings.open(Field::WeatherCredit, "開けません", open, cx);
            }));
        let note = "探す名前と、選んだ場所のおよその緯度と経度を送ります";
        let problem = self.problem(Field::WeatherCredit);
        row("天気の提供元", Some(note.into()), problem, open)
    }

    /// 欄に書いた名前の場所を探す。
    fn find_places(&mut self, cx: &mut Context<Self>) {
        let query = self.places.input.read(cx).value().trim().to_owned();
        if query.is_empty() || self.places.finding.is_some() {
            return;
        }
        self.problem = None;
        self.places.found.clear();
        let finding = cx.background_spawn(async move { place::search(&query, http::fetch_json) });
        self.places.finding = Some(cx.spawn(async move |settings, cx| {
            let (found, error) = finding.await;
            // 失敗するのは、画面を閉じたときだけ。
            let _ = settings.update(cx, |settings, cx| {
                settings.places.finding = None;
                let problem = match &error {
                    Some(error) => {
                        log::warn!("天気の場所を探せません: {error:?}");
                        Some(FAILED)
                    }
                    None => found.is_empty().then_some(NOT_FOUND),
                };
                settings.places.found = found;
                if let Some(problem) = problem {
                    settings.report(Field::Weather, problem, cx);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn choose_place(&mut self, spot: Spot, window: &mut Window, cx: &mut Context<Self>) {
        if self.change(Field::Weather, Change::Weather(spot), window, cx) {
            self.places.clear(window, cx);
            cx.notify();
        }
    }
}
