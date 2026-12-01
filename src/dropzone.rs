//! Files dragged into Lumo's window: the composer dropzone's state, overlay and routing. The
//! visual follows opencode-rune's drop overlay; the drop itself goes through the same attachment
//! pipeline clipboard paste uses, so chips, size cap and dedupe stay identical.

use std::path::PathBuf;

use opencode_kit::model::AttachmentInput;
use rune::{Anim, Curve, Easing, El, Icon, Shape, Spring, SpringPair, TextStyle, Transition, Tx, col, el, icon, text};
use rune_kit::Kit;
use session_view::composer::ComposerHost;

use crate::State;

/// Backdrop blur radius in points.
const BLUR: f32 = 1.5;
/// The overlay's exit duration in seconds.
pub const EXIT: f64 = 0.2;
const LABEL: TextStyle = TextStyle::new(15.0, 530.0).lh(24.0);

static UPLOAD: Icon = Icon {
    name: "lumo-drop-upload",
    view: 16.0,
    body: r#"<path d="M8 12.5V3.5M4.5 7L8 3.5L11.5 7" stroke="currentColor" stroke-width="1.4" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// 200 ms ease-out cubic, as Desktop's drop overlay uses.
pub fn fade() -> Curve {
    Curve::tween(0.2, Easing::cubic(0.215, 0.61, 0.355, 1.0))
}

/// A file drag's presence over the page: the overlay stays while a drop lands, then fades out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dropzone {
    #[default]
    Idle,
    Over,
    Landed,
    /// The drag left or the drop settled; the overlay fades and slides until due (ms).
    Leaving { due: u64, input: AttachmentInput },
}

impl Dropzone {
    /// The overlay is visible.
    pub fn shown(self) -> bool {
        matches!(self, Dropzone::Over | Dropzone::Landed)
    }

    /// The overlay is on the page, showing or leaving.
    pub fn present(self) -> bool {
        self != Dropzone::Idle
    }
}

/// What moves the state machine.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Enter,
    Leave { now: f64, input: AttachmentInput },
    Dropped,
    Settled { now: f64, input: AttachmentInput },
    Tick { now: f64 },
    /// Escape, window blur or a drop with no composer: clear without a lingering overlay.
    Cancel,
}

/// What a change asks of the frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Effect {
    Fade,
    FadeUntil(f64),
    Instant,
}

/// The host boundary: state, what the selected model reads, and the paste attachment path.
pub trait Host {
    fn dropzone(&self) -> Dropzone;
    fn dropzone_mut(&mut self) -> &mut Dropzone;
    fn attachment_input(&self) -> AttachmentInput;
    fn attach_paths(&mut self, paths: &[PathBuf]);
}

pub fn step(state: &mut Dropzone, event: Event) -> Option<Effect> {
    let leave = |now: f64, input| {
        let due = now + EXIT;
        (Dropzone::Leaving { due: (due * 1000.0).ceil() as u64, input }, Effect::FadeUntil(due))
    };
    let (next, effect) = match (*state, event) {
        (Dropzone::Idle | Dropzone::Leaving { .. }, Event::Enter) => (Dropzone::Over, Effect::Fade),
        (Dropzone::Over, Event::Leave { now, input }) => leave(now, input),
        (_, Event::Dropped) => (Dropzone::Landed, Effect::Instant),
        (Dropzone::Landed, Event::Settled { now, input }) => leave(now, input),
        (Dropzone::Leaving { due, .. }, Event::Tick { now }) if now * 1000.0 >= due as f64 => {
            (Dropzone::Idle, Effect::Instant)
        }
        (_, Event::Cancel) => (Dropzone::Idle, Effect::Instant),
        _ => return None,
    };
    *state = next;
    Some(effect)
}

fn apply(effect: Option<Effect>, tx: &mut Tx) -> bool {
    match effect {
        Some(Effect::Fade) => tx.animated(),
        Some(Effect::FadeUntil(due)) => {
            tx.animated();
            tx.wake_at(due);
        }
        Some(Effect::Instant) => tx.instant(),
        None => return false,
    }
    true
}

/// Hover state change, without a frame transaction, so it can be tested on its own.
pub fn hover_event(host: &mut dyn Host, over: bool, now: f64) -> Option<Effect> {
    let event = if over {
        Event::Enter
    } else {
        Event::Leave { now, input: host.attachment_input() }
    };
    step(host.dropzone_mut(), event)
}

/// Land a drop and route its paths through the existing paste pipeline.
pub fn route(host: &mut dyn Host, paths: &[PathBuf]) -> Option<Effect> {
    let effect = step(host.dropzone_mut(), Event::Dropped);
    if !paths.is_empty() {
        host.attach_paths(paths);
    }
    effect
}

/// Every frame after a drop hears the clock, so the overlay cannot stick.
pub fn poll_event(host: &mut dyn Host, now: f64) -> Option<Effect> {
    let zone = host.dropzone();
    if !matches!(zone, Dropzone::Landed | Dropzone::Leaving { .. }) {
        return None;
    }
    let event = match zone {
        Dropzone::Landed => Event::Settled { now, input: host.attachment_input() },
        _ => Event::Tick { now },
    };
    step(host.dropzone_mut(), event)
}

/// Escape and window blur clear an overlay that is showing or fading.
pub fn cancel_event(host: &mut dyn Host) -> Option<Effect> {
    if !host.dropzone().present() {
        return None;
    }
    step(host.dropzone_mut(), Event::Cancel)
}

/// The page's drop hover handler.
pub fn hover(s: &mut State, over: bool, tx: &mut Tx) {
    apply(hover_event(s, over, tx.clock()), tx);
}

/// The page's drop handler. Only the Agents page with an open session has a composer to attach
/// to; a drop on unrelated UI clears the overlay and attaches nothing.
pub fn drop(s: &mut State, paths: &[PathBuf], tx: &mut Tx) {
    if s.ws.space != crate::space::Space::Agents || s.oc.active.is_none() {
        apply(cancel_event(s), tx);
        return;
    }
    apply(route(s, paths), tx);
}

/// Called from the frame poll, and woken by tx.wake_at when the exit ends.
pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    apply(poll_event(s, tx.clock()), tx)
}

/// Window blur and Escape both take this path.
pub fn cancel(s: &mut State, tx: &mut Tx) {
    apply(cancel_event(s), tx);
}

/// The overlay's words for what the model reads.
pub fn label(input: AttachmentInput) -> &'static str {
    match (input.image, input.pdf) {
        (false, false) => "Drop files to attach",
        (true, false) => "Drop images to attach",
        (false, true) => "Drop PDFs to attach",
        (true, true) => "Drop images or PDFs to attach",
    }
}

/// The overlay under the window, over every page: inert, so it never steals a drop.
pub fn overlay(host: &dyn Host, k: &Kit, size: (f32, f32), reduced: bool) -> El {
    let zone = host.dropzone();
    let input = match zone {
        Dropzone::Leaving { input, .. } => input,
        _ => host.attachment_input(),
    };
    layer(k, size, zone, label(input), reduced)
}

/// A full-page inert layer: edge-faded frost, wash, masked diagonal stripes, an upload badge and
/// the label. Contents stay while the layer fades, sliding 4 pt down as they go.
pub fn layer(k: &Kit, (w, h): (f32, f32), zone: Dropzone, label: &str, reduced: bool) -> El {
    let shown = zone.shown();
    let curve = || if reduced { Anim::INSTANT } else { fade().into() };
    let layer = el()
        .key("drop-layer")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .inert()
        .opacity(if shown { 1.0 } else { 0.0 })
        .opacity_motion(curve());
    if !zone.present() || w <= 0.0 || h <= 0.0 {
        return layer;
    }
    // Held until the layer has faded; its own opacity does the fading.
    let hold = || Transition::identity().springs(SpringPair::new(Spring::new(0.3, 0.0), Spring::new(0.3, 0.0)));
    let (wash, stripe, card) = if k.dark { (0.06, 0.14, k.c.layer_02) } else { (0.04, 0.07, k.c.bg_base) };
    let badge = k.elevate(
        el().size(40.0, 40.0).radius(20.0).fill(card).center().child(icon(&UPLOAD, 22.0).color(k.c.icon_muted)),
        &k.elevation.floating,
    );
    let frost = el()
        .key("drop-frost")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .clip_fade(0.25 * w, 0.28 * h, 0.25 * w, 0.28 * h)
        .transition(hold())
        .child(el().w_full().h_full().backdrop_blur(BLUR));
    let words = col()
        .key("drop-content")
        .gap(20.0)
        .center()
        .offset(0.0, if shown { 0.0 } else { 4.0 })
        .offset_motion(curve())
        .opacity(if shown { 1.0 } else { 0.0 })
        .opacity_motion(curve())
        .child(badge)
        .child(text(label.to_owned()).font(LABEL).color(k.c.text_base));
    let content = el()
        .key("drop-overlay")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .fill(k.c.text_base.alpha(wash))
        .transition(hold())
        .child(el().absolute(0.0, 0.0).w_full().h_full().fill(k.c.bg_base.alpha(0.25))
            .shape(stripes(w, h, k.c.text_base.alpha(stripe * 0.6))))
        .center()
        .child(words);
    layer.child(frost).child(content)
}

/// Diagonal stripes faded at the window's edges and centre, like a masked CSS repeating
/// gradient. Each quad takes the mask at its centre.
fn stripes(w: f32, h: f32, ink: rune::Color) -> Shape {
    const PERIOD: f32 = 24.0;
    const STEP: f32 = 12.0;
    let k = std::f32::consts::FRAC_1_SQRT_2;
    let cw = w.min(1200.0);
    let (cx, cy) = (w / 2.0, h / 2.0);
    let at = |t: f32, u: f32| [cx + (t + u) * k, cy + (t - u) * k];
    let mask = |[x, y]: [f32; 2]| {
        let fx = (x - (cx - cw / 2.0)) / cw;
        let side = (fx / 0.12).min((1.0 - fx) / 0.12).clamp(0.0, 1.0);
        let r = (((x - cx) / (0.59 * cw)).powi(2) + ((y - cy) / (0.4 * h)).powi(2)).sqrt();
        let radial = if r < 0.58 { 1.0 - 0.28 * r / 0.58 } else { (0.72 * (1.0 - r) / 0.42).max(0.0) };
        side * radial
    };
    let reach = (cw + h) * k / 2.0;
    let mut shape = Shape::new();
    let mut t = -(reach / PERIOD).ceil() * PERIOD + PERIOD / 2.0;
    while t < reach {
        let mut u = -reach;
        while u < reach {
            let a = ink.a * mask(at(t + PERIOD / 4.0, u + STEP / 2.0));
            if a > 0.002 {
                let quad = vec![at(t, u), at(t + PERIOD / 2.0, u), at(t + PERIOD / 2.0, u + STEP), at(t, u + STEP)];
                shape = shape.fill(quad, ink.alpha(a));
            }
            u += STEP;
        }
        t += PERIOD;
    }
    shape
}

impl Host for State {
    fn dropzone(&self) -> Dropzone {
        self.dropzone
    }
    fn dropzone_mut(&mut self) -> &mut Dropzone {
        &mut self.dropzone
    }
    fn attachment_input(&self) -> AttachmentInput {
        self.oc.attachment_input()
    }
    fn attach_paths(&mut self, paths: &[PathBuf]) {
        // The same entry point the pinned session-view calls on clipboard paste.
        self.composer_paste_files(paths);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake {
        zone: Dropzone,
        input: AttachmentInput,
        attached: Vec<PathBuf>,
    }

    impl Host for Fake {
        fn dropzone(&self) -> Dropzone { self.zone }
        fn dropzone_mut(&mut self) -> &mut Dropzone { &mut self.zone }
        fn attachment_input(&self) -> AttachmentInput { self.input }
        fn attach_paths(&mut self, paths: &[PathBuf]) { self.attached.extend_from_slice(paths); }
    }

    fn due(now: f64) -> u64 { ((now + EXIT) * 1000.0).ceil() as u64 }

    #[test]
    fn enter_shows_and_leave_fades() {
        let mut z = Dropzone::Idle;
        assert_eq!(step(&mut z, Event::Enter), Some(Effect::Fade));
        assert_eq!(z, Dropzone::Over);
        assert!(z.shown());
        let input = AttachmentInput { image: true, pdf: false };
        assert_eq!(step(&mut z, Event::Leave { now: 1.0, input }), Some(Effect::FadeUntil(1.0 + EXIT)));
        assert_eq!(z, Dropzone::Leaving { due: due(1.0), input });
        assert!(!z.shown());
        assert!(z.present());
        // A drag returning before the exit ends shows the overlay again.
        assert_eq!(step(&mut z, Event::Enter), Some(Effect::Fade));
        assert_eq!(z, Dropzone::Over);
    }

    #[test]
    fn tick_clears_leaving_only_after_due() {
        let mut z = Dropzone::Leaving { due: due(2.0), input: AttachmentInput::default() };
        assert_eq!(step(&mut z, Event::Tick { now: 2.0 }), None);
        assert!(z.present());
        assert_eq!(step(&mut z, Event::Tick { now: 2.2 }), Some(Effect::Instant));
        assert_eq!(z, Dropzone::Idle);
        assert!(!z.present());
    }

    #[test]
    fn drop_lands_settles_then_fades() {
        let mut z = Dropzone::Over;
        assert_eq!(step(&mut z, Event::Dropped), Some(Effect::Instant));
        assert_eq!(z, Dropzone::Landed);
        assert!(z.shown());
        let input = AttachmentInput { image: false, pdf: true };
        assert_eq!(step(&mut z, Event::Settled { now: 3.0, input }), Some(Effect::FadeUntil(3.0 + EXIT)));
        assert_eq!(z, Dropzone::Leaving { due: due(3.0), input });
    }

    #[test]
    fn cancel_clears_every_live_state() {
        for z in [Dropzone::Over, Dropzone::Landed, Dropzone::Leaving { due: due(1.0), input: AttachmentInput::default() }] {
            let mut host = Fake { zone: z, ..Fake::default() };
            assert_eq!(cancel_event(&mut host), Some(Effect::Instant));
            assert_eq!(host.zone, Dropzone::Idle);
            assert!(host.attached.is_empty());
        }
        let mut host = Fake::default();
        assert_eq!(cancel_event(&mut host), None);
    }

    #[test]
    fn drop_routes_paths_through_the_paste_pipeline() {
        let mut host = Fake { zone: Dropzone::Over, ..Fake::default() };
        let paths = vec![PathBuf::from("/tmp/a.png"), PathBuf::from("/tmp/b.pdf")];
        assert_eq!(route(&mut host, &paths), Some(Effect::Instant));
        assert_eq!(host.zone, Dropzone::Landed);
        assert_eq!(host.attached, paths);
    }

    #[test]
    fn hover_leave_keeps_the_models_input_for_the_exit() {
        let mut host = Fake { zone: Dropzone::Over, input: AttachmentInput { image: true, pdf: true }, ..Fake::default() };
        assert_eq!(hover_event(&mut host, false, 5.0), Some(Effect::FadeUntil(5.0 + EXIT)));
        assert_eq!(host.zone, Dropzone::Leaving { due: due(5.0), input: host.input });
        assert_eq!(label(host.input), "Drop images or PDFs to attach");
    }

    #[test]
    fn poll_is_quiet_until_a_drop_settles() {
        let mut host = Fake::default();
        assert_eq!(poll_event(&mut host, 9.0), None);
        assert_eq!(host.zone, Dropzone::Idle);
        let mut host = Fake { zone: Dropzone::Landed, ..Fake::default() };
        assert_eq!(poll_event(&mut host, 9.0), Some(Effect::FadeUntil(9.0 + EXIT)));
        assert_eq!(host.zone, Dropzone::Leaving { due: due(9.0), input: host.input });
        assert_eq!(poll_event(&mut host, 9.1), None);
        assert_eq!(poll_event(&mut host, 9.2), Some(Effect::Instant));
        assert_eq!(host.zone, Dropzone::Idle);
    }
}
