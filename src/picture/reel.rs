//! 動く WebP、GIF、PNG を、1コマずつ、タイルの大きさの絵にする。
//!
//! コマは前のコマに重ねて作るので、飛ばして読めない。専用のスレッドが1つ先まで読んで待つ。縮めたコマが小さければ
//! 全部を取っておき、2周目からは読まない。

use std::{
    borrow::Cow,
    fs,
    io::Cursor,
    path::Path,
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, SyncSender, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};

use image::{
    AnimationDecoder as _, Frame, Frames, ImageDecoder as _, ImageFormat, Limits, RgbaImage,
    codecs::{gif::GifDecoder, png::PngDecoder, webp::WebPDecoder},
    imageops::{self, FilterType},
};

use super::PIXELS;
use crate::platform::{icon::Icon, picture::Plan};

/// 開くファイルの大きさの上限。バイト。超えたら、止まった画像として出す。
const LIMIT: u64 = 64 * 1024 * 1024;

/// 1コマを作るのに使ってよいメモリの上限。バイト。
///
/// 画像の大きさのほかに、コマの大きさや色の情報でも、小さなファイルから何 GB にも膨らむ。
const MEMORY: u64 = 512 * 1024 * 1024;

/// 取っておくコマの、合わせた大きさの上限。バイト。
const KEPT: usize = 64 * 1024 * 1024;

/// これより短い間隔は、`USUAL` にする。ブラウザと同じ扱い。
const SHORTEST: Duration = Duration::from_millis(10);
const USUAL: Duration = Duration::from_millis(100);

/// 1コマと、それを出しておく長さ。
type Still = (Icon, Duration);

/// スレッドから届くもの。`None` は、ひと回りの終わり。
type Film = Receiver<Option<Still>>;

pub struct Reel(Mutex<State>);

struct State {
    kept: Vec<Still>,
    /// 次に出す、`kept` の番号。
    at: usize,
    /// 全部を取っておけたら `None`。
    film: Option<Film>,
    limit: usize,
}

impl Reel {
    /// `file` が動く画像なら、最初のコマと、続き。`plan` には、もとの幅と高さを渡す。
    pub fn open(
        file: &Path,
        plan: impl Fn([u32; 2]) -> Plan + Send + 'static,
    ) -> Option<(Icon, Self)> {
        let extension = file.extension()?.to_ascii_lowercase();
        let can_move = ["gif", "webp", "png"]
            .iter()
            .any(|&known| extension == known);
        if !can_move || fs::metadata(file).ok()?.len() > LIMIT {
            return None;
        }
        Self::play(fs::read(file).ok()?.into(), plan, KEPT)
    }

    fn play(
        bytes: Arc<[u8]>,
        plan: impl Fn([u32; 2]) -> Plan + Send + 'static,
        limit: usize,
    ) -> Option<(Icon, Self)> {
        frames(&bytes)?;
        // 1つ先まで読んで待つ。受け手がなくなると、終わる。
        let (sender, film) = sync_channel(1);
        thread::Builder::new()
            .name("picture-reel".into())
            .spawn(move || run(&bytes, plan, &sender))
            .inspect_err(|error| log::warn!("画像を動かすスレッドを作れません: {error}"))
            .ok()?;
        let first = film.recv().ok()??;
        // 1コマだけなら、動かない。
        let second = film.recv().ok()??;
        let pixels = first.0.clone();
        let state = State {
            kept: vec![first, second],
            at: 0,
            film: Some(film),
            limit,
        };
        Some((pixels, Self(Mutex::new(state))))
    }

    /// 次のコマ。最後まで出したら、最初に戻る。
    pub fn next(&self) -> Option<Still> {
        self.0.lock().ok()?.next()
    }
}

impl State {
    fn next(&mut self) -> Option<Still> {
        if self.at == self.kept.len()
            && let Some(film) = &self.film
        {
            match film.recv() {
                Ok(Some(still)) => {
                    let size = still.0.bgra.len();
                    // どのコマも、同じ大きさ。
                    if size * (self.kept.len() + 1) > self.limit {
                        self.kept = Vec::new();
                        self.at = 0;
                        self.limit = 0;
                        return Some(still);
                    }
                    self.kept.push(still);
                }
                // 取っておけないので、2周目も読む。
                Ok(None) if self.limit == 0 => return film.recv().ok()?,
                Ok(None) | Err(_) => self.film = None,
            }
        }
        if self.at == self.kept.len() {
            self.at = 0;
        }
        let still = self.kept.get(self.at)?.clone();
        self.at += 1;
        Some(still)
    }
}

/// 受け手がなくなるまで、くり返し読む。
fn run(bytes: &Arc<[u8]>, plan: impl Fn([u32; 2]) -> Plan, sender: &SyncSender<Option<Still>>) {
    loop {
        let Some(frames) = frames(bytes) else { return };
        let mut count = 0;
        let mut start = Instant::now();
        // こわれた所から先は、出さない。
        for frame in frames.map_while(Result::ok) {
            let still = still(&frame, &plan);
            let cost = start.elapsed();
            if sender.send(Some(still)).is_err() {
                return;
            }
            count += 1;
            // 重い画像でも、CPU を使い続けない。
            thread::sleep(cost);
            start = Instant::now();
        }
        if count == 0 || sender.send(None).is_err() {
            return;
        }
    }
}

/// 動く画像の、重ね終えたコマ。動かないか、大きすぎれば `None`。
fn frames(bytes: &Arc<[u8]>) -> Option<Frames<'static>> {
    let source = Cursor::new(bytes.clone());
    let is_fit = |(width, height): (u32, u32)| u64::from(width) * u64::from(height) <= PIXELS;
    let mut limits = Limits::default();
    limits.max_alloc = Some(MEMORY);
    match image::guess_format(bytes).ok()? {
        ImageFormat::Gif => {
            let mut gif = GifDecoder::new(source).ok()?;
            gif.set_limits(limits).ok()?;
            is_fit(gif.dimensions()).then(|| gif.into_frames())
        }
        ImageFormat::WebP => {
            let webp = WebPDecoder::new(source).ok()?;
            (webp.has_animation() && is_fit(webp.dimensions())).then(|| webp.into_frames())
        }
        ImageFormat::Png => {
            let png = PngDecoder::with_limits(source, limits).ok()?;
            let can_move = png.is_apng().ok()? && is_fit(png.dimensions());
            can_move.then(|| png.apng().ok().map(|png| png.into_frames()))?
        }
        _ => None,
    }
}

fn still(frame: &Frame, plan: impl Fn([u32; 2]) -> Plan) -> Still {
    let (numerator, denominator) = frame.delay().numer_denom_ms();
    let delay = Duration::from_millis(u64::from(numerator / denominator.max(1)));
    let delay = if delay <= SHORTEST { USUAL } else { delay };
    let own = frame.buffer();
    let icon = shrink(own, plan([own.width(), own.height()]));
    (icon, delay)
}

fn shrink(own: &RgbaImage, Plan { scaled, crop, from }: Plan) -> Icon {
    let size = [own.width(), own.height()];
    // 先に切ると、縮める分が減る。
    let share = [0, 1].map(|side| f64::from(size[side]) / f64::from(scaled[side]));
    let place = |side: usize, at: u32| (f64::from(at) * share[side]).round() as u32;
    let start = [0, 1].map(|side| place(side, from[side]).min(size[side] - 1));
    let end = [0, 1].map(|side| place(side, from[side] + crop[side]));
    let [width, height] =
        [0, 1].map(|side| end[side].clamp(start[side] + 1, size[side]) - start[side]);
    let mut part = Cow::Borrowed(own);
    if [width, height] != size {
        part = Cow::Owned(imageops::crop_imm(own, start[0], start[1], width, height).to_image());
    }
    if [width, height] != crop {
        // 透けた画素の色が、縁ににじまないようにする。
        let is_clear = part.pixels().any(|pixel| pixel.0[3] != 255);
        if is_clear {
            for pixel in part.to_mut().pixels_mut() {
                let [red, green, blue, alpha] = pixel.0;
                let dim = |color: u8| (u16::from(color) * u16::from(alpha) / 255) as u8;
                pixel.0 = [dim(red), dim(green), dim(blue), alpha];
            }
        }
        let mut small = imageops::resize(&*part, crop[0], crop[1], FilterType::Triangle);
        if is_clear {
            for pixel in small.pixels_mut() {
                let [red, green, blue, alpha] = pixel.0;
                let undim =
                    |color: u8| (u16::from(color) * 255 / u16::from(alpha.max(1))).min(255) as u8;
                pixel.0 = [undim(red), undim(green), undim(blue), alpha];
            }
        }
        part = Cow::Owned(small);
    }
    let mut bgra = part.into_owned().into_raw();
    for pixel in bgra.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Icon {
        width: crop[0],
        height: crop[1],
        bgra,
    }
}

#[cfg(test)]
mod tests {
    use image::{Delay, Rgba, codecs::gif::GifEncoder};

    use super::*;

    /// 幅 4、高さ 2 の、赤 0.1 秒、青 0.2 秒、透明 0.3 秒。
    const WEBP: &str = "52494646b200000057454250565038580a00000012000000030000010000414e494d06000000000000000000414e4d4628000000000000000000030000010000640000025650384c0f0000002f034000000710fd8ffe0722a2ff0100414e4d4628000000000000000000030000010000c80000015650384c0f0000002f034000000710d1fffe0722a2ff0100414e4d46260000000000000000000000000000002c0100005650384c0d0000002f00000010071011118888fe0700";

    fn webp() -> Arc<[u8]> {
        let byte = |at| u8::from_str_radix(&WEBP[at..at + 2], 16).unwrap();
        (0..WEBP.len()).step_by(2).map(byte).collect()
    }

    fn gif(colors: &[[u8; 4]], delay: u32) -> Arc<[u8]> {
        let mut bytes = Vec::new();
        let mut encoder = GifEncoder::new(&mut bytes);
        for &color in colors {
            let image = RgbaImage::from_pixel(8, 4, Rgba(color));
            let delay = Delay::from_numer_denom_ms(delay, 1);
            encoder
                .encode_frame(Frame::from_parts(image, 0, 0, delay))
                .unwrap();
        }
        drop(encoder);
        bytes.into()
    }

    fn whole(own: [u32; 2]) -> Plan {
        Plan {
            scaled: own,
            crop: own,
            from: [0, 0],
        }
    }

    /// 出す順の、左上の色と長さ（ミリ秒）。
    fn seen(reel: &Reel, count: usize) -> Vec<([u8; 4], u128)> {
        let stills = (0..count).map(|_| reel.next().unwrap());
        let color = |icon: &Icon| icon.bgra[..4].try_into().unwrap();
        stills
            .map(|(icon, delay)| (color(&icon), delay.as_millis()))
            .collect()
    }

    #[test]
    fn frames_come_in_order_and_start_over_whether_kept_or_not() {
        let round = [
            ([0, 0, 255, 255], 100),
            ([255, 0, 0, 255], 200),
            ([0, 0, 0, 0], 300),
        ];
        let rounds = round.repeat(3);
        for limit in [KEPT, 0, 32 * 2] {
            let (first, reel) = Reel::play(webp(), whole, limit).unwrap();
            assert_eq!(first.bgra[..4], round[0].0);
            assert_eq!(seen(&reel, 9), rounds, "上限 {limit}");
            let state = reel.0.lock().unwrap();
            assert_eq!(state.film.is_none(), limit == KEPT, "読むのをやめたか");
        }
    }

    #[test]
    fn gif_is_shrunk_and_its_missing_delay_is_the_usual_one() {
        let half = |[width, height]: [u32; 2]| Plan {
            scaled: [width / 2, height / 2],
            crop: [2, 2],
            from: [1, 0],
        };
        let gif = gif(&[[255, 0, 0, 255], [0, 0, 255, 255]], 0);
        let (first, reel) = Reel::play(gif, half, KEPT).unwrap();
        assert_eq!((first.width, first.height, first.bgra.len()), (2, 2, 16));
        let delays: Vec<_> = seen(&reel, 2).into_iter().map(|(_, delay)| delay).collect();
        assert_eq!(delays, [100, 100]);
    }

    #[test]
    fn clear_pixels_do_not_darken_the_edge() {
        let mut own = RgbaImage::from_pixel(2, 1, Rgba([255, 255, 255, 255]));
        own.put_pixel(1, 0, Rgba([0, 0, 0, 0]));
        let icon = shrink(&own, whole([1, 1]));
        assert!(icon.bgra[..3].iter().all(|&color| color > 250));
        assert!(icon.bgra[3].abs_diff(128) <= 1);
    }

    /// 画面は小さいのに、コマだけが 65535×65535 の GIF。
    #[test]
    fn huge_frame_in_a_small_picture_is_refused() {
        let mut huge = gif(&[[255, 0, 0, 255], [0, 0, 255, 255]], 100).to_vec();
        // `,` のあとは、左、上、幅、高さ。
        let at = huge
            .windows(9)
            .position(|part| part == [b',', 0, 0, 0, 0, 8, 0, 4, 0]);
        let at = at.unwrap();
        huge[at + 5..at + 9].fill(255);
        assert!(Reel::play(huge.into(), whole, KEPT).is_none());
    }

    #[test]
    fn still_or_broken_pictures_do_not_move() {
        let one = gif(&[[255, 0, 0, 255]], 100);
        let mut cut = webp().to_vec();
        cut.truncate(60);
        for bytes in [one, cut.into(), Arc::from(*b"GIF89a"), Arc::from([])] {
            assert!(Reel::play(bytes, whole, KEPT).is_none());
        }
    }
}
