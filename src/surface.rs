//! ドックの配置を決める。Win32 と GPUI に依存しない。

use std::{error::Error, fmt, ops::RangeInclusive};

use crate::{
    config::{Config, Edge, MonitorSelector},
    text,
};

/// 仮想スクリーン上の矩形。物理ピクセル。Win32 に渡す座標はこの型だけを使う。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl PhysRect {
    pub fn width(self) -> i32 {
        self.right - self.left
    }

    pub fn height(self) -> i32 {
        self.bottom - self.top
    }

    /// `other` をすべて含むか。
    pub fn contains(self, other: Self) -> bool {
        self.left <= other.left
            && self.top <= other.top
            && self.right >= other.right
            && self.bottom >= other.bottom
    }

    /// `self` と `other` を両方含む、最小の矩形。
    fn union(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    /// `edge` に付けた帯としての厚さ。
    pub fn depth(self, edge: Edge) -> i32 {
        match edge {
            Edge::Bottom | Edge::Top => self.height(),
            Edge::Left | Edge::Right => self.width(),
        }
    }

    /// `edge` に沿って切り出した、厚さ `thickness` の帯。
    pub fn strip(self, edge: Edge, thickness: i32) -> Self {
        match edge {
            Edge::Bottom => Self {
                top: self.bottom - thickness,
                ..self
            },
            Edge::Top => Self {
                bottom: self.top + thickness,
                ..self
            },
            Edge::Left => Self {
                right: self.left + thickness,
                ..self
            },
            Edge::Right => Self {
                left: self.right - thickness,
                ..self
            },
        }
    }
}

/// 設定にダッシュボードがあるときの、ウィンドウの矩形。`dock` は、予約したドックの帯。
///
/// 作業領域は、ドックの帯もタスクバーも含まない。ドックの帯と合わせると、タスクバーだけが外に残る。
pub fn dashboard(dock: PhysRect, work_area: PhysRect) -> PhysRect {
    dock.union(work_area)
}

/// 1つの `Topology` の中でモニターを見分ける番号。構成が変わると変わるので、設定には使わない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonitorId(pub isize);

#[derive(Debug)]
pub struct Monitor {
    pub id: MonitorId,
    /// EDID の表示名。持たないモニターでは空になる。今は取得できないなら `None`。
    pub name: Option<String>,
    pub rect: PhysRect,
    pub dpi: u32,
    pub primary: bool,
    pub touch: bool,
    /// HDR で映しているか。
    pub is_hdr: bool,
}

/// つながっているモニターの構成。
#[derive(Debug)]
pub struct Topology {
    pub monitors: Vec<Monitor>,
    /// タッチ対応のサブモニターが、一度でもつながったことがあるか。
    pub had_touch: bool,
}

impl Topology {
    /// 画面に並べる順の、モニターと、その名前。`first` を先頭に、残りは左から。
    pub fn named(&self, first: MonitorId) -> Vec<(&Monitor, String)> {
        let mut monitors: Vec<_> = self.monitors.iter().collect();
        monitors.sort_by_key(|monitor| (monitor.id != first, monitor.rect.left, monitor.rect.top));
        let name = |monitor: &&Monitor| match monitor.name.as_deref().map(str::trim) {
            None | Some("") => text::surface::monitor().to_owned(),
            Some(name) => name.to_owned(),
        };
        let names: Vec<_> = monitors.iter().map(name).collect();
        let count = |names: &[String], name| names.iter().filter(|other| *other == name).count();
        let monitors = monitors.into_iter().enumerate();
        let numbered = monitors.map(|(at, monitor)| {
            let name = &names[at];
            // 同じ製品が何台もあれば、番号で見分ける。
            let name = match count(&names, name) {
                1 => name.clone(),
                _ => format!("{name} ({})", count(&names[..=at], name)),
            };
            (monitor, name)
        });
        numbered.collect()
    }

    /// タッチ対応のサブモニターの表示名。1台に決まらなければ `None`。
    pub fn touch_name(&self) -> Option<&str> {
        let mut found = self.subs().filter(|monitor| monitor.touch);
        match (found.next(), found.next()) {
            (Some(monitor), None) => monitor.name.as_deref().filter(|name| !name.is_empty()),
            _ => None,
        }
    }

    /// タッチ対応のサブモニターがなければ、前にそうだった `last` を、タッチ対応とみなす。
    ///
    /// モニターをつなぎ直すと、Windows がタッチの機能をメインモニターのものと取り違え、そのまま
    /// 直さないことがある。同じ名前が2台あれば、どちらかわからないので、何もしない。みなしたら `true`。
    pub fn recall_touch(&mut self, last: &str) -> bool {
        if self.has_touch() {
            return false;
        }
        let mut found = self
            .monitors
            .iter_mut()
            .filter(|monitor| !monitor.primary && monitor.name.as_deref() == Some(last));
        match (found.next(), found.next()) {
            (Some(monitor), None) => {
                monitor.touch = true;
                true
            }
            _ => false,
        }
    }

    /// タッチ対応のサブモニターが、つながっているか。
    pub fn has_touch(&self) -> bool {
        self.subs().any(|monitor| monitor.touch)
    }

    /// `Auto` で選ぶモニター。
    ///
    /// タッチ対応のものがなければ、いちばん小さいサブモニターにする。前にタッチ対応のものを使っていたなら、
    /// 外れているだけなので、ほかのモニターには移らずに待つ。
    fn auto(&self) -> Vec<&Monitor> {
        let touch: Vec<_> = self.subs().filter(|monitor| monitor.touch).collect();
        if !touch.is_empty() || self.had_touch {
            return touch;
        }
        let size = |monitor: &&Monitor| {
            let side = |side: i32| side * 96 / monitor.dpi.max(1) as i32;
            let PhysRect { left, top, .. } = monitor.rect;
            let area = side(monitor.rect.width()) * side(monitor.rect.height());
            (area, left, top)
        };
        self.subs().min_by_key(size).into_iter().collect()
    }

    fn subs(&self) -> impl Iterator<Item = &Monitor> {
        self.monitors.iter().filter(|monitor| !monitor.primary)
    }
}

/// ほかのアプリのウィンドウの見え方。
#[derive(Debug)]
pub struct WindowLook {
    pub rect: PhysRect,
    pub visible: bool,
    pub minimized: bool,
    pub maximized: bool,
    /// 表示中の扱いのまま、Windows が隠している。別の仮想デスクトップにあるときなど。
    pub cloaked: bool,
    /// 触れても、後ろのウィンドウに届く。
    pub click_through: bool,
    /// デスクトップの背景。
    pub desktop: bool,
}

impl WindowLook {
    /// 利用者が使うウィンドウとして、画面に出ているか。
    pub fn is_shown(&self) -> bool {
        self.visible && !self.minimized && !self.cloaked && !self.desktop
    }

    /// `area` をすべて隠しているか。
    fn hides(&self, area: PhysRect) -> bool {
        self.rect.contains(area) && self.is_shown() && !self.click_through
    }

    /// `screen` を全画面で覆っているか。
    pub fn covers(&self, screen: PhysRect) -> bool {
        // 最大化したウィンドウは枠が画面の外へはみ出すので、タスクバーのないモニターでは、矩形が
        // 画面を覆う。最大化したまま全画面になるアプリ（Chrome など）は、画面とちょうど同じ矩形になる。
        let only_maximized = self.maximized && self.rect != screen;
        self.hides(screen) && !only_maximized
    }
}

/// 手前から順に並べた `windows` のうち、ドックがすぐ後ろに入るべき、全画面のウィンドウ。
///
/// 全画面が重なっていれば、いちばん後ろのもの。どれの前にも出ない。全画面の手前で、別のウィンドウが
/// `work_area` を埋めていれば、全画面はもう見えないので `None`。
pub fn cover<T>(
    windows: impl IntoIterator<Item = (T, WindowLook)>,
    screen: PhysRect,
    work_area: PhysRect,
) -> Option<T> {
    let mut cover = None;
    for (window, look) in windows {
        if look.covers(screen) {
            cover = Some(window);
        } else if cover.is_none() && look.hides(work_area) {
            return None;
        }
    }
    cover
}

/// モニターを1台に決められなかった理由。
#[derive(Debug, PartialEq, Eq)]
pub enum SelectError {
    NotFound,
    Ambiguous { candidates: Vec<String> },
}

impl fmt::Display for SelectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => write!(f, "{}", text::surface::no_match()),
            Self::Ambiguous { candidates } => {
                write!(f, "{}", text::surface::many_match(text::listed(candidates)))
            }
        }
    }
}

impl Error for SelectError {}

/// 希望する配置。
#[derive(Debug, PartialEq, Eq)]
pub enum Plan {
    /// 名前を取得できず、目当てのモニターの有無もわからないので、前の姿を変えない。
    Keep,
    /// モニターを決められないので、表示しない。
    Hidden(SelectError),
    Dock {
        monitor: MonitorId,
        edge: Edge,
        rect: PhysRect,
        /// モニターの全体。
        screen: PhysRect,
    },
}

pub fn select<'a>(
    topology: &'a Topology,
    selector: &MonitorSelector,
) -> Result<&'a Monitor, SelectError> {
    let monitors = topology.monitors.iter();
    let matches: Vec<&Monitor> = match selector {
        MonitorSelector::Auto => topology.auto(),
        MonitorSelector::Primary => monitors.filter(|monitor| monitor.primary).collect(),
        MonitorSelector::Name(name) => monitors
            .filter(|monitor| monitor.name.as_ref() == Some(name))
            .collect(),
    };
    match matches[..] {
        [] => Err(SelectError::NotFound),
        [monitor] => Ok(monitor),
        _ => Err(SelectError::Ambiguous {
            candidates: matches
                .iter()
                .map(|monitor| monitor.name.clone().unwrap_or_default())
                .collect(),
        }),
    }
}

/// `monitor` に置くドックの厚さとして選べる範囲。論理ピクセル。
///
/// 下限は、今のマス目が収まる厚さ。上限は、モニターの半分。
pub fn thickness_range(config: &Config, monitor: &Monitor) -> RangeInclusive<u32> {
    let half = monitor.rect.depth(config.dock.edge) as u32 / 2 * 96 / monitor.dpi;
    let min = config.min_thickness();
    min..=half.max(min)
}

pub fn plan(topology: &Topology, config: &Config) -> Plan {
    let monitor = match select(topology, &config.monitor) {
        Ok(monitor) => monitor,
        Err(_)
            if matches!(config.monitor, MonitorSelector::Name(_))
                && topology
                    .monitors
                    .iter()
                    .any(|monitor| monitor.name.is_none()) =>
        {
            return Plan::Keep;
        }
        Err(reason) => return Plan::Hidden(reason),
    };
    let scale = f64::from(monitor.dpi) / 96.0;
    let wanted = (f64::from(config.dock.thickness) * scale).round() as i32;
    let edge = config.dock.edge;
    let thickness = wanted.min(monitor.rect.depth(edge) / 2);
    Plan::Dock {
        monitor: monitor.id,
        edge,
        rect: monitor.rect.strip(edge, thickness),
        screen: monitor.rect,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DockConfig;

    const MAIN: MonitorId = MonitorId(1);
    const SUB: MonitorId = MonitorId(4);

    #[test]
    fn monitors_are_named_from_the_dock_and_then_from_the_left() {
        let monitor = |id, name: Option<&str>, left| Monitor {
            id: MonitorId(id),
            name: name.map(Into::into),
            rect: rect(left, 0, left + 1920, 1080),
            dpi: 96,
            primary: id == 1,
            touch: false,
            is_hdr: false,
        };
        let topology = Topology {
            monitors: vec![
                monitor(1, Some("A"), 0),
                monitor(2, Some(""), -1920),
                monitor(3, Some("B"), 3840),
                monitor(4, Some("A "), 1920),
            ],
            had_touch: false,
        };
        let named = topology.named(MonitorId(3));
        let named: Vec<_> = named
            .iter()
            .map(|(monitor, name)| (monitor.id.0, &**name))
            .collect();
        assert_eq!(
            named,
            [(3, "B"), (2, "モニター"), (1, "A (1)"), (4, "A (2)")]
        );
    }

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> PhysRect {
        PhysRect {
            left,
            top,
            right,
            bottom,
        }
    }

    const SUB_SCREEN: PhysRect = PhysRect {
        left: -42,
        top: 1440,
        right: 1878,
        bottom: 2640,
    };

    /// ふつうに見えているウィンドウ。
    fn window(rect: PhysRect) -> WindowLook {
        WindowLook {
            rect,
            visible: true,
            minimized: false,
            maximized: false,
            cloaked: false,
            click_through: false,
            desktop: false,
        }
    }

    fn monitor(id: isize, name: &str, rect: PhysRect) -> Monitor {
        Monitor {
            id: MonitorId(id),
            name: Some(name.into()),
            rect,
            dpi: 96,
            primary: false,
            touch: false,
            is_hdr: false,
        }
    }

    /// 開発機の4台構成。タッチ対応は `14T-N72` だけ。
    fn desk() -> Topology {
        Topology {
            monitors: vec![
                Monitor {
                    primary: true,
                    ..monitor(1, "DELL S2721DGF", rect(0, 0, 2560, 1440))
                },
                monitor(2, "DELL U2412M", rect(2560, -36, 3760, 1884)),
                monitor(3, "FS2333", rect(-1920, 214, 0, 1294)),
                Monitor {
                    touch: true,
                    ..monitor(4, "14T-N72", SUB_SCREEN)
                },
            ],
            had_touch: true,
        }
    }

    fn monitor_mut(topology: &mut Topology, id: MonitorId) -> &mut Monitor {
        topology
            .monitors
            .iter_mut()
            .find(|monitor| monitor.id == id)
            .unwrap()
    }

    fn selected(topology: &Topology, selector: &MonitorSelector) -> Result<MonitorId, SelectError> {
        select(topology, selector).map(|monitor| monitor.id)
    }

    fn dock_on_sub(topology: &Topology, edge: Edge, thickness: u32) -> PhysRect {
        let config = Config {
            dock: DockConfig { edge, thickness },
            ..Config::default()
        };
        match plan(topology, &config) {
            Plan::Dock {
                monitor: SUB, rect, ..
            } => rect,
            other => panic!("サブモニターのドックにならない: {other:?}"),
        }
    }

    #[test]
    fn auto_selects_the_touch_monitor() {
        assert_eq!(selected(&desk(), &MonitorSelector::Auto), Ok(SUB));
    }

    #[test]
    fn auto_waits_for_the_touch_monitor_that_was_used_before() {
        let mut topology = desk();
        monitor_mut(&mut topology, SUB).touch = false;
        assert_eq!(
            selected(&topology, &MonitorSelector::Auto),
            Err(SelectError::NotFound)
        );
    }

    #[test]
    fn auto_selects_the_smallest_sub_monitor_if_there_was_never_touch() {
        let mut topology = desk();
        topology.had_touch = false;
        monitor_mut(&mut topology, SUB).touch = false;
        assert_eq!(
            selected(&topology, &MonitorSelector::Auto),
            Ok(MonitorId(3)),
            "1920×1080"
        );
        // 倍率が高いモニターは、画素の数より小さい。
        monitor_mut(&mut topology, SUB).dpi = 192;
        assert_eq!(selected(&topology, &MonitorSelector::Auto), Ok(SUB));
        // メインがタッチ対応のノート PC でも、サブモニターに出す。
        monitor_mut(&mut topology, MAIN).touch = true;
        assert_eq!(selected(&topology, &MonitorSelector::Auto), Ok(SUB));
        topology.monitors.retain(|monitor| monitor.primary);
        assert!(
            selected(&topology, &MonitorSelector::Auto).is_err(),
            "1台だけ"
        );
    }

    #[test]
    fn auto_never_selects_the_primary_monitor() {
        let mut topology = desk();
        monitor_mut(&mut topology, SUB).touch = false;
        monitor_mut(&mut topology, MAIN).touch = true;
        assert_eq!(
            selected(&topology, &MonitorSelector::Auto),
            Err(SelectError::NotFound)
        );
    }

    /// つなぎ直したあとに、実際に起きた形。
    #[test]
    fn dock_comes_back_even_if_windows_gives_the_touch_to_the_main_monitor() {
        let mut topology = desk();
        assert_eq!(topology.touch_name(), Some("14T-N72"));
        monitor_mut(&mut topology, SUB).touch = false;
        monitor_mut(&mut topology, MAIN).touch = true;
        assert_eq!(topology.touch_name(), None, "メインの名前は覚えない");
        assert!(topology.recall_touch("14T-N72"));
        assert_eq!(selected(&topology, &MonitorSelector::Auto), Ok(SUB));
    }

    #[test]
    fn touch_is_recalled_only_when_it_points_to_one_sub_monitor() {
        // 今わかっているものが、覚えているものより強い。
        let mut topology = desk();
        assert!(!topology.recall_touch("FS2333"));
        assert_eq!(selected(&topology, &MonitorSelector::Auto), Ok(SUB));

        monitor_mut(&mut topology, SUB).touch = false;
        assert!(!topology.recall_touch("DELL S2721DGF"), "メインモニター");
        assert!(!topology.recall_touch("外したモニター"));
        let twin = monitor(5, "14T-N72", rect(4000, 0, 5920, 1200));
        topology.monitors.push(twin);
        assert!(!topology.recall_touch("14T-N72"), "同じ名前が2台");
        assert!(selected(&topology, &MonitorSelector::Auto).is_err());
        // 名前を取れない間は、覚えも、思い出しもしない。
        let mut nameless = desk();
        for monitor in &mut nameless.monitors {
            monitor.name = None;
        }
        assert_eq!(nameless.touch_name(), None);
        monitor_mut(&mut nameless, SUB).touch = false;
        assert!(!nameless.recall_touch("14T-N72"));
    }

    #[test]
    fn auto_names_every_candidate_when_two_monitors_have_touch() {
        let mut topology = desk();
        monitor_mut(&mut topology, MonitorId(3)).touch = true;
        assert_eq!(
            selected(&topology, &MonitorSelector::Auto),
            Err(SelectError::Ambiguous {
                candidates: vec!["FS2333".into(), "14T-N72".into()]
            })
        );
    }

    #[test]
    fn name_selects_the_monitor_regardless_of_touch() {
        assert_eq!(
            selected(&desk(), &MonitorSelector::Name("FS2333".into())),
            Ok(MonitorId(3))
        );
    }

    #[test]
    fn primary_is_selected_without_a_name() {
        let mut topology = desk();
        topology.monitors.retain(|monitor| monitor.primary);
        for name in [Some(String::new()), None] {
            topology.monitors[0].name = name;
            let id = topology.monitors[0].id;
            assert_eq!(selected(&topology, &MonitorSelector::Primary), Ok(id));
        }
    }

    #[test]
    fn name_finds_nothing_when_disconnected() {
        let mut topology = desk();
        topology.monitors.retain(|monitor| monitor.id != SUB);
        assert_eq!(
            selected(&topology, &MonitorSelector::Name("14T-N72".into())),
            Err(SelectError::NotFound)
        );
    }

    #[test]
    fn name_is_ambiguous_when_two_monitors_share_it() {
        let mut topology = desk();
        monitor_mut(&mut topology, MonitorId(3)).name = Some("14T-N72".into());
        assert_eq!(
            selected(&topology, &MonitorSelector::Name("14T-N72".into())),
            Err(SelectError::Ambiguous {
                candidates: vec!["14T-N72".into(), "14T-N72".into()]
            })
        );
    }

    #[test]
    fn default_dock_fills_the_bottom_240_px_of_the_touch_monitor() {
        assert_eq!(
            plan(&desk(), &Config::default()),
            Plan::Dock {
                monitor: SUB,
                edge: Edge::Bottom,
                rect: rect(-42, 2400, 1878, 2640),
                screen: rect(-42, 1440, 1878, 2640),
            }
        );
    }

    #[test]
    fn dock_is_hidden_when_no_monitor_can_be_selected() {
        let mut topology = desk();
        topology.monitors.retain(|monitor| monitor.id != SUB);
        assert_eq!(
            plan(&topology, &Config::default()),
            Plan::Hidden(SelectError::NotFound)
        );
    }

    /// リモート接続の間は、どのモニターの名前も取得できない。
    #[test]
    fn dock_chosen_by_name_stays_as_it_is_while_names_are_unavailable() {
        let mut topology = desk();
        for monitor in &mut topology.monitors {
            monitor.name = None;
        }
        let by_name = Config {
            monitor: MonitorSelector::Name("14T-N72".into()),
            ..Config::default()
        };
        assert_eq!(plan(&topology, &by_name), Plan::Keep);
        assert!(
            matches!(
                plan(&topology, &Config::default()),
                Plan::Dock { monitor: SUB, .. }
            ),
            "auto は名前を使わない"
        );
    }

    #[test]
    fn thickness_scales_with_the_dpi_of_the_target_monitor() {
        let mut topology = desk();
        monitor_mut(&mut topology, SUB).dpi = 144;
        assert_eq!(
            dock_on_sub(&topology, Edge::Bottom, 240),
            rect(-42, 2280, 1878, 2640)
        );
    }

    #[test]
    fn each_edge_keeps_the_full_length_of_the_screen() {
        let topology = desk();
        assert_eq!(
            dock_on_sub(&topology, Edge::Bottom, 200),
            rect(-42, 2440, 1878, 2640)
        );
        assert_eq!(
            dock_on_sub(&topology, Edge::Top, 200),
            rect(-42, 1440, 1878, 1640)
        );
        assert_eq!(
            dock_on_sub(&topology, Edge::Left, 200),
            rect(-42, 1440, 158, 2640)
        );
        assert_eq!(
            dock_on_sub(&topology, Edge::Right, 200),
            rect(1678, 1440, 1878, 2640)
        );
    }

    #[test]
    fn thickness_is_capped_at_half_of_the_screen() {
        let topology = desk();
        assert_eq!(
            dock_on_sub(&topology, Edge::Bottom, 800),
            rect(-42, 2040, 1878, 2640)
        );
        assert_eq!(
            dock_on_sub(&topology, Edge::Left, 800),
            rect(-42, 1440, 758, 2640)
        );
        assert_eq!(
            dock_on_sub(&topology, Edge::Right, u32::MAX),
            rect(918, 1440, 1878, 2640)
        );
    }

    #[test]
    fn dashboard_adds_the_work_area_to_the_dock_on_every_edge() {
        for edge in [Edge::Bottom, Edge::Top, Edge::Left, Edge::Right] {
            let dock = dock_on_sub(&desk(), edge, 240);
            let work_area = match edge {
                Edge::Bottom => rect(-42, 1440, 1878, 2400),
                Edge::Top => rect(-42, 1680, 1878, 2640),
                Edge::Left => rect(198, 1440, 1878, 2640),
                Edge::Right => rect(-42, 1440, 1638, 2640),
            };
            assert_eq!(dashboard(dock, work_area), SUB_SCREEN, "{edge:?}");
        }
    }

    #[test]
    fn dashboard_leaves_the_taskbar_uncovered() {
        for (dock, work_area, taskbar, reason) in [
            (
                rect(-42, 2352, 1878, 2592),
                rect(-42, 1440, 1878, 2352),
                rect(-42, 2592, 1878, 2640),
                "ドックと同じ辺",
            ),
            (
                rect(-42, 1440, 1878, 1680),
                rect(-42, 1680, 1878, 2592),
                rect(-42, 2592, 1878, 2640),
                "向かいの辺",
            ),
        ] {
            let uncovered = PhysRect {
                bottom: taskbar.top,
                ..SUB_SCREEN
            };
            assert_eq!(dashboard(dock, work_area), uncovered, "{reason}");
        }
    }

    #[test]
    fn a_window_as_large_as_the_screen_covers_it() {
        assert!(window(SUB_SCREEN).covers(SUB_SCREEN));
        let all_monitors = rect(-1920, -36, 3760, 2640);
        assert!(window(all_monitors).covers(SUB_SCREEN), "またがる全画面");
    }

    #[test]
    fn a_window_that_leaves_a_part_of_the_screen_does_not_cover_it() {
        let main_screen = rect(0, 0, 2560, 1440);
        assert!(!window(main_screen).covers(SUB_SCREEN), "隣の全画面");
        for (short, side) in [
            (rect(-41, 1440, 1878, 2640), "左"),
            (rect(-42, 1441, 1878, 2640), "上"),
            (rect(-42, 1440, 1877, 2640), "右"),
            (rect(-42, 1440, 1878, 2639), "下"),
        ] {
            assert!(!window(short).covers(SUB_SCREEN), "{side}が 1 px 足りない");
        }
    }

    #[test]
    fn a_maximized_window_covers_the_screen_only_in_full_screen() {
        let maximized = |rect| WindowLook {
            maximized: true,
            ..window(rect)
        };
        let on_work_area = maximized(rect(-50, 1432, 1886, 2408));
        assert!(!on_work_area.covers(SUB_SCREEN), "ドックの予約があるとき");
        let on_whole_screen = maximized(rect(-50, 1432, 1886, 2648));
        assert!(!on_whole_screen.covers(SUB_SCREEN), "予約がないとき");
        assert!(
            maximized(SUB_SCREEN).covers(SUB_SCREEN),
            "Chrome は、全画面にしても最大化の印が残る"
        );
    }

    #[test]
    fn the_dock_goes_behind_the_last_full_screen_window_unless_another_window_hides_it() {
        let work_area = rect(-42, 1440, 1878, 2400);
        let full = || window(SUB_SCREEN);
        let small = || window(rect(300, 1700, 900, 2100));
        let maximized = || WindowLook {
            maximized: true,
            ..window(rect(-50, 1432, 1886, 2408))
        };
        let minimized = || WindowLook {
            minimized: true,
            ..maximized()
        };
        for (windows, expected, reason) in [
            (vec![small(), maximized()], None, "全画面がない"),
            (vec![small(), full()], Some(1), "小さなウィンドウが手前"),
            (vec![full(), full()], Some(1), "全画面が2枚"),
            (vec![full(), maximized()], Some(0), "全画面が手前"),
            (vec![maximized(), full()], None, "最大化が手前"),
            (
                vec![window(work_area), full()],
                None,
                "枠のない最大化が手前",
            ),
            (vec![minimized(), full()], Some(1), "最小化は隠さない"),
            (
                vec![full(), maximized(), full()],
                Some(2),
                "全画面の間に最大化",
            ),
        ] {
            let windows = windows.into_iter().enumerate();
            assert_eq!(cover(windows, SUB_SCREEN, work_area), expected, "{reason}");
        }
    }

    #[test]
    fn a_window_that_hides_nothing_does_not_cover_the_screen() {
        let full = || window(SUB_SCREEN);
        for (look, reason) in [
            (
                WindowLook {
                    visible: false,
                    ..full()
                },
                "見えない",
            ),
            (
                WindowLook {
                    minimized: true,
                    ..full()
                },
                "最小化",
            ),
            (
                WindowLook {
                    cloaked: true,
                    ..full()
                },
                "cloaked",
            ),
            (
                WindowLook {
                    click_through: true,
                    ..full()
                },
                "クリックを通す",
            ),
            (
                WindowLook {
                    desktop: true,
                    ..full()
                },
                "デスクトップ",
            ),
        ] {
            assert!(!look.covers(SUB_SCREEN), "{reason}");
        }
    }
}
