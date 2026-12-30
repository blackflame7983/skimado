//! `picture` のタイルと、設定画面の見本に出す画像。読むのと、次に替えるのを、見えている間だけ行う。

use std::{
    collections::HashMap,
    hash::{BuildHasher as _, RandomState},
    mem,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use gpui::{
    AppContext as _, AsyncApp, Bounds, Context, Img, ObjectFit, Pixels, Point, RenderImage, Size,
    Styled as _, StyledImage as _, Task, WeakEntity, img, point,
};

use super::icons;
use crate::{
    config::{Fit, Picture},
    picture::{self, Ask, Moving, Shown, Step, Trouble, mark_of, mark_of_all},
    platform::showing,
};

/// 前の大きさの絵を代わりに出せるときに、読み直すまで待つ時間。
///
/// ドックの縁を引いている間は、大きさが変わり続ける。
const SETTLE: Duration = Duration::from_millis(200);

/// 読めなかったあと、もう一度試すまでの時間。サインインした直後は、つながっていない場所がある。
const RETRY: Duration = Duration::from_secs(60);

/// 動く SVG を描き直す間隔。
const FRAME: Duration = Duration::from_millis(33);

/// 描くのにかかった時間の、この倍は休む。重い SVG で、CPU を使い続けないようにする。
const REST: u32 = 4;

/// 見本が、ドックの出している画像を確かめる間隔。
const GLANCE: Duration = Duration::from_secs(1);

/// 画像を出す画面。読み終えると、描き直される。
pub trait HasPictures: Sized + 'static {
    fn pictures(&mut self) -> &mut Pictures;

    /// 今見えている所に、`picture` のタイルがあるか。
    fn shows_picture(&self, picture: &Picture) -> bool;
}

/// 出し方と、タイルの幅と高さ。物理ピクセル。
type Key = (Picture, [u32; 2]);

/// ドックかダッシュボードの画像。前に見ていたページの分も、タイルの大きさの1枚ずつだけ残す。
#[derive(Default)]
pub struct Pictures {
    /// 最後に描いた、ドックかダッシュボードの大きさ、タイルの間、倍率。
    fitted: Option<(Size<Pixels>, Pixels, f32)>,
    shows: HashMap<Key, Show>,
    /// ドックかダッシュボードが、画面に出ているか。
    pub is_awake: bool,
    /// 自分では替えず、ドックが出している画像に合わせるか。
    is_mirror: bool,
}

/// 1つの出し方の、今の画像。
pub struct Show {
    file: Option<PathBuf>,
    /// 順に出せる画像の数。
    count: usize,
    pub image: Option<Arc<RenderImage>>,
    /// 最後に読めなかった理由。前の画像があれば、それを出し続ける。
    pub trouble: Option<Trouble>,
    seed: u64,
    /// この大きさで、一度でも読み終えたか。
    has_tried: bool,
    /// 次に読む時刻。替えるものがなければ `None`。
    due: Option<Instant>,
    /// 大きさだけが違う絵を、代わりに出しているか。
    is_stretched: bool,
    /// 最後に合わせた、ドックの画像の印。合うファイルがなくても、くり返し探さない。
    asked: Option<u64>,
    /// 押されて、次の画像を読んでいるか。
    is_turning: bool,
    /// 最後に大きさが変わってから、描いたか。
    is_drawn: bool,
    /// 最後に描き直しを頼んでから、描いたか。大きさが変わると、前の大きさのものは描かれなくなる。
    is_fresh: bool,
    /// 読んでいるか、次に読むのを待っている。破棄すると、やめる。
    work: Option<Task<()>>,
    moving: Option<Arc<Moving>>,
    /// 動き始めた時刻。
    began: Instant,
    /// 動かしている間だけある。破棄すると、止まる。
    motion: Option<Task<()>>,
}

impl Show {
    /// `last` は、同じ画像を出している、前のもの。`is_stretched` なら、違うのは大きさだけ。
    fn new(last: Option<&Self>, is_stretched: bool) -> Self {
        Self {
            file: last.and_then(|last| last.file.clone()),
            count: last.map_or(0, |last| last.count),
            image: last.and_then(|last| last.image.clone()),
            trouble: None,
            seed: last.map_or_else(|| RandomState::new().hash_one(()), |last| last.seed),
            has_tried: false,
            due: None,
            is_stretched,
            asked: None,
            is_turning: false,
            is_drawn: true,
            is_fresh: true,
            work: None,
            moving: None,
            began: last.map_or_else(Instant::now, |last| last.began),
            motion: None,
        }
    }

    /// 次にすることと、それまでの時間。何もしなくてよければ `None`。
    fn next(&self, now: Instant) -> Option<(Step, Duration)> {
        if self.is_turning {
            return Some((Step::Next, Duration::ZERO));
        }
        if !self.has_tried {
            let wait = if self.is_stretched {
                SETTLE
            } else {
                Duration::ZERO
            };
            return Some((Step::Stay, wait));
        }
        let step = self.trouble.map_or(Step::Next, |_| Step::Stay);
        Some((step, self.due?.saturating_duration_since(now)))
    }

    fn store(&mut self, got: Result<Shown, Trouble>, every: Duration, now: Instant) {
        self.has_tried = true;
        self.is_turning = false;
        match got {
            Ok(shown) => {
                if self.file.as_ref() != Some(&shown.file) {
                    self.began = now;
                }
                self.moving = shown.moving.map(Arc::new);
                self.motion = None;
                self.file = Some(shown.file);
                self.count = shown.count;
                self.image = Some(icons::render_image(icons::pixels(shown.pixels)));
                self.trouble = None;
                self.due = (shown.count > 1).then(|| now + every);
            }
            Err(trouble) => {
                self.trouble = Some(trouble);
                self.due = Some(now + RETRY);
            }
        }
    }

    fn can_turn(&self) -> bool {
        self.count > 1
    }
}

impl Pictures {
    /// 設定画面の見本のもの。
    pub fn mirror() -> Self {
        Self {
            is_mirror: true,
            ..Self::default()
        }
    }

    /// 大きさが変わっていたら、使わなくなった大きさの絵を捨てる。
    pub fn fit(&mut self, area: Size<Pixels>, gap: Pixels, scale: f32) {
        let fitted = Some((area, gap, scale));
        if self.fitted != fitted {
            self.fitted = fitted;
            self.forget_unused();
        }
    }

    /// 前の `forget_unused` から、一度も描いていないものを捨てる。
    pub fn forget_unused(&mut self) {
        self.shows.retain(|_, show| mem::take(&mut show.is_drawn));
    }

    /// 作り直す画面に渡す。途中の仕事は、新しい画面が続きから行う。
    pub fn hand_over(&mut self) -> Self {
        let mut pictures = mem::take(self);
        pictures.forget_unused();
        for show in pictures.shows.values_mut() {
            show.work = None;
            show.motion = None;
        }
        pictures
    }

    /// `size` のタイルに出す、`picture` の今の画像。まだなら読み始める。
    pub fn get<T: HasPictures>(
        &mut self,
        picture: &Picture,
        size: [u32; 2],
        cx: &Context<T>,
    ) -> &Show {
        let key = (picture.clone(), size);
        if !self.shows.contains_key(&key) {
            // 見せ方や位置だけを変えたときも、同じ画像から続ける。
            let others = self.shows.iter();
            let others = others
                .filter(|((other, _), show)| other.shares_files(picture) && show.image.is_some());
            let last = others.max_by_key(|((other, _), _)| other == picture);
            let is_stretched = last.is_some_and(|((other, _), _)| other == picture);
            let show = Show::new(last.map(|(_, show)| show), is_stretched);
            self.shows.insert(key.clone(), show);
        }
        self.work(&key, cx);
        self.animate(&key, cx);
        let show = self.shows.get_mut(&key).expect("すぐ上で入れた");
        show.is_drawn = true;
        show.is_fresh = true;
        show
    }

    /// `picture` を押すと、次の画像に進むか。
    pub fn can_turn(&self, picture: &Picture) -> bool {
        let mut shows = self.shows.iter();
        shows.any(|((other, _), show)| other == picture && show.can_turn())
    }

    /// `picture` のタイルに、今出しているファイル。
    #[cfg(test)]
    pub fn file(&self, picture: &Picture) -> Option<&std::path::Path> {
        let mut shows = self.shows.iter();
        let (_, show) = shows.find(|((other, _), _)| other == picture)?;
        show.file.as_deref()
    }

    /// `picture` の、読み終えた画像。
    pub fn image(&self, picture: &Picture) -> Option<&Arc<RenderImage>> {
        let mut shows = self.shows.iter();
        shows.find_map(|((other, _), show)| show.image.as_ref().filter(|_| other == picture))
    }

    /// 次の画像に進める。
    pub fn turn<T: HasPictures>(&mut self, picture: &Picture, size: [u32; 2], cx: &Context<T>) {
        let key = (picture.clone(), size);
        let show = self.shows.get_mut(&key);
        if let Some(show) = show.filter(|show| show.can_turn() && !show.is_turning) {
            show.is_turning = true;
            show.work = None;
            self.work(&key, cx);
        }
    }

    /// `key` を読んでいないか、待っていなければ、始める。
    fn work<T: HasPictures>(&mut self, key: &Key, cx: &Context<T>) {
        let scale = self.fitted.map_or(1., |(.., scale)| scale);
        let Some(show) = self.shows.get_mut(key).filter(|show| show.work.is_none()) else {
            return;
        };
        let Some((mut step, mut wait)) = show.next(Instant::now()) else {
            return;
        };
        let is_mirror = self.is_mirror;
        if is_mirror && step == Step::Next {
            wait = GLANCE;
        }
        if is_mirror && let Some(asked) = showing::read(mark_of_all(&key.0)) {
            step = Step::To(asked);
        }
        let last_asked = show.asked;
        let mut ask = Ask {
            picture: key.0.clone(),
            last: show.file.clone(),
            step,
            seed: show.seed,
            size: key.1,
            scale,
        };
        let key = key.clone();
        show.work = Some(cx.spawn(async move |screen, cx| {
            if !wait.is_zero() {
                cx.background_executor().timer(wait).await;
                let is_seen = screen.update(cx, |screen, _| {
                    let is_seen = screen.shows_picture(&key.0);
                    if !is_seen {
                        // 見えたときに、続きから始める。
                        screen.pictures().rest(&key);
                    }
                    is_seen
                });
                // 失敗するのは、画面がなくなったときだけ。
                if !is_seen.unwrap_or(false) {
                    return;
                }
                if step == Step::Next && !is_mirror && !is_fresh(&screen, &key, cx).await {
                    return;
                }
            }
            if is_mirror && wait == GLANCE {
                let asked = showing::read(mark_of_all(&key.0));
                let Some(asked) = asked.filter(|_| asked != last_asked) else {
                    let _ = screen.update(cx, |screen, cx| {
                        screen.pictures().rest(&key);
                        screen.pictures().work(&key, cx);
                    });
                    return;
                };
                step = Step::To(asked);
                ask.step = step;
            }
            let got = cx
                .background_spawn(async move { picture::show(&ask) })
                .await;
            let _ = screen.update(cx, |screen, cx| {
                if let Some(show) = screen.pictures().shows.get_mut(&key) {
                    if let Ok(shown) = got.as_ref()
                        && shown.count > 1
                        && !is_mirror
                    {
                        showing::write(mark_of_all(&key.0), mark_of(&shown.file));
                    }
                    if let Step::To(asked) = step {
                        show.asked = Some(asked);
                    }
                    let every = Duration::from_secs(u64::from(key.0.every) * 60);
                    show.store(got, every, Instant::now());
                    show.work = None;
                    screen.pictures().work(&key, cx);
                    cx.notify();
                }
            });
        }));
    }

    /// `key` の画像が動く SVG なら、見えている間、描き直し続ける。
    fn animate<T: HasPictures>(&mut self, key: &Key, cx: &Context<T>) {
        let show = self.shows.get_mut(key);
        let Some(show) = show.filter(|show| show.motion.is_none()) else {
            return;
        };
        let Some(moving) = show.moving.clone() else {
            return;
        };
        let began = show.began;
        let key = key.clone();
        show.motion = Some(cx.spawn(async move |screen, cx| {
            loop {
                let start = Instant::now();
                let time = start.duration_since(began).as_secs_f64();
                let moving = moving.clone();
                let is_over = time > moving.end();
                let pixels =
                    cx.background_spawn(async move { moving.draw(time).map(icons::pixels) });
                let pixels = pixels.await;
                let goes_on = screen.update(cx, |screen, cx| {
                    let is_seen = screen.shows_picture(&key.0);
                    let show = screen.pictures().shows.get_mut(&key)?;
                    if !(is_seen && mem::take(&mut show.is_fresh)) {
                        // 次に描くときに、続きから動かす。
                        show.motion = None;
                        return None;
                    }
                    show.image = Some(icons::render_image(pixels?));
                    if is_over {
                        show.moving = None;
                    }
                    cx.notify();
                    (!is_over).then_some(())
                });
                if !matches!(goes_on, Ok(Some(()))) {
                    return;
                }
                let cost = start.elapsed();
                let wait = (cost * REST).max(FRAME.saturating_sub(cost));
                cx.background_executor().timer(wait).await;
            }
        }));
    }

    fn rest(&mut self, key: &Key) {
        if let Some(show) = self.shows.get_mut(key) {
            show.work = None;
        }
    }
}

/// `key` のタイルを、まだ描いているか。前の大きさのものなら、仕事をやめさせて `false`。
///
/// 描き直しを頼んでみて、描かれるかで見分ける。
async fn is_fresh<T: HasPictures>(screen: &WeakEntity<T>, key: &Key, cx: &mut AsyncApp) -> bool {
    let asked = screen.update(cx, |screen, cx| {
        if let Some(show) = screen.pictures().shows.get_mut(key) {
            show.is_fresh = false;
        }
        cx.notify();
    });
    if asked.is_err() {
        return false;
    }
    cx.background_executor().timer(SETTLE).await;
    let is_fresh = screen.update(cx, |screen, _| {
        let show = screen.pictures().shows.get_mut(key);
        show.is_some_and(|show| {
            if !show.is_fresh {
                // また描くことになれば、続きから始める。
                show.work = None;
            }
            show.is_fresh
        })
    });
    is_fresh.unwrap_or(false)
}

/// `size` のタイルに敷いた `image`。
pub fn draw(image: Arc<RenderImage>, picture: &Picture, size: Size<Pixels>, radius: Pixels) -> Img {
    let bounds = match picture.fit {
        // 切り取りと並べる計算は、読むときに済ませた。
        Fit::Cover | Fit::Repeat => Bounds::new(Point::default(), size),
        Fit::Contain => spread(&image, picture.fit, picture.align.map(f32::from), size),
    };
    place(image, bounds).rounded(radius)
}

/// `bounds` に置いた `image`。形が違えば、はみ出す分を隠す。
pub fn place(image: Arc<RenderImage>, bounds: Bounds<Pixels>) -> Img {
    img(image)
        .absolute()
        .left(bounds.left())
        .top(bounds.top())
        .w(bounds.size.width)
        .h(bounds.size.height)
        .object_fit(ObjectFit::Cover)
}

/// 切り取る前の `image` を、`size` のタイルに合わせて置く所。`Fit::Cover` なら、タイルからはみ出す。
///
/// `align` は、`Picture` と同じ割合。
pub fn spread(
    image: &RenderImage,
    fit: Fit,
    align: [f32; 2],
    size: Size<Pixels>,
) -> Bounds<Pixels> {
    let own = image.size(0).map(|side| side.0.max(1) as f32);
    let ratios = (size.width / own.width, size.height / own.height);
    let ratio = match fit {
        Fit::Cover | Fit::Repeat => ratios.0.max(ratios.1),
        Fit::Contain => ratios.0.min(ratios.1),
    };
    let shown = own.map(|side| ratio * side);
    let rest = size - shown;
    let from = point(
        rest.width * (align[0] / 100.),
        rest.height * (align[1] / 100.),
    );
    Bounds::new(from, shown)
}

#[cfg(test)]
mod tests {
    use gpui::px;

    use super::*;
    use crate::platform::icon::Icon;

    const EVERY: Duration = Duration::from_secs(600);

    fn shown(count: usize) -> Result<Shown, Trouble> {
        Ok(Shown {
            file: "a.png".into(),
            count,
            pixels: Icon {
                width: 1,
                height: 1,
                bgra: vec![0; 4],
            },
            moving: None,
        })
    }

    #[test]
    fn only_a_folder_with_more_pictures_turns_by_itself() {
        let now = Instant::now();
        let mut show = Show::new(None, false);
        assert_eq!(show.next(now), Some((Step::Stay, Duration::ZERO)));
        show.store(shown(1), EVERY, now);
        assert_eq!(show.next(now), None);
        assert!(!show.can_turn());
        show.store(shown(2), EVERY, now);
        assert_eq!(show.next(now), Some((Step::Next, EVERY)));
        // 隠れている間に過ぎていたら、すぐに替える。
        assert_eq!(
            show.next(now + EVERY * 2),
            Some((Step::Next, Duration::ZERO))
        );
    }

    #[test]
    fn last_picture_stays_while_it_cannot_be_read_again() {
        let now = Instant::now();
        let mut show = Show::new(None, false);
        show.store(shown(1), EVERY, now);
        show.store(Err(Trouble::Missing), EVERY, now);
        assert!(show.image.is_some());
        assert_eq!(show.next(now), Some((Step::Stay, RETRY)));
    }

    #[test]
    fn picture_is_moved_by_the_part_that_does_not_fit() {
        let image = icons::render_image(icons::pixels(Icon {
            width: 40,
            height: 20,
            bgra: vec![0; 40 * 20 * 4],
        }));
        let size = Size::new(px(100.), px(100.));
        for (fit, align, from, shown) in [
            (Fit::Cover, [0., 50.], [0., 0.], [200., 100.]),
            (Fit::Cover, [75., 50.], [-75., 0.], [200., 100.]),
            (Fit::Contain, [0., 100.], [0., 50.], [100., 50.]),
        ] {
            let bounds = spread(&image, fit, align, size);
            let expected = Bounds::new(
                point(px(from[0]), px(from[1])),
                Size::new(px(shown[0]), px(shown[1])),
            );
            assert_eq!(bounds, expected);
        }
    }

    #[test]
    fn other_size_starts_from_the_same_picture() {
        let now = Instant::now();
        let mut last = Show::new(None, false);
        last.store(shown(3), EVERY, now);
        let show = Show::new(Some(&last), true);
        assert_eq!((&show.file, show.seed), (&last.file, last.seed));
        assert_eq!(show.next(now), Some((Step::Stay, SETTLE)));
    }

    /// 1枚の画像を、`size` の大きさで出す画面。
    struct Viewer {
        pictures: Pictures,
        picture: Picture,
        size: [u32; 2],
    }

    impl HasPictures for Viewer {
        fn pictures(&mut self) -> &mut Pictures {
            &mut self.pictures
        }

        fn shows_picture(&self, _: &Picture) -> bool {
            true
        }
    }

    impl gpui::Render for Viewer {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            cx: &mut Context<Self>,
        ) -> impl gpui::IntoElement {
            self.pictures.get(&self.picture, self.size, cx);
            gpui::div()
        }
    }

    #[gpui::test]
    fn only_the_size_on_screen_keeps_moving(cx: &mut gpui::TestAppContext) {
        let dir = crate::test_dir::TestDir::new("moving-sizes");
        let path = dir.path().join("a.svg");
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="4" height="4"><animate attributeName="x" dur="2s" values="0;4" repeatCount="indefinite"/></rect></svg>"#;
        std::fs::write(&path, svg).unwrap();
        let picture = Picture {
            path: Some(path),
            fit: Fit::Cover,
            align: crate::config::CENTER,
            every: 10,
            shuffle: false,
        };
        let (viewer, cx) = cx.add_window_view(|_, _| Viewer {
            pictures: Pictures::default(),
            picture,
            size: [8, 8],
        });
        let mut settle = |size| {
            viewer.update(cx, |viewer, cx| {
                viewer.size = size;
                cx.notify();
            });
            for _ in 0..20 {
                cx.executor().advance_clock(SETTLE);
                cx.run_until_parked();
            }
            viewer.read_with(cx, |viewer, _| {
                let shows = viewer.pictures.shows.iter();
                let mut moving: Vec<_> = shows
                    .filter(|(_, show)| show.motion.is_some())
                    .map(|((_, size), _)| *size)
                    .collect();
                moving.sort_unstable();
                moving
            })
        };
        assert_eq!(settle([8, 8]), [[8, 8]]);
        assert_eq!(settle([16, 16]), [[16, 16]], "前の大きさは止まる");
        assert_eq!(settle([8, 8]), [[8, 8]], "戻すと、また動く");
    }
}
