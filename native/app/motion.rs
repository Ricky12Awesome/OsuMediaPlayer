use super::*;
use gpui::Instant;

// Sample the CSS timing curve at elapsed time (its x coordinate).
fn bezier(time: f32, x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    if time <= 0. || time >= 1. {
        return time.clamp(0., 1.);
    }
    let curve = |t: f32, a, b| {
        let u = 1. - t;
        3. * u * t * (u * a + t * b) + t * t * t
    };
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..12 {
        let mid = (lo + hi) * 0.5;
        if curve(mid, x1, x2) < time {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    curve((lo + hi) * 0.5, y1, y2)
}

pub(super) fn ease(t: f32) -> f32 {
    bezier(t, 0.25, 0.1, 0.25, 1.)
}

pub(super) fn slide(t: f32) -> f32 {
    bezier(t, 0.22, 1., 0.36, 1.)
}

#[derive(Default)]
pub(super) struct Transition {
    from: f32,
    target: f32,
    start: Option<Instant>,
}

impl Transition {
    fn restart(&mut self, from: f32, target: f32, cx: &App) {
        self.from = from;
        self.target = target;
        self.start = Some(cx.background_executor().now());
    }

    pub fn value(
        &mut self,
        target: f32,
        ms: u64,
        curve: fn(f32) -> f32,
        w: &Window,
        cx: &App,
    ) -> f32 {
        if self.start.is_some() && self.from == target && self.target == target {
            return target;
        }
        let now = cx.background_executor().now();
        if self.start.is_none() || cx.reduce_motion() {
            self.from = target;
            self.target = target;
            self.start = Some(now);
            return target;
        }
        let elapsed = now.saturating_duration_since(self.start.unwrap());
        let progress = elapsed.as_secs_f32() * 1000. / ms as f32;
        let value = if self.from == self.target || progress >= 1. {
            self.target
        } else {
            self.from + (self.target - self.from) * curve(progress)
        };
        if target != self.target {
            self.start = Some(now);
            self.from = value;
            self.target = target;
        }
        if value != target {
            w.request_animation_frame();
        } else {
            self.from = target;
        }
        value
    }
}

pub(super) fn mix(a: Hsla, b: Hsla, f: f32) -> Hsla {
    if f <= 0. {
        return a;
    }
    if f >= 1. {
        return b;
    }
    let (a, b) = (Rgba::from(a), Rgba::from(b));
    let (wa, wb) = ((1. - f) * a.a, f * b.a);
    let alpha = wa + wb;
    let channel = |a, b| (a * wa + b * wb) / alpha.max(f32::EPSILON);
    Rgba {
        r: channel(a.r, b.r),
        g: channel(a.g, b.g),
        b: channel(a.b, b.b),
        a: alpha,
    }
    .into()
}

#[derive(Default)]
struct Interaction {
    hover: bool,
    pressed: bool,
    highlight: Transition,
    press: Transition,
    selection: Transition,
}

#[derive(Clone, Copy)]
pub(super) struct Feedback {
    pub hover: f32,
    pub press: f32,
    pub selected: f32,
}

// The window owns each interaction for exactly as long as its control is mounted.
// Scrolling through the virtual list therefore doesn't accumulate animation state.
#[derive(IntoElement)]
pub(super) struct Control {
    div: Stateful<Div>,
    selected: bool,
    highlighted: bool,
    disabled: bool,
    paint: Box<dyn FnOnce(Stateful<Div>, Feedback) -> Stateful<Div>>,
}

pub(super) fn animate(
    div: Stateful<Div>,
    selected: bool,
    paint: impl FnOnce(Stateful<Div>, Feedback) -> Stateful<Div> + 'static,
) -> Control {
    Control {
        div,
        selected,
        highlighted: false,
        disabled: false,
        paint: Box::new(paint),
    }
}

impl Control {
    pub fn highlighted(mut self, highlighted: bool) -> Self {
        self.highlighted = highlighted;
        self
    }

    // Dims the control and drops its pointer feedback. The action still has to
    // check its own condition, since keyboard and accessibility input can reach it.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn colors(
        mut self,
        selected: bool,
        apply: impl FnOnce(Stateful<Div>, Feedback) -> Stateful<Div> + 'static,
    ) -> Self {
        self.selected = selected;
        let paint = self.paint;
        self.paint = Box::new(move |d, f| apply(paint(d, f), f));
        self
    }
}

impl Styled for Control {
    fn style(&mut self) -> &mut StyleRefinement {
        self.div.style()
    }
}

impl InteractiveElement for Control {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.div.interactivity()
    }
}
impl StatefulInteractiveElement for Control {}
impl ParentElement for Control {
    fn extend(&mut self, children: impl IntoIterator<Item = AnyElement>) {
        self.div.extend(children);
    }
}

impl RenderOnce for Control {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = Element::id(&self.div).expect("stateful control");
        let state = w.use_keyed_state(id, cx, |_, _| Interaction::default());
        let enabled = !self.disabled;
        let feedback = state.update(cx, |s, cx| Feedback {
            hover: s.highlight.value(
                f32::from(enabled && (s.hover || self.highlighted)),
                150,
                ease,
                w,
                cx,
            ),
            press: s
                .press
                .value(f32::from(enabled && s.pressed), 150, ease, w, cx),
            selected: s
                .selection
                .value(f32::from(self.selected), 150, ease, w, cx),
        });
        let hover = state.clone();
        let down = state.clone();
        let release = move |_: &MouseUpEvent, _: &mut Window, cx: &mut App| {
            if state.read(cx).pressed {
                state.update(cx, |s, cx| {
                    s.pressed = false;
                    cx.notify();
                });
            }
        };
        (self.paint)(self.div, feedback)
            .when(self.disabled, |d| {
                d.opacity(0.35).cursor_default().aria_disabled(true)
            })
            .on_hover(move |over, _, cx| {
                hover.update(cx, |s, cx| {
                    s.hover = *over;
                    cx.notify();
                })
            })
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                down.update(cx, |s, cx| {
                    s.pressed = true;
                    cx.notify();
                })
            })
            .on_mouse_up(MouseButton::Left, release.clone())
            .on_mouse_up_out(MouseButton::Left, release)
    }
}

#[derive(Default)]
pub(super) struct Reveal {
    slide: Transition,
    fade: Transition,
    pub fraction: f32,
    pub opacity: f32,
}

impl Reveal {
    fn update(&mut self, visible: bool, panel: bool, w: &Window, cx: &App) {
        let target = f32::from(visible);
        self.fraction = if panel {
            self.slide.value(target, 280, slide, w, cx)
        } else {
            self.slide.value(target, 240, ease, w, cx)
        };
        self.opacity = self
            .fade
            .value(target, if panel { 180 } else { 200 }, ease, w, cx);
    }
}

#[derive(Default)]
pub(super) struct Caption {
    pub bounds: Rc<Cell<Bounds<Pixels>>>,
    pub offset: Point<Pixels>,
    pub opacity: f32,
    dragging: bool,
    x: Transition,
    y: Transition,
    fade: Transition,
}

impl Caption {
    pub fn settle(&mut self, origin: Point<Pixels>, cx: &App) {
        // Re-align the text immediately, then slide from its last painted position.
        let delta = self.bounds.get().origin - origin;
        self.x.restart(delta.x.into(), 0., cx);
        self.y.restart(delta.y.into(), 0., cx);
    }

    fn update(&mut self, drag: Option<Drag>, w: &Window, cx: &App) {
        if let Some(Drag::Caption {
            offset: Some(offset),
            ..
        }) = drag
        {
            if !self.dragging {
                self.fade.restart(0.78, 0.92, cx);
            }
            self.dragging = true;
            self.offset = offset;
            self.opacity = self.fade.value(0.92, 160, ease, w, cx);
        } else {
            self.dragging = false;
            self.offset = point(
                px(self.x.value(0., 260, slide, w, cx)),
                px(self.y.value(0., 260, slide, w, cx)),
            );
            self.opacity = self.fade.value(1., 180, ease, w, cx);
        }
    }
}

#[derive(Default)]
pub(super) struct Layout {
    pub caption: Caption,
    pub list: Reveal,
    pub maps: Reveal,
    pub settings: Reveal,
    pub transport: Reveal,
    /// How far the video has faded in over the artwork.
    pub video: f32,
    video_fade: Transition,
    seek: Transition,
    pub tooltip: f32,
    pub last_preview: f32,
    equalizer_start: Option<Instant>,
    pub bars: [f32; 3],
}

impl Music {
    pub(super) fn update_motion(&mut self, w: &Window, cx: &App) {
        // A stacked list stays put while the settings slide over it.
        let list =
            self.list_shown() || (self.stacked() && (self.narrow() || !self.prefs.sidebar_hidden));
        let m = &mut self.motion;
        m.caption.update(self.drag, w, cx);
        m.list.update(list, true, w, cx);
        m.maps.update(!self.prefs.maps_hidden, true, w, cx);
        m.settings.update(self.prefs.settings_open, true, w, cx);
        m.transport.update(!self.hidden, false, w, cx);
        if self.video.is_none() {
            m.video_fade.restart(0., 0., cx);
        }
        m.video = m
            .video_fade
            .value(f32::from(self.video.is_some()), 220, ease, w, cx);
        m.tooltip = m
            .seek
            .value(f32::from(self.preview.is_some()), 150, ease, w, cx);
        // Playback already publishes frames. Sample their monotonic clock so the
        // equalizer doesn't jump with seeks or run slower at half playback speed.
        if self.playing && !cx.reduce_motion() {
            let now = cx.background_executor().now();
            let elapsed = now.saturating_duration_since(*m.equalizer_start.get_or_insert(now));
            m.bars = [(13., 0.), (7., 0.4), (16., 0.2)].map(|(height, delay)| {
                let phase = ((elapsed.as_secs_f32() + delay) / 0.7) % 2.;
                let scale = bezier(1. - (phase - 1.).abs(), 0.42, 0., 0.58, 1.);
                height * (0.35 + 0.65 * scale)
            });
        } else {
            m.equalizer_start = None;
            m.bars = [13., 7., 16.];
        }
        if let Some(f) = self.preview {
            m.last_preview = f;
        }
    }
}
