//! 見た目の値。`ui` と `widgets` は、色や余白を自分で決めず、渡された `Theme` を使う。

use gpui::{
    App, Background, FontWeight, Hsla, Pixels, Rgba, linear_color_stop, linear_gradient, px, rgb,
};

use crate::{
    config::{Colors, IconStyle, Look, Material, Rgb, TileColors},
    face::{self, Face},
};

/// 強調の色の上の文字と、その地のコントラストの下限。
const READABLE: f32 = 4.5;
/// 押した色と、その上の文字のコントラストの下限。既定の色より、わずかに低い。
const LEGIBLE: f32 = 3.2;
/// 棒とタイルのコントラストの下限。
const VISIBLE: f32 = 3.;
/// 押した色とタイルのコントラストの下限。
const DISTINCT: f32 = 1.3;
/// 今でないページの点と、その地のコントラストの下限。
const NOTICED: f32 = 1.3;
/// 音量の帯の、今の音量までと残りのコントラストの下限。
const APART: f32 = 1.15;
/// アイコンと、それを載せる台の中央のコントラストの下限。
const PLATE: f32 = 1.6;
/// 押している帯に重ねる、文字の色の濃さ。文字の色に近いほうと、遠いほう。
const HELD: f32 = 0.14;
const FAINT: f32 = 0.06;
/// 黒とのコントラストがこれより低いアイコンは、明るい台に載せる。
const DIM: f32 = 3.2;
/// ボタンのアイコンの台に付ける、色合いの強さの上限。
const TINT: f32 = 0.4;
/// 赤、緑、青の差がこれより小さいアイコンは、白か黒か灰色とみなす。
const GRAY: f32 = 0.1;
/// ボタンのアイコンと、その台のコントラストの下限。
const ON_PLATE: f32 = 2.;
/// 色のあるアイコンを、明るい台に載せるとき。色の濃さの違いでも見分けられるので、低くてよい。
const ON_LIGHT: f32 = 1.2;
/// すりガラスの絵の、暗い配色での明るさの上限と、明るい配色での下限。文字は、これに重ねたタイルで読める
/// 色にする。
const GLASS_DARK: f32 = 0.05;
const GLASS_LIGHT: f32 = 0.42;
/// 白と黒のどちらとも、コントラストが同じになる明るさ。
const MIDDLE: f32 = 0.179;

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    /// ドックとダッシュボードの板。ガラスなら塗らずに、すりガラスの絵に混ぜる。
    pub background: Rgba,
    /// 透けたタイルなら、文字が一番読みにくい所の色。
    pub tile: Rgba,
    /// タイルの中のボタン。
    pub button: Rgba,
    /// 押しているタイルかボタン。
    pub pressed: Rgba,
    pub text: Rgba,
    /// 控えめな文字。
    pub muted: Rgba,
    /// タイルの中の、目立たせない印。
    pub faint: Rgba,
    /// 板の上に出す、今のページの点。
    pub dot: Rgba,
    /// 板の上に出す、今でないページの点。
    pub other_dot: Rgba,
    /// 強調。棒と、今日の丸。
    pub accent: Rgba,
    /// `accent` の上の文字。
    pub on_accent: Rgba,
    /// 残りが少ない棒と、人を待っているもの。
    pub warning: Rgba,
    /// 終わったもの。
    pub done: Rgba,
    /// 操作に失敗したタイル。
    pub failure: Rgba,
    /// 設定の誤りの帯。
    pub error: Rgba,
    /// 棒の地。
    pub track: Rgba,
    /// 日曜と祝日と、消音の印。
    pub holiday: Rgba,
    pub saturday: Rgba,
    /// 使えないボタンの濃さ。
    pub disabled: f32,

    /// 書体と、その文字の幅。
    pub face: Face,
    /// 見出しと、大きな数字。
    pub strong: FontWeight,
    /// 今日の数字。
    pub heavy: FontWeight,

    pub icons: IconStyle,
    pub material: Material,
    /// タイルが透けるか。ガラスでも、色を決めたタイルは透けない。
    pub is_clear: bool,
    /// 板の色を、配色ではなく、利用者が決めたか。
    pub has_own_board: bool,
    /// タイルの角の丸み。
    pub radius: Pixels,
    /// タイルの中の、ボタン、帯、行、曲の絵の角の丸み。外と同じ丸みにすると、角のところだけ隙間が広く見える。
    pub inner_radius: Pixels,
    /// タイルの縁と中身の間。
    pub padding: Pixels,
    /// 大きなタイルの、縁と中身の間。
    pub wide_padding: Pixels,
    /// タイルの中の、ボタンとボタンの間。`tile_gap` より広くはしない。どれが同じタイルのものか、わからなくなる。
    pub gap: Pixels,
    /// タイルとタイルの間。
    pub tile_gap: Pixels,
}

impl Theme {
    /// 設定から、色と形を決める。色を決めるのは、ここだけ。フォントは、いつもふつうのもの。
    pub fn new(look: &Look) -> Self {
        let mut palette = Self::palette(look.colors);
        if look.material == Material::Glass {
            palette = palette.clear();
        }
        let mut theme = palette.with(&TileColors {
            accent: look.accent,
            background: look.tile,
            text: look.text,
        });
        if let Some(Rgb(background)) = look.background {
            theme.background = rgb(background);
            theme.has_own_board = true;
        } else if look.material == Material::Soft {
            // 板と同じ色のタイルを、影だけで浮かせる。
            theme.background = theme.tile;
        }
        if look.material == Material::Soft {
            theme.button = theme.tile;
        }
        // 板とタイルと文字の、明るさの並びが、配色と変わることがある。
        let is_own = look.background.or(look.tile).or(look.text).is_some();
        if look.material == Material::Glass {
            // 点は、この色の台に載せる。
            [theme.dot, theme.other_dot] = dots(theme.usual_ground());
        } else if is_own || look.material == Material::Soft {
            [theme.dot, theme.other_dot] = dots(theme.background);
        }
        theme.error = away(theme.error, theme.text, READABLE);
        Self {
            icons: look.icons,
            material: look.material,
            radius: px(look.radius as f32),
            inner_radius: px(look.radius as f32 / 2.),
            gap: px(look.gap as f32).min(theme.gap),
            tile_gap: px(look.gap as f32),
            ..theme
        }
    }

    /// `look` の値に、フォントの幅も合わせたもの。文字を並べるときは、こちらを使う。
    pub fn shown(look: &Look, cx: &App) -> Self {
        let name = look.font.map_or_else(face::usual, |font| font.0);
        Self {
            face: Face::of(name, cx.text_system()),
            ..Self::new(look)
        }
    }

    /// `colors` だけで決まる値。
    fn palette(colors: Colors) -> Self {
        let gray = Self {
            background: rgb(0x17181a),
            tile: rgb(0x26282c),
            button: rgb(0x34373d),
            pressed: rgb(0x3b82f6),
            text: rgb(0xf2f2f2),
            muted: rgb(0xa8acb3),
            faint: rgb(0x4b4f57),
            dot: rgb(0xa8acb3),
            other_dot: rgb(0x4b4f57),
            accent: rgb(0x5b9dff),
            on_accent: rgb(0x0b1220),
            warning: rgb(0xf5a524),
            done: rgb(0x8ddf9f),
            failure: rgb(0x7f1d1d),
            error: rgb(0x991b1b),
            track: rgb(0x3a3d44),
            holiday: rgb(0xf28b82),
            saturday: rgb(0x8ab4f8),
            disabled: 0.35,
            icons: IconStyle::default(),
            material: Material::default(),
            is_clear: false,
            has_own_board: false,
            face: Face::default(),
            strong: FontWeight::SEMIBOLD,
            heavy: FontWeight::BOLD,
            radius: px(8.),
            inner_radius: px(4.),
            padding: px(12.),
            wide_padding: px(24.),
            gap: px(8.),
            tile_gap: px(12.),
        };
        let dark = |colors| gray.own(colors);
        let light = |colors| Self::palette(Colors::White).own(colors);
        match colors {
            Colors::Gray => gray,
            Colors::Black => dark([0x000000, 0x141517, 0xe8eaee, 0xa3b5c6]),
            Colors::Navy => dark([0x0b1528, 0x172644, 0xeaf0fb, 0x5ccfe6]),
            Colors::Forest => dark([0x0f1a15, 0x1c2d24, 0xe9f3ec, 0xc2d85e]),
            Colors::Sunset => dark([0x1c1320, 0x2f2035, 0xfbeee9, 0xff86a8]),
            Colors::Coffee => dark([0x17120f, 0x2a221d, 0xf3e9dc, 0x7cc0db]),
            Colors::White => Self {
                background: rgb(0xe4e7eb),
                tile: rgb(0xfafbfc),
                button: rgb(0xeceef2),
                pressed: rgb(0x5b9dff),
                text: rgb(0x1c1e22),
                muted: rgb(0x5c626c),
                faint: rgb(0xbcc1c9),
                dot: rgb(0x5c626c),
                other_dot: rgb(0xbcc1c9),
                accent: rgb(0x2563eb),
                on_accent: rgb(0xffffff),
                warning: rgb(0xd97706),
                done: rgb(0x1e7f3c),
                failure: rgb(0xf8cfcf),
                error: rgb(0xf5a8a8),
                track: rgb(0xdfe2e7),
                holiday: rgb(0xc5221f),
                saturday: rgb(0x1a5fd0),
                ..gray
            },
            Colors::Mist => light([0xccd6dc, 0xe1e8ec, 0x1a2328, 0x0f7480]),
            Colors::Paper => light([0xece4d4, 0xfbf7ed, 0x3a3226, 0x35568f]),
            Colors::Wisteria => light([0xd9d0ec, 0xf1ecfa, 0x2a2540, 0x6a4bc4]),
            Colors::Sakura => light([0xf0dce3, 0xfdf4f6, 0x3a2430, 0xb03a6e]),
            Colors::Clay => light([0xe3e8f0, 0xe3e8f0, 0x222836, 0x4a5fd0]),
            Colors::Slate => dark([0x2a2d34, 0x2a2d34, 0xf0f2f6, 0xa99bf5]),
            Colors::Dawn => light([0xf4f6fb, 0xf4f6fb, 0x1c2030, 0x2f62e0]),
            Colors::Night => dark([0x0d101c, 0x1a1e2e, 0xf3f5fb, 0x74d3ec]),
        }
    }

    /// 透けたタイルにした配色。
    fn clear(self) -> Self {
        let theme = Self {
            is_clear: true,
            ..self
        };
        let [top, bottom] = theme.veil().unwrap_or_default();
        // 白い文字は、白を濃く重ねた所で、黒い文字は、薄く重ねた所で、一番読みにくい。
        let veil = if self.is_dark() { top } else { bottom };
        let ground = over(veil, theme.dimmest());
        let theme = self.with(&TileColors {
            background: Some(to_rgb(ground)),
            ..TileColors::default()
        });
        // 板の色が、場所ごとに違う。1色で塗ると、そこだけ浮く。
        let [button, track, faint] = match self.is_dark() {
            true => [0.055, 0.2, 0.3].map(|share| alpha(1., share)),
            false => [0.06, 0.14, 0.26].map(|a| Rgba { a, ..self.text }),
        };
        Self {
            button,
            track,
            faint,
            is_clear: true,
            ..theme
        }
    }

    /// 地が暗く、文字が明るいか。
    pub fn is_dark(&self) -> bool {
        luminance(self.tile) < 0.4
    }

    /// すりガラスの絵の、文字が一番読みにくくなる色。
    fn dimmest(&self) -> Rgba {
        // 同じ明るさでも、色のある板に白を重ねると、灰色の板とは少し違う明るさになる。その分の余り。
        const SPARE: f32 = 1.1;
        let light = match self.is_dark() {
            true => GLASS_DARK * SPARE,
            false => GLASS_LIGHT / SPARE,
        };
        // `luminance` の逆。どちらの明るさも、直線の部分より明るい。
        let value = 1.055 * light.powf(1. / 2.4) - 0.055;
        alpha(value, 1.)
    }

    /// 透けたタイルに重ねる、上と下の白。透けなければ `None`。
    pub fn veil(&self) -> Option<[Rgba; 2]> {
        let shares = match self.is_dark() {
            true => [0.12, 0.05],
            false => [0.3, 0.14],
        };
        self.is_clear.then(|| shares.map(|share| alpha(1., share)))
    }

    /// 透けたタイルの、上の縁の光と、まわりの縁。
    pub fn rim(&self) -> [Rgba; 2] {
        match self.is_dark() {
            true => [0.3, 0.16],
            false => [0.9, 0.55],
        }
        .map(|share| alpha(1., share))
    }

    /// 浮かせるための、左上の光と右下の影。
    pub fn relief(&self) -> [Rgba; 2] {
        // 光と影は、タイルではなく、まわりの板に落ちる。
        match luminance(self.background) < 0.4 {
            true => [alpha(1., 0.075), alpha(0., 0.55)],
            // 灰色の影は、色のある板では濁る。
            false => [
                alpha(1., 0.9),
                Rgba {
                    a: 0.32,
                    ..mix(self.background, alpha(0., 1.), 0.65)
                },
            ],
        }
    }

    /// 板の塗り方。ガラスで、壁紙がなければ、2色を流す。
    pub fn board(&self) -> Background {
        if self.material != Material::Glass {
            return self.background.into();
        }
        let [from, to] = self.board_colors();
        linear_gradient(100., linear_color_stop(from, 0.), linear_color_stop(to, 1.))
    }

    /// `board` の両端の色。1色で塗る板なら、どちらも同じ。
    fn board_colors(&self) -> [Rgba; 2] {
        if self.material != Material::Glass {
            return [self.background; 2];
        }
        let colors = match self.has_own_board {
            true => [self.background, mix(self.background, self.accent, 0.3)],
            false => [0.18, 0.02].map(|turn| {
                let color = Hsla {
                    h: (Hsla::from(self.accent).h + turn).fract(),
                    s: 0.6,
                    l: if self.is_dark() { 0.3 } else { 0.85 },
                    a: 1.,
                };
                color.into()
            }),
        };
        colors.map(|color| self.temper(color))
    }

    /// `color` を、`board` のどこに描いても見える明るさに寄せる。設定画面の見本に重ねる、枠の色に使う。
    ///
    /// 板の色は利用者が選ぶので、決まった色の枠は、似た色の板に溶ける。
    pub fn visible_on_board(&self, color: Rgba) -> Rgba {
        let grounds = self.board_colors().into_iter();
        grounds.fold(color, |color, ground| away(color, ground, VISIBLE))
    }

    /// 壁紙に混ぜる色。板の色を、上の文字が十分に読める明るさまで寄せる。
    ///
    /// 読めるかどうかの境目の色では、いくら混ぜても足りず、壁紙が見えなくなる。
    fn tint(&self) -> Rgba {
        let end = if self.is_dark() { 0. } else { 1. };
        let is_enough = |color: &Rgba| match self.is_dark() {
            true => luminance(*color) <= GLASS_DARK * 0.4,
            false => luminance(*color) >= GLASS_LIGHT + 0.2,
        };
        (0..=50)
            .map(|step| mix(self.background, alpha(end, 1.), step as f32 / 50.))
            .find(is_enough)
            .unwrap_or(alpha(end, 1.))
    }

    /// 壁紙の `colors` に板の色を混ぜて、上の文字が読める明るさに収める。
    ///
    /// 混ぜる割合は、読みにくい所が `left` の割合に減るまで増やす。残りは、1つずつ収める。
    pub fn frosted(&self, colors: Vec<Rgba>, left: f32) -> Vec<Rgba> {
        let tint = self.tint();
        let is_hard = |color: &Rgba, share| {
            let light = luminance(mix(*color, tint, share));
            match self.is_dark() {
                true => light > GLASS_DARK,
                false => light < GLASS_LIGHT,
            }
        };
        // 割合を決めるだけなので、全部は見ない。
        let some: Vec<_> = colors.iter().step_by(13).collect();
        let most = (some.len() as f32 * left) as usize;
        let share = (0..18)
            .map(|step| step as f32 * 0.05)
            .find(|share| some.iter().filter(|color| is_hard(color, *share)).count() <= most)
            .unwrap_or(0.9);
        let settle = |color| self.temper(mix(color, tint, share));
        colors.into_iter().map(settle).collect()
    }

    /// すりガラスの絵の色を、上の文字が読める明るさに収める。
    pub fn temper(&self, color: Rgba) -> Rgba {
        let light = luminance(color);
        match self.is_dark() {
            // 鮮やかさを残すために、黒を混ぜずに、全体を暗くする。
            true if light > GLASS_DARK => {
                let scaled = |share: f32| {
                    let [r, g, b] = [color.r, color.g, color.b].map(|value| value * share);
                    Rgba { r, g, b, a: 1. }
                };
                // 明るさは、色の値の 2.2 乗くらいに比例する。端数は、収まるまで少しずつ減らす。
                let mut share = (GLASS_DARK / light).powf(1. / 2.2);
                while luminance(scaled(share)) > GLASS_DARK {
                    share *= 0.99;
                }
                scaled(share)
            }
            false if light < GLASS_LIGHT => {
                // 白を混ぜた割合と、明るさの増え方は、比例しない。足りるまで増やす。
                (1..=50)
                    .map(|step| mix(color, alpha(1., 1.), step as f32 / 50.))
                    .find(|color| luminance(*color) >= GLASS_LIGHT)
                    .unwrap_or(alpha(1., 1.))
            }
            _ => color,
        }
    }

    /// 板、タイル、文字、強調の色から、残りの色を求めた配色。
    fn own(self, [background, tile, text, accent]: [u32; 4]) -> Self {
        let theme = self.with(&TileColors {
            accent: Some(Rgb(accent)),
            background: Some(Rgb(tile)),
            text: Some(Rgb(text)),
        });
        // 明るさだけを変えた色は、鮮やかすぎる。上の文字が読めるまで、タイルの色を混ぜる。
        let pressed = (0..100)
            .map(|step| mix(theme.accent, theme.tile, step as f32 / 100.))
            .find(|color| contrast(*color, theme.text) >= LEGIBLE)
            .filter(|color| contrast(*color, theme.tile) >= DISTINCT);
        let background = rgb(background);
        let [dot, other_dot] = dots(background);
        Self {
            background,
            pressed: pressed.unwrap_or(theme.pressed),
            dot,
            other_dot,
            ..theme
        }
    }

    /// 1枚のタイルだけの色を重ねる。決めていない色は、決めた色に合わせて読めるようにする。
    pub fn with(self, colors: &TileColors) -> Self {
        let [accent, background, text] = [colors.accent, colors.background, colors.text]
            .map(|color| color.map(|Rgb(color)| rgb(color)));
        let mut theme = self;
        if let Some(tile) = background {
            theme.is_clear = false;
            theme.tile = tile;
            theme.text = [self.text, rgb(0xf2f2f2), rgb(0x1c1e22), rgb(0xffffff)]
                .into_iter()
                .find(|text| contrast(*text, tile) >= READABLE)
                .unwrap_or(rgb(0x000000));
        }
        theme.text = text.unwrap_or(theme.text);
        if background.is_some() {
            theme.button = away(mix(theme.tile, theme.text, 0.08), theme.tile, 1.1);
            theme.track = away(mix(theme.tile, theme.text, 0.12), theme.tile, 1.2);
            theme.faint = away(mix(theme.tile, theme.text, 0.2), theme.tile, NOTICED);
            theme.holiday = away(self.holiday, theme.tile, READABLE);
            theme.saturday = away(self.saturday, theme.tile, READABLE);
            theme.warning = away(self.warning, theme.tile, VISIBLE);
            theme.done = away(self.done, theme.tile, READABLE);
            theme.set_accent(away(self.accent, theme.tile, VISIBLE));
        }
        if let Some(accent) = accent {
            theme.set_accent(accent);
        }
        if background.is_some() || text.is_some() {
            theme.muted = muted(theme.text, theme.tile);
            theme.failure = away(self.failure, theme.text, READABLE);
            theme.pressed = away(theme.pressed, theme.text, LEGIBLE);
            theme.pressed = away(theme.pressed, theme.tile, DISTINCT);
        }
        theme
    }

    /// 文字、強調の色、板の、タイルとのコントラスト。
    pub fn contrasts(&self) -> [f32; 3] {
        [self.text, self.accent, self.background].map(|color| contrast(color, self.tile))
    }

    /// 文字とタイルの色が近くて、読みにくいか。自動で決めた文字の色なら、ならない。
    pub fn is_hard_to_read(&self) -> bool {
        contrast(self.text, self.usual_ground()) < READABLE
    }

    /// 利用者が選んだ色を、タイルの上で見える明るさに寄せる。カレンダーの色に使う。
    ///
    /// 白の配色では、明るい色がタイルに溶けるため。
    pub fn visible(&self, color: Rgba) -> Rgba {
        away(color, self.tile, VISIBLE)
    }

    /// `icon` の色のアイコンが、タイルに溶けるか。
    pub fn hides(&self, icon: Rgba) -> bool {
        self.stands_out(icon, alpha(0., 0.)) < PLATE
    }

    /// タイルに重ねた `under` の上での、透けない `color` の見分けやすさ。
    ///
    /// 透けたタイルの色は、壁紙で変わる。一番明るい所と暗い所の、見分けにくいほうで比べる。その間の明るさの
    /// 色は、どこかで溶けるので、1 とする。
    fn stands_out(&self, color: Rgba, under: Rgba) -> f32 {
        let end = if self.is_dark() { 0. } else { 1. };
        let grounds = match self.veil() {
            Some([_, veil]) => [self.tile, over(veil, alpha(end, 1.))],
            None => [self.tile; 2],
        };
        let grounds = grounds.map(|tile| over(under, tile));
        let [is_brighter, is_brighter_there] =
            grounds.map(|ground| luminance(color) > luminance(ground));
        let [here, there] = grounds.map(|ground| contrast(color, ground));
        match is_brighter == is_brighter_there {
            true => here.min(there),
            false => 1.,
        }
    }

    /// ボタンのアイコンを載せる台の色。`icon` は、アイコンの色。絵の文字なら `None`。
    ///
    /// アイコンの色合いを、タイルに合わせて暗くするか、明るくする。
    pub fn icon_plate(&self, icon: Option<Rgba>) -> Rgba {
        let Some(icon) = icon else {
            return self.button;
        };
        let color = Hsla::from(icon);
        let shade = |l, tint: f32| {
            let s = color.s.min(tint);
            Rgba::from(Hsla { s, l, ..color })
        };
        let is_gray = icon.r.max(icon.g).max(icon.b) - icon.r.min(icon.g).min(icon.b) < GRAY;
        // `far` は、黒いアイコンが暗い台に、白いアイコンが明るい台に溶けるときに使う。黄色を暗くすると
        // 濁るので、暗いほうには色を付けない。
        let (near, far, least) = match self.is_dark() {
            true => (shade(0.24, TINT), shade(0.86, TINT), ON_PLATE),
            false => (shade(0.9, TINT), shade(0.3, 0.), ON_LIGHT),
        };
        let (near, least) = match is_gray {
            true => (self.button, ON_PLATE),
            false => (near, least),
        };
        let [found, other] = [near, far].map(|plate| self.stands_out(icon, plate));
        match found >= least || found >= other {
            true => near,
            false => far,
        }
    }

    /// `color` を、タイルの上の文字として読める明るさに寄せる。
    pub fn readable(&self, color: Rgba) -> Rgba {
        self.readable_on(color, self.tile)
    }

    /// `color` を、`ground` の上の文字として読める明るさに寄せる。
    pub fn readable_on(&self, color: Rgba, ground: Rgba) -> Rgba {
        away(color, ground, READABLE)
    }

    /// 透けたタイルの、壁紙の色を除いた、ふつうの色。
    pub fn usual_ground(&self) -> Rgba {
        over(self.tile_fill(), self.temper(self.background))
    }

    /// タイルを1色で塗るときの色。透けたタイルなら、透けた白。
    pub fn tile_fill(&self) -> Rgba {
        self.veil().map_or(self.tile, |[_, bottom]| bottom)
    }

    /// 音量の帯の、今の音量まで塗る色。上に `text` で名前と数字を書く。残りは `button` か、帯がタイル
    /// 全体なら `tile`。
    pub fn level(&self, is_master: bool) -> Rgba {
        if self.is_clear && !is_master {
            return self.quiet_level();
        }
        let color = match is_master {
            // 透けたタイルの `tile` は灰色なので、混ぜると濁る。
            true if self.is_clear => self.accent,
            true => mix(self.accent, self.tile, 0.45),
            false => mix(self.button, self.text, 0.2),
        };
        // 利用者がタイルの色を選ぶと、残りの色と近くなることがある。見分けられるまで、文字から離す。
        (0..)
            .map(|step| READABLE + 0.25 * step as f32)
            .take_while(|least| *least <= 21.)
            .map(|least| away(color, self.text, least))
            .find(|color| {
                [self.button, alpha(0., 0.)]
                    .into_iter()
                    .all(|rest| self.stands_out(*color, rest) >= APART)
            })
            // 透けたタイルでは、色合いの違いで見分ける。文字が読めることは、譲らない。
            .unwrap_or_else(|| away(color, self.text, READABLE))
    }

    /// 透けたタイルの上の、全体の音量でない帯の色。
    fn quiet_level(&self) -> Rgba {
        match self.is_dark() {
            true => alpha(1., 0.11),
            false => Rgba {
                a: 0.17,
                ..self.text
            },
        }
    }

    /// 消音している帯の、今の音量まで塗る色。
    pub fn muted_level(&self) -> Rgba {
        match self.is_clear {
            true => Rgba {
                a: self.quiet_level().a * 0.8,
                ..self.quiet_level()
            },
            false => mix(self.button, self.text, 0.08),
        }
    }

    /// 押している帯の、今の音量までの `level` と、残りの `rest` の色。`pressed` の1色で塗ると、音量が最大に
    /// なったように見える。
    ///
    /// 文字の色に近いほうへ、濃く重ねる。同じ濃さで重ねると2色が近づき、境目が消えることがある。
    pub fn held(&self, level: Rgba, rest: Rgba) -> [Rgba; 2] {
        let near = contrast(self.text, level) < contrast(self.text, rest);
        let shares = if near { [HELD, FAINT] } else { [FAINT, HELD] };
        [self.shaded(level, shares[0]), self.shaded(rest, shares[1])]
    }

    /// 押している間の、1色だけの帯の色。
    pub fn held_whole(&self, color: Rgba) -> Rgba {
        self.shaded(color, HELD)
    }

    /// 文字の色を `share` だけ重ねた `color`。
    fn shaded(&self, color: Rgba, share: f32) -> Rgba {
        let shade = Rgba {
            a: share,
            ..self.text
        };
        over(shade, color)
    }

    /// 透けた `color` を `share` だけ重ねた、タイルの色。
    pub fn tinted(&self, color: Rgba, share: f32) -> Rgba {
        mix(self.tile, color, share)
    }

    /// 曲の絵の代わりに置くアイコンの、台の色。左上と右下の順。`icon` は、アイコンの色。
    /// アイコンがなければ `None`。
    ///
    /// アイコンが台に溶けないように、暗いアイコンだけは、台を明るくする。
    pub fn plate(&self, icon: Option<Rgba>) -> [Rgba; 2] {
        let Some(icon) = icon else {
            return [self.button; 2];
        };
        let color = Hsla::from(icon);
        let shades = |lightness: [f32; 2]| {
            lightness.map(|l| {
                let s = color.s.min(0.55);
                Rgba::from(Hsla { s, l, ..color })
            })
        };
        if contrast(icon, rgb(0x000000)) < DIM {
            return shades([0.84, 0.72]);
        }
        // 黒に近づけていけば、必ず見分けられる。
        (0..=8)
            .map(|step| shades([0.34, 0.2].map(|lightness| lightness - 0.02 * step as f32)))
            .find(|&[bright, dark]| contrast(icon, mix(bright, dark, 0.5)) >= PLATE)
            .unwrap_or([rgb(0x000000); 2])
    }

    /// 強調の色と、それに付いて変わる色を、`accent` に合わせる。
    fn set_accent(&mut self, accent: Rgba) {
        // 配色ごとに決めた押した色は、式では作れない。
        if self.accent != accent {
            self.accent = accent;
            self.on_accent = on(accent);
            // 上の文字が読めるまで、文字から離れた明るさにする。
            self.pressed = away(accent, self.text, LEGIBLE);
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::new(&Look::default())
    }
}

/// AI の製品か、それを動かすアプリの印に書く文字と、その地の色。上には白で書く。
pub fn mark(name: &str) -> (String, Rgba) {
    let color = match name {
        "claude" => rgb(0xc4603d),
        "codex" => rgb(0x4a4f57),
        "antigravity" | "gemini" => rgb(0x3f7ee8),
        "cursor" => rgb(0x6b5bd2),
        _ => rgb(0x5a6472),
    };
    let letter = match name {
        // 「C」が3つ並ぶと、見分けられない。
        "codex" => "X".into(),
        "cursor" => "Cu".into(),
        "t3_code" => "T3".into(),
        _ => name.chars().take(1).flat_map(char::to_uppercase).collect(),
    };
    (letter, color)
}

/// 色が `background` の板の上に出す、今のページの点と、今でないページの点。
fn dots(background: Rgba) -> [Rgba; 2] {
    [(0.6, VISIBLE), (0.2, NOTICED)].map(|(share, least)| {
        let color = mix(background, on(background), share);
        away(color, background, least)
    })
}

/// `color` の上に書く文字の色。黒に近い色か、それで読みにくければ白。
pub fn on(color: Rgba) -> Rgba {
    [rgb(0x0b1220), rgb(0xffffff)]
        .into_iter()
        .find(|text| contrast(*text, color) >= READABLE)
        // 中くらいの明るさでは、どちらでも足りないことがある。
        .unwrap_or(rgb(0x000000))
}

/// `color` の明るさを、`from` とのコントラストが `least` になるまで離す。
fn away(color: Rgba, from: Rgba, least: f32) -> Rgba {
    const STEP: f32 = 0.01;
    let step = if luminance(from) > MIDDLE {
        -STEP
    } else {
        STEP
    };
    let mut found = color;
    let mut next = Hsla::from(color);
    // 白か黒まで変えても足りなければ、そこで止める。
    while contrast(found, from) < least && (0. ..=1.).contains(&next.l) {
        found = next.into();
        next.l += step;
    }
    found
}

/// 地が `tile` のときの、`text` より控えめな文字の色。
fn muted(text: Rgba, tile: Rgba) -> Rgba {
    (0..=9)
        .map(|step| mix(text, tile, 0.36 - 0.04 * step as f32))
        .find(|color| contrast(*color, tile) >= READABLE)
        // 文字だけでも読みにくい組み合わせを、利用者が選んだとき。
        .unwrap_or(text)
}

/// `from` を、`share` だけ `to` に近づけた色。
fn mix(from: Rgba, to: Rgba, share: f32) -> Rgba {
    let side = |from: f32, to: f32| from + (to - from) * share;
    Rgba {
        r: side(from.r, to.r),
        g: side(from.g, to.g),
        b: side(from.b, to.b),
        a: from.a,
    }
}

/// `color` を `under` に重ねた色。どちらも、透けていてよい。
pub fn over(color: Rgba, under: Rgba) -> Rgba {
    let a = color.a + under.a * (1. - color.a);
    if a == 0. {
        return color;
    }
    let share = color.a / a;
    Rgba {
        a,
        ..mix(under, color, share)
    }
}

/// 濃さが `share` の、灰色。`value` は、黒なら 0、白なら 1。
fn alpha(value: f32, share: f32) -> Rgba {
    Rgba {
        r: value,
        g: value,
        b: value,
        a: share,
    }
}

fn to_rgb(color: Rgba) -> Rgb {
    let [r, g, b] = [color.r, color.g, color.b].map(|value| (value * 255.).round() as u32);
    Rgb(r << 16 | g << 8 | b)
}

/// 2色のコントラスト。1 から 21 まで。WCAG の式で求める。
pub fn contrast(a: Rgba, b: Rgba) -> f32 {
    let (a, b) = (luminance(a) + 0.05, luminance(b) + 0.05);
    a.max(b) / a.min(b)
}

/// 黒を 0、白を 1 とした明るさ。
fn luminance(color: Rgba) -> f32 {
    let linear = |value: f32| match value <= 0.04045 {
        true => value / 12.92,
        false => ((value + 0.055) / 1.055).powf(2.4),
    };
    0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn theme(colors: Colors, accent: Option<u32>) -> Theme {
        Theme::new(&Look {
            colors,
            accent: accent.map(Rgb),
            ..Look::default()
        })
    }

    /// RGB のそれぞれを、`step` 刻みで変えた色。
    fn every_color(step: usize) -> impl Iterator<Item = u32> {
        let values = move || (0..=255).step_by(step);
        values().flat_map(move |r| {
            values().flat_map(move |g| values().map(move |b| r << 16 | g << 8 | b))
        })
    }

    /// カレンダーの色は、どの配色でもタイルに対して 3 以上になる。
    #[test]
    fn calendar_colors_stay_visible() {
        for colors in Colors::ALL {
            let theme = theme(colors, None);
            for index in 0..6 {
                let color = gpui::rgb(crate::config::calendar_color(index).0);
                let seen = theme.visible(color);
                let found = contrast(seen, theme.tile);
                assert!(found >= 3., "{colors:?} {index} は {found}");
            }
        }
    }

    /// 見本に重ねる枠は、どの色の板でも、ガラスの2色のどちらでも見える。
    #[test]
    fn frames_stand_out_on_any_board() {
        const ACCENT: u32 = 0x5b9dff;
        const PROBLEM: u32 = 0xf28b82;
        let check = |look: Look| {
            let theme = Theme::new(&look);
            for color in [ACCENT, PROBLEM].map(rgb) {
                let seen = theme.visible_on_board(color);
                for ground in theme.board_colors() {
                    let found = contrast(seen, ground);
                    assert!(found >= VISIBLE, "{ground:?} に {seen:?} は {found}");
                }
            }
        };
        for material in [Material::Flat, Material::Soft, Material::Glass] {
            for colors in Colors::ALL {
                let look = Look {
                    material,
                    ..Look::default().preset(colors)
                };
                check(Look { material, ..look });
                for background in every_color(51).chain([ACCENT, PROBLEM]) {
                    check(Look {
                        background: Some(Rgb(background)),
                        ..look
                    });
                }
            }
        }
        // 元の色で見えるなら、変えない。
        let gray = theme(Colors::Gray, None);
        assert_eq!(gray.visible_on_board(rgb(ACCENT)), rgb(ACCENT));
    }

    /// 台は、どの色のアイコンからも見分けられる。
    #[test]
    fn plate_stands_apart_from_the_icon() {
        let theme = theme(Colors::Gray, None);
        for icon in every_color(51).map(rgb) {
            let [bright, dark] = theme.plate(Some(icon));
            let center = mix(bright, dark, 0.5);
            let found = contrast(icon, center);
            assert!(found >= PLATE, "{icon:?} は {found}");
        }
        assert_eq!(theme.plate(None), [theme.button; 2]);
    }

    #[test]
    fn only_colors_close_to_each_other_are_hard_to_read() {
        const WHITE: Rgb = Rgb(0xffffff);
        const BLACK: Rgb = Rgb(0x000000);
        for colors in Colors::ALL {
            for material in [Material::Flat, Material::Soft, Material::Glass] {
                let look = Look {
                    material,
                    ..Look::default().preset(colors)
                };
                assert!(
                    !Theme::new(&look).is_hard_to_read(),
                    "{colors:?} {material:?}"
                );
                // 文字を決めなければ、タイルをどの色にしても読める。
                for tile in every_color(51) {
                    let look = Look {
                        tile: Some(Rgb(tile)),
                        ..look
                    };
                    assert!(!Theme::new(&look).is_hard_to_read(), "{look:?}");
                }
            }
        }
        for (tile, text, is_hard) in [
            (WHITE, WHITE, true),
            (BLACK, BLACK, true),
            (WHITE, BLACK, false),
            (BLACK, WHITE, false),
        ] {
            let look = Look {
                tile: Some(tile),
                text: Some(text),
                ..Look::default()
            };
            assert_eq!(Theme::new(&look).is_hard_to_read(), is_hard);
            let colors = TileColors {
                background: Some(tile),
                text: Some(text),
                accent: None,
            };
            let one = Theme::new(&Look::default()).with(&colors);
            assert_eq!(one.is_hard_to_read(), is_hard);
        }
    }

    /// どんな壁紙の上でも、透けたタイルの文字を読める。
    #[test]
    fn glass_is_readable_over_any_wallpaper() {
        for colors in Colors::ALL {
            let theme = Theme::new(&Look {
                colors,
                material: Material::Glass,
                ..Look::default()
            });
            let veil = theme.veil().expect("透けたタイル");
            for wallpaper in every_color(17).map(rgb) {
                let board = theme.temper(wallpaper);
                for tile in veil.map(|white| over(white, board)) {
                    for (name, over, least) in [
                        ("文字", theme.text, 5.5),
                        ("控えめな文字", theme.muted, READABLE),
                        ("祝日", theme.holiday, READABLE),
                        ("土曜", theme.saturday, READABLE),
                        ("強調", theme.accent, VISIBLE),
                        ("警告", theme.warning, VISIBLE),
                    ] {
                        let found = contrast(over, tile);
                        assert!(found >= least, "{colors:?} {wallpaper:?} の{name}: {found}");
                    }
                    for bar in [theme.button, theme.level(false), theme.muted_level()] {
                        let found = contrast(theme.text, over(bar, tile));
                        assert!(found >= READABLE, "{colors:?} {wallpaper:?} の帯: {found}");
                    }
                }
                let bars = [theme.level(false), theme.button];
                let [level, rest] = bars.map(|bar| over(bar, over(veil[0], board)));
                let found = contrast(level, rest);
                assert!(found >= 1.1, "{colors:?} {wallpaper:?} の帯の境: {found}");
                // 音量のタイルの全体が帯になるときは、タイルの白に、もう1度重ねる。
                for level in [theme.level(false), theme.muted_level()] {
                    let rest = over(theme.tile_fill(), board);
                    let found = contrast(over(level, rest), rest);
                    assert!(found >= 1.1, "{colors:?} {wallpaper:?} の全体の帯: {found}");
                }
            }
            assert!(contrast(theme.text, theme.level(true)) >= READABLE);
            let ground = theme.usual_ground();
            let [now, other] = [theme.dot, theme.other_dot].map(|dot| contrast(dot, ground));
            assert!(
                now >= VISIBLE && other >= NOTICED && now > other * 1.5,
                "{colors:?} の点"
            );
        }
    }

    /// 透けたタイルに溶けるアイコンには、どんな壁紙の上でも、台を敷く。
    #[test]
    fn icon_that_melts_into_glass_gets_a_plate() {
        for colors in [Colors::Night, Colors::Dawn, Colors::Coffee] {
            let theme = Theme::new(&Look {
                material: Material::Glass,
                ..Look::default().preset(colors)
            });
            let veil = theme.veil().expect("透けたタイル");
            for icon in every_color(51).map(rgb).filter(|icon| !theme.hides(*icon)) {
                for wallpaper in every_color(51).map(rgb) {
                    let board = theme.temper(wallpaper);
                    for tile in veil.map(|white| over(white, board)) {
                        let found = contrast(icon, tile);
                        assert!(
                            found >= PLATE * 0.95,
                            "{colors:?} {icon:?} {wallpaper:?}: {found}"
                        );
                    }
                }
            }
        }
    }

    /// 明るさの合わない色を板に選んでも、壁紙の色が残る。
    #[test]
    fn any_board_color_leaves_the_wallpaper_visible() {
        for (colors, board) in [
            (Colors::Night, 0xffffff),
            (Colors::Night, 0xff0000),
            (Colors::Dawn, 0x000000),
            (Colors::Wisteria, 0xd9d0ec),
        ] {
            let theme = Theme::new(&Look {
                background: Some(Rgb(board)),
                material: Material::Glass,
                ..Look::default().preset(colors)
            });
            let wallpaper = [rgb(0x2050c0), rgb(0xc03050)];
            let [blue, red] = theme.frosted(wallpaper.into(), 0.)[..] else {
                panic!("色の数が変わった");
            };
            assert!(
                blue.b - blue.r > red.b - red.r + 0.05,
                "{colors:?} {board:06x}"
            );
            for color in [blue, red] {
                assert_eq!(theme.temper(color), color, "読める明るさ");
            }
        }
    }

    /// 色を決めたタイルは、ガラスでも透けない。
    #[test]
    fn tile_with_its_own_color_is_not_clear() {
        let glass = Look {
            colors: Colors::Night,
            ..Look::default().preset(Colors::Night)
        };
        let theme = Theme::new(&glass);
        assert!(theme.veil().is_some());
        let own = TileColors {
            background: Some(Rgb(0x123456)),
            ..TileColors::default()
        };
        let tile = theme.with(&own);
        assert_eq!((tile.veil(), tile.tile), (None, rgb(0x123456)));
        assert_eq!(tile.button.a, 1.);
        let accent = TileColors {
            accent: Some(Rgb(0xff0000)),
            ..TileColors::default()
        };
        assert!(theme.with(&accent).veil().is_some());
        let whole = Theme::new(&Look {
            tile: Some(Rgb(0x123456)),
            ..glass
        });
        assert_eq!(whole.veil(), None);
    }

    /// やわらかでは、板とタイルが同じ色。板の色を決めたら、それに従う。
    #[test]
    fn soft_board_has_the_color_of_the_tiles() {
        for colors in Colors::ALL {
            let look = Look {
                material: Material::Soft,
                ..Look::default().preset(colors)
            };
            let theme = Theme::new(&look);
            assert_eq!(theme.background, theme.tile, "{colors:?}");
            let own = Theme::new(&Look {
                background: Some(Rgb(0x445566)),
                ..look
            });
            assert_eq!((own.background, own.tile), (rgb(0x445566), theme.tile));
        }
    }

    /// ボタンのアイコンは、どの配色でも、台に溶けない。
    #[test]
    fn icon_never_melts_into_its_plate() {
        for colors in Colors::ALL {
            let theme = theme(colors, None);
            for icon in every_color(17).map(rgb) {
                let plate = theme.icon_plate(Some(icon));
                let least = match luminance(plate) < 0.4 {
                    true => ON_PLATE,
                    false => ON_LIGHT,
                };
                let found = contrast(icon, plate);
                assert!(
                    found >= least,
                    "{colors:?} {icon:?} は {plate:?} に {found}"
                );
            }
            let is_light = |icon| {
                let plate = theme.icon_plate(Some(rgb(icon)));
                luminance(over(plate, theme.tile)) > 0.4
            };
            assert!(is_light(0x000000), "{colors:?} の黒は、いつも明るい台");
            assert!(!is_light(0xffffff), "{colors:?} の白は、いつも暗い台");
        }
    }

    #[test]
    fn contrast_follows_wcag() {
        for (a, b, expected) in [
            (0x000000, 0xffffff, 21.),
            (0x777777, 0xffffff, 4.48),
            (0xff0000, 0x0000ff, 2.15),
        ] {
            let found = contrast(rgb(a), rgb(b));
            assert!((found - expected).abs() < 0.01, "{found}");
        }
    }

    #[test]
    fn every_palette_is_readable() {
        for colors in Colors::ALL {
            let theme = theme(colors, None);
            for (name, over, under, least) in [
                ("文字", theme.text, theme.tile, 7.),
                ("控えめな文字", theme.muted, theme.tile, 4.5),
                ("失敗の文字", theme.text, theme.failure, 4.5),
                ("誤りの文字", theme.text, theme.error, 4.5),
                ("祝日", theme.holiday, theme.tile, 4.5),
                ("土曜", theme.saturday, theme.tile, 4.5),
                ("強調", theme.accent, theme.tile, 3.),
                ("強調の上の文字", theme.on_accent, theme.accent, 4.5),
                ("押した色の上の文字", theme.text, theme.pressed, 3.),
            ] {
                let found = contrast(over, under);
                assert!(found >= least, "{colors:?} の{name}: {found}");
            }
        }
    }

    /// 板とタイルの色を、どう組み合わせても、板の上の点が見える。
    #[test]
    fn dots_stand_out_on_any_board() {
        for background in every_color(51) {
            for tile in every_color(51) {
                let theme = Theme::new(&Look {
                    background: Some(Rgb(background)),
                    tile: Some(Rgb(tile)),
                    ..Look::default()
                });
                assert_eq!(theme.background, rgb(background));
                assert_eq!(theme.tile, rgb(tile));
                for (name, over, under, least) in [
                    ("一覧の印", theme.faint, theme.tile, 1.3),
                    ("文字", theme.text, theme.tile, 4.5),
                    ("誤りの文字", theme.text, theme.error, 4.5),
                ] {
                    let found = contrast(over, under);
                    assert!(
                        found >= least,
                        "{background:06x} {tile:06x} の{name}: {found}"
                    );
                }
                check_dots(&theme);
            }
        }
        for colors in Colors::ALL {
            check_dots(&theme(colors, None));
            // 読みにくい文字の色を選んでも、点は見える。
            check_dots(&Theme::new(&Look {
                text: Some(Rgb(0x1c1e22)),
                ..Look::default().preset(colors)
            }));
        }
    }

    /// どちらの点も見えて、今のページの点のほうが目立つ。
    fn check_dots(theme: &Theme) {
        let dots = [theme.dot, theme.other_dot];
        let [now, other] = dots.map(|dot| contrast(dot, theme.background));
        let is_clear = now >= VISIBLE && other >= NOTICED && now > other * 1.5;
        assert!(is_clear, "{now} {other} {:?}", theme.background);
    }

    /// 全部の色を見て決めた配色では、点の色も、決めたままにする。
    #[test]
    fn dots_of_the_chosen_palettes_are_as_chosen() {
        for colors in [Colors::Gray, Colors::White] {
            let theme = theme(colors, None);
            assert_eq!((theme.dot, theme.other_dot), (theme.muted, theme.faint));
        }
    }

    /// 人を待つエージェントと、進んでいる予定の行。色を敷くと、薄い文字は読みにくくなる。
    #[test]
    fn text_is_readable_on_tinted_rows() {
        for colors in Colors::ALL {
            let theme = theme(colors, None);
            for (color, share) in [(theme.warning, 0.22), (theme.accent, 0.18)] {
                let ground = theme.tinted(color, share);
                for over in [theme.text, theme.muted, color].map(|c| theme.readable_on(c, ground)) {
                    let found = contrast(over, ground);
                    assert!(found >= READABLE, "{colors:?}: {found}");
                }
                assert!(contrast(theme.text, ground) >= READABLE, "{colors:?}");
            }
        }
    }

    #[test]
    fn text_stays_readable_on_any_accent() {
        for colors in Colors::ALL {
            for accent in every_color(15) {
                let theme = theme(colors, Some(accent));
                assert_eq!(theme.accent, rgb(accent));
                let on_accent = contrast(theme.on_accent, theme.accent);
                assert!(on_accent >= 4.5, "{accent:06x}: {on_accent}");
                let on_pressed = contrast(theme.text, theme.pressed);
                assert!(on_pressed >= 3., "{colors:?} {accent:06x}: {on_pressed}");
            }
        }
    }

    #[test]
    fn accent_changes_the_pressed_color_unless_it_is_the_one_of_the_palette() {
        for (colors, accent) in [(Colors::Gray, 0x5b9dff), (Colors::White, 0x2563eb)] {
            let default = theme(colors, None).pressed;
            assert_eq!(theme(colors, Some(accent)).pressed, default);
            assert_ne!(theme(colors, Some(0xf472b6)).pressed, default);
        }
    }

    #[test]
    fn tile_without_its_own_colors_looks_like_the_others() {
        for colors in Colors::ALL {
            for accent in [None, Some(0xf472b6)] {
                let theme = theme(colors, accent);
                let tile = theme.with(&TileColors::default());
                assert_eq!(format!("{tile:?}"), format!("{theme:?}"));
            }
        }
    }

    #[test]
    fn everything_stays_readable_on_any_tile_color() {
        for colors in Colors::ALL {
            for tile in every_color(15) {
                let theme = theme(colors, None).with(&TileColors {
                    background: Some(Rgb(tile)),
                    ..TileColors::default()
                });
                assert_eq!(theme.tile, rgb(tile));
                for (name, over, under, least) in [
                    ("文字", theme.text, theme.tile, 4.5),
                    ("控えめな文字", theme.muted, theme.tile, 4.5),
                    ("失敗の文字", theme.text, theme.failure, 4.5),
                    ("祝日", theme.holiday, theme.tile, 4.5),
                    ("土曜", theme.saturday, theme.tile, 4.5),
                    ("強調", theme.accent, theme.tile, 3.),
                    ("残りの少ない棒", theme.warning, theme.tile, 3.),
                    ("強調の上の文字", theme.on_accent, theme.accent, 4.5),
                    ("ボタンの絵", theme.text, theme.button, 3.),
                    ("押した色の上の文字", theme.text, theme.pressed, 3.),
                    ("押した色", theme.pressed, theme.tile, 1.3),
                    ("棒の地", theme.track, theme.tile, 1.2),
                    ("ボタン", theme.button, theme.tile, 1.1),
                ] {
                    let found = contrast(over, under);
                    assert!(found >= least, "{colors:?} {tile:06x} の{name}: {found}");
                }
            }
        }
    }

    /// 帯の、音量のところと残りが見分けられて、どちらの上の文字も読める。
    #[test]
    fn volume_bars_are_readable_on_any_tile_color() {
        let check = |theme: &Theme, name: &str| {
            let [held, held_rest] = theme.held(theme.level(true), theme.tile);
            for (part, over, under, least) in [
                ("全体の音量の上の文字", theme.text, theme.level(true), 4.5),
                (
                    "アプリの音量の上の文字",
                    theme.text,
                    theme.level(false),
                    4.5,
                ),
                ("消音の上の文字", theme.text, theme.muted_level(), 3.),
                ("押している音量の上の文字", theme.text, held, 3.),
                ("押している音量と残り", held, held_rest, 1.1),
                ("全体の音量と残り", theme.level(true), theme.button, 1.15),
                ("アプリの音量と残り", theme.level(false), theme.button, 1.15),
                ("全体の音量とタイル", theme.level(true), theme.tile, 1.15),
            ] {
                let found = contrast(over, under);
                assert!(found >= least, "{name} の{part}: {found}");
            }
        };
        for colors in Colors::ALL {
            check(&theme(colors, None), &format!("{colors:?}"));
            for tile in every_color(15) {
                let theme = theme(colors, None).with(&TileColors {
                    background: Some(Rgb(tile)),
                    ..TileColors::default()
                });
                check(&theme, &format!("{colors:?} {tile:06x}"));
            }
        }
    }

    #[test]
    fn text_color_chosen_for_a_tile_leads_the_quiet_text() {
        for (background, text) in [(None, 0xffe08a), (Some(0x204060), 0xffe08a)] {
            let theme = theme(Colors::Gray, None).with(&TileColors {
                background: background.map(Rgb),
                text: Some(Rgb(text)),
                ..TileColors::default()
            });
            assert_eq!(theme.text, rgb(text));
            assert!(contrast(theme.muted, theme.tile) >= 4.5);
            assert!(contrast(theme.muted, theme.tile) < contrast(theme.text, theme.tile));
            // 元の控えめな文字は、灰色。
            assert!(theme.muted.r > theme.muted.b * 1.2, "{:?}", theme.muted);
        }
    }

    #[test]
    fn colors_chosen_by_the_user_are_used_as_they_are() {
        let chosen = TileColors {
            accent: Some(Rgb(0x101010)),
            background: Some(Rgb(0x141414)),
            text: Some(Rgb(0x181818)),
        };
        for colors in Colors::ALL {
            let theme = theme(colors, Some(0xf472b6)).with(&chosen);
            assert_eq!(theme.accent, rgb(0x101010));
            assert_eq!(theme.tile, rgb(0x141414));
            assert_eq!(theme.text, rgb(0x181818));
        }
    }

    #[test]
    fn accent_of_a_tile_works_like_the_one_of_the_look() {
        let tile = TileColors {
            accent: Some(Rgb(0x2dd4bf)),
            ..TileColors::default()
        };
        for colors in Colors::ALL {
            let (whole, one) = (theme(colors, Some(0x2dd4bf)), theme(colors, None));
            assert_eq!(format!("{:?}", one.with(&tile)), format!("{whole:?}"));
        }
    }

    #[test]
    fn shape_follows_the_look() {
        let theme = Theme::new(&Look {
            radius: 24,
            gap: 4,
            ..Look::default()
        });
        assert_eq!((theme.radius, theme.tile_gap), (px(24.), px(4.)));
        assert_eq!(theme.inner_radius, px(12.));
    }

    #[test]
    fn parts_of_a_tile_are_never_farther_apart_than_the_tiles() {
        for gap in Look::GAP {
            let theme = Theme::new(&Look {
                gap,
                ..Look::default()
            });
            assert!(theme.gap <= theme.tile_gap, "{gap}");
        }
    }
}
