//! 板とタイルの質感。

use std::sync::Arc;

use gpui::{
    Bounds, BoxShadow, Div, ObjectFit, ParentElement as _, Pixels, Point, RenderImage, Rgba,
    Styled, StyledImage as _, img, linear_color_stop, linear_gradient, point, px,
};

use crate::{config::Material, theme::Theme, widgets::part::placed};

/// タイルを塗る。浮かせる影は、隣のタイルに掛からないように、`shadow` で先に描く。
pub fn tile<T: Styled>(element: T, theme: &Theme) -> T {
    let Some([top, bottom]) = theme.veil() else {
        return element.bg(theme.tile);
    };
    let [light, edge] = theme.rim();
    // 枠線にすると、中身がその分ずれる。
    element
        .bg(linear_gradient(
            165.,
            linear_color_stop(top, 0.),
            linear_color_stop(bottom, 1.),
        ))
        .shadow(vec![
            inner(point(px(0.), px(1.)), px(1.), px(0.), light),
            inner(point(px(0.), px(0.)), px(0.), px(1.), edge),
        ])
}

/// `bounds` に置くタイルの下に敷く影。
pub fn shadow(bounds: Bounds<Pixels>, theme: &Theme) -> Option<Div> {
    (theme.material == Material::Soft).then(|| {
        placed(bounds)
            .rounded(theme.radius)
            .shadow(relief(theme, px(5.), px(12.)))
    })
}

/// `bounds` に置く透けたタイルの下に敷く、すりガラス。`image` は、後ろに見えるものをぼかした絵。まだなければ、
/// 1色で塗る。
pub fn pane(bounds: Bounds<Pixels>, image: Option<Arc<RenderImage>>, theme: &Theme) -> Div {
    let pane = placed(bounds).rounded(theme.radius);
    match image {
        Some(image) => pane.child(
            img(image)
                .size_full()
                .object_fit(ObjectFit::Fill)
                .rounded(theme.radius),
        ),
        None => pane.bg(theme.usual_ground()),
    }
}

/// 見本のタイルや、アイコンの台のような小さなものを、やわらかでは浮かせる。塗るのは、呼ぶ側。
pub fn raised<T: Styled>(element: T, theme: &Theme) -> T {
    match theme.material {
        Material::Soft => element.shadow(relief(theme, px(2.), px(5.))),
        Material::Flat | Material::Glass => element,
    }
}

/// タイルの上に重ねる札。下のタイルと同じ色でも、境目が見えるようにする。
pub fn overlay<T: Styled>(element: T, theme: &Theme) -> T {
    let ring = |color: Rgba, spread_radius| BoxShadow {
        color: color.into(),
        offset: Point::default(),
        blur_radius: px(0.),
        spread_radius,
        inset: false,
    };
    // 透けたタイルの `tile` は、文字が一番読みにくい所の色なので、くすんで見える。
    let element = element.rounded(theme.radius).bg(theme.usual_ground());
    element.shadow(vec![
        ring(theme.background, px(7.)),
        ring(theme.accent, px(2.)),
    ])
}

/// タイルの中のボタンを塗る。
pub fn button<T: Styled>(element: T, theme: &Theme) -> T {
    let element = element.bg(theme.button);
    match theme.material {
        Material::Flat => element,
        Material::Soft => element.shadow(relief(theme, px(3.), px(7.))),
        Material::Glass => {
            let [_, edge] = theme.rim();
            element.shadow(vec![inner(point(px(0.), px(0.)), px(0.), px(1.), edge)])
        }
    }
}

/// 音量の帯のように、へこんだ所。塗るのは、呼ぶ側。
pub fn groove<T: Styled>(element: T, theme: &Theme) -> T {
    if theme.material != Material::Soft {
        return element;
    }
    let [light, dark] = theme.relief();
    element.shadow(vec![
        inner(point(px(2.), px(2.)), px(5.), px(0.), dark),
        inner(point(px(-2.), px(-2.)), px(5.), px(0.), light),
    ])
}

/// 左上の光と、右下の影。
fn relief(theme: &Theme, offset: Pixels, blur: Pixels) -> Vec<BoxShadow> {
    let [light, dark] = theme.relief();
    [(light, -offset), (dark, offset)]
        .map(|(color, offset)| BoxShadow {
            color: color.into(),
            offset: point(offset, offset),
            blur_radius: blur,
            spread_radius: px(0.),
            inset: false,
        })
        .into()
}

/// 内側の影。
fn inner(offset: Point<Pixels>, blur: Pixels, spread: Pixels, color: Rgba) -> BoxShadow {
    BoxShadow {
        color: color.into(),
        offset,
        blur_radius: blur,
        spread_radius: spread,
        inset: true,
    }
}
