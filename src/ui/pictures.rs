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
    AppContext as _, Context, Img, ObjectFit, Pixels, RenderImage, Size, Styled as _,
    StyledImage as _, Task, img,
};

use super::icons;
use crate::{
    config::{Fit, Picture},
    picture::{self, Ask, Shown, Step, Trouble},
};

/// 前の大きさの絵を代わりに出せるときに、読み直すまで待つ時間。
///
/// ドックの縁を引いている間は、大きさが変わり続ける。
const SETTLE: Duration = Duration::from_millis(200);

/// 読めなかったあと、もう一度試すまでの時間。サインインした直後は、つながっていない場所がある。
const RETRY: Duration = Duration::from_secs(60);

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
    /// 押されて、次の画像を読んでいるか。
    is_turning: bool,
    /// 最後に大きさが変わってから、描いたか。
    is_drawn: bool,
    /// 読んでいるか、次に読むのを待っている。破棄すると、やめる。
    work: Option<Task<()>>,
}

impl Show {
    /// `last` は、大きさだけが違う、同じ出し方。
    fn new(last: Option<&Self>) -> Self {
        Self {
            file: last.and_then(|last| last.file.clone()),
            count: last.map_or(0, |last| last.count),
            image: last.and_then(|last| last.image.clone()),
            trouble: None,
            seed: last.map_or_else(|| RandomState::new().hash_one(()), |last| last.seed),
            has_tried: false,
            due: None,
            is_turning: false,
            is_drawn: true,
            work: None,
        }
    }

    /// 次にすることと、それまでの時間。何もしなくてよければ `None`。
    fn next(&self, now: Instant) -> Option<(Step, Duration)> {
        if self.is_turning {
            return Some((Step::Next, Duration::ZERO));
        }
        if !self.has_tried {
            let wait = self.image.as_ref().map_or(Duration::ZERO, |_| SETTLE);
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
    /// 大きさが変わっていたら、使わなくなった大きさの絵を捨てる。
    pub fn fit(&mut self, area: Size<Pixels>, gap: Pixels, scale: f32) {
        let fitted = Some((area, gap, scale));
        if self.fitted != fitted {
            self.fitted = fitted;
            self.forget_unused();
        }
    }

    /// 前の `forget_unused` から、一度も描いていないものを捨てる。
    fn forget_unused(&mut self) {
        self.shows.retain(|_, show| mem::take(&mut show.is_drawn));
    }

    /// 作り直す画面に渡す。途中の仕事は、新しい画面が続きから行う。
    pub fn hand_over(&mut self) -> Self {
        let mut pictures = mem::take(self);
        pictures.forget_unused();
        for show in pictures.shows.values_mut() {
            show.work = None;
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
            let mut others = self.shows.iter().filter(|((other, _), _)| other == picture);
            let last = others.find(|(_, show)| show.image.is_some());
            let show = Show::new(last.map(|(_, show)| show));
            self.shows.insert(key.clone(), show);
        }
        self.work(&key, cx);
        let show = self.shows.get_mut(&key).expect("すぐ上で入れた");
        show.is_drawn = true;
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
        let Some((step, wait)) = show.next(Instant::now()) else {
            return;
        };
        let ask = Ask {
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
            }
            let got = cx
                .background_spawn(async move { picture::show(&ask) })
                .await;
            let _ = screen.update(cx, |screen, cx| {
                if let Some(show) = screen.pictures().shows.get_mut(&key) {
                    let every = Duration::from_secs(u64::from(key.0.every) * 60);
                    show.store(got, every, Instant::now());
                    show.work = None;
                    screen.pictures().work(&key, cx);
                    cx.notify();
                }
            });
        }));
    }

    fn rest(&mut self, key: &Key) {
        if let Some(show) = self.shows.get_mut(key) {
            show.work = None;
        }
    }
}

/// タイルの縁まで敷いた `image`。
pub fn draw(image: Arc<RenderImage>, fit: Fit, radius: Pixels) -> Img {
    img(image)
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .rounded(radius)
        .object_fit(match fit {
            Fit::Cover | Fit::Repeat => ObjectFit::Cover,
            Fit::Contain => ObjectFit::Contain,
        })
}

#[cfg(test)]
mod tests {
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
        })
    }

    #[test]
    fn only_a_folder_with_more_pictures_turns_by_itself() {
        let now = Instant::now();
        let mut show = Show::new(None);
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
        let mut show = Show::new(None);
        show.store(shown(1), EVERY, now);
        show.store(Err(Trouble::Missing), EVERY, now);
        assert!(show.image.is_some());
        assert_eq!(show.next(now), Some((Step::Stay, RETRY)));
    }

    #[test]
    fn other_size_starts_from_the_same_picture() {
        let now = Instant::now();
        let mut last = Show::new(None);
        last.store(shown(3), EVERY, now);
        let show = Show::new(Some(&last));
        assert_eq!((&show.file, show.seed), (&last.file, last.seed));
        assert_eq!(show.next(now), Some((Step::Stay, SETTLE)));
    }
}
