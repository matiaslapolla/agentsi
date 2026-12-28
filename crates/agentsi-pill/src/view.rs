//! The pill window on Linux: a layer-shell surface on the overlay layer.
//!
//! The window exists only while the pill shows something. Hidden is no surface
//! and no frame. A phase that animates draws on a 30 Hz timer, the others draw once.

use crate::link::{self, LinkEvent, LinkSender};
use crate::state::{Effect, Input, Mark, Model, Phase};
use agentsi_ui::kit::{self, Gap, Work};
use agentsi_ui::tokens::pill::{self, STEP};
use agentsi_ui::tokens::{Color, current_palette};
use futures::StreamExt;
use futures::channel::mpsc::UnboundedReceiver;
use gpui::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
use gpui::{
    App, Bounds, Context, Entity, MouseButton, Pixels, Render, Window, WindowBackgroundAppearance,
    WindowBounds, WindowHandle, WindowKind, WindowOptions, div, point, prelude::*,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

const FRAME: Duration = Duration::from_millis(33);
const BARS: usize = 9;

/// Counts the frames that the view draws. `AGENTSI_PILL_STATS` prints it.
pub static FRAMES: AtomicU64 = AtomicU64::new(0);

/// Called for each effect, on the window thread. The speech code (U12) plugs in here.
pub type EffectHook = Arc<dyn Fn(&Effect) + Send + Sync>;
/// Called for each new keep time of the voice models, on the window thread.
pub type KeepHook = Arc<dyn Fn(crate::keep::KeepTime) + Send + Sync>;
/// Called when the voices of the settings changed, on the window thread.
pub type VoicesHook = Arc<dyn Fn() + Send + Sync>;

pub struct Options {
    pub start: Model,
    pub link: LinkSender,
    pub events: UnboundedReceiver<LinkEvent>,
    pub hook: EffectHook,
    pub keep: KeepHook,
    pub voices: VoicesHook,
    /// Stop the program after this time. `None` runs until the process ends.
    pub lifetime: Option<Duration>,
}

fn wide(phase: Phase) -> bool {
    phase == Phase::Error
}

pub fn run(options: Options) {
    gpui_platform::application()
        .with_assets(kit::Assets)
        .run(move |cx: &mut App| {
            agentsi_ui::init(cx);
            cx.set_quit_mode(gpui::QuitMode::Explicit);
            let Options {
                start,
                link,
                mut events,
                hook,
                keep,
                voices,
                lifetime,
            } = options;
            let app = cx.new(|_| PillApp {
                model: start,
                window: None,
                opening: false,
                link,
                hook,
                armed: 0,
                ticking: false,
                since: Instant::now(),
            });
            app.update(cx, |app, cx| app.sync(cx));
            // This task owns the app. With no window, nothing else does.
            cx.spawn(async move |cx| {
                while let Some(event) = events.next().await {
                    app.update(cx, |app, cx| match event {
                        LinkEvent::Input(input) => app.input(input, cx),
                        LinkEvent::DictationTarget(_) => {}
                        LinkEvent::Keep(k) => keep(k),
                        LinkEvent::Voices => voices(),
                    });
                }
            })
            .detach();
            if let Some(lifetime) = lifetime {
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(lifetime).await;
                    cx.update(|cx| cx.quit());
                })
                .detach();
            }
        });
}

/// The window that shows now, and the width class it opened with.
struct Open {
    handle: WindowHandle<PillView>,
    wide: bool,
}

struct PillApp {
    model: Model,
    window: Option<Open>,
    /// A window was asked for and is not open yet.
    opening: bool,
    link: LinkSender,
    hook: EffectHook,
    /// The generation whose timeout is armed.
    armed: u64,
    ticking: bool,
    /// When the phase started, for the animation clock.
    since: Instant,
}

impl PillApp {
    fn snap(&self) -> Snap {
        Snap {
            phase: self.model.phase(),
            mark: self.model.mark(),
            error: self.model.error().map(str::to_owned),
            since: self.since,
        }
    }

    /// Pushes the model to the window. The view never reads the app: the window
    /// renders inside the update that opens it.
    fn redraw(&self, cx: &mut Context<Self>) {
        if let Some(open) = &self.window {
            let snap = self.snap();
            let _ = open.handle.update(cx, |view, _, cx| {
                view.snap = snap;
                cx.notify();
            });
        }
    }

    fn input(&mut self, input: Input, cx: &mut Context<Self>) {
        let before = self.model.generation();
        let effects = self.model.apply(input);
        for effect in &effects {
            match effect {
                Effect::StopRecording => link::stop_recording(self.link.clone()),
                Effect::EndConversation => link::stop_conversation(self.link.clone()),
                _ => {}
            }
            (self.hook)(effect);
        }
        if self.model.generation() != before {
            self.since = Instant::now();
        }
        self.sync(cx);
    }

    /// Makes the window, the limit timer and the frame timer match the model.
    fn sync(&mut self, cx: &mut Context<Self>) {
        let phase = self.model.phase();
        let width_class = wide(phase);
        if let Some(open) = &self.window
            && (phase == Phase::Hidden || open.wide != width_class)
        {
            let _ = open
                .handle
                .update(cx, |_, window, _| window.remove_window());
            self.window = None;
        }
        if phase != Phase::Hidden && self.window.is_none() && !self.opening {
            let app = cx.entity();
            let snap = self.snap();
            let opened = Instant::now();
            let bounds = Bounds {
                origin: point(Pixels::ZERO, Pixels::ZERO),
                size: pill::window(width_class),
            };
            let window = cx.open_window(
                WindowOptions {
                    titlebar: None,
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    app_id: Some("agentsi-pill".to_string()),
                    window_background: WindowBackgroundAppearance::Transparent,
                    kind: WindowKind::LayerShell(LayerShellOptions {
                        namespace: "agentsi-pill".to_string(),
                        layer: Layer::Overlay,
                        anchor: Anchor::TOP,
                        margin: Some((pill::MARGIN, Pixels::ZERO, Pixels::ZERO, Pixels::ZERO)),
                        keyboard_interactivity: KeyboardInteractivity::None,
                        ..Default::default()
                    }),
                    focus: false,
                    ..Default::default()
                },
                move |_, cx| cx.new(|_| PillView { app, snap }),
            );
            self.opening = true;
            // The task is never dropped early: a drop between the open and this update would
            // leave a window that nothing closes.
            cx.spawn(async move |this, cx| {
                let result = window.await;
                let _ = this.update(cx, |app, cx| {
                    app.opening = false;
                    match result {
                        Ok(handle) => {
                            app.window = Some(Open {
                                handle,
                                wide: width_class,
                            });
                            if crate::stats_enabled() {
                                eprintln!("agentsi-pill: window opened in {:?}", opened.elapsed());
                            }
                            // The phase can change while the window opens.
                            app.sync(cx);
                        }
                        Err(e) => eprintln!("agentsi-pill: cannot open the window: {e}"),
                    }
                });
            })
            .detach();
        }
        self.arm_limit(cx);
        self.arm_frames(cx);
        self.redraw(cx);
    }

    fn arm_limit(&mut self, cx: &mut Context<Self>) {
        let generation = self.model.generation();
        if self.armed == generation {
            return;
        }
        self.armed = generation;
        if let Some(limit) = self.model.limit() {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(limit).await;
                let _ = this.update(cx, |app, cx| app.input(Input::Timeout { generation }, cx));
            })
            .detach();
        }
    }

    fn arm_frames(&mut self, cx: &mut Context<Self>) {
        if self.ticking || !self.model.phase().animated() {
            return;
        }
        self.ticking = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(FRAME).await;
                let keep = this
                    .update(cx, |app, cx| {
                        if !app.model.phase().animated() {
                            app.ticking = false;
                            return false;
                        }
                        app.redraw(cx);
                        true
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        })
        .detach();
    }
}

/// What the view draws.
struct Snap {
    phase: Phase,
    /// Toggle dictation or conversation mode: the microphone is open with no key held.
    mark: Option<Mark>,
    error: Option<String>,
    since: Instant,
}

struct PillView {
    app: Entity<PillApp>,
    snap: Snap,
}

impl Render for PillView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        FRAMES.fetch_add(1, Ordering::Relaxed);
        let app = self.app.clone();
        face(&self.snap, self.snap.since.elapsed().as_secs_f32())
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                // The click handler runs inside an update of this window. Closing the window
                // there fails, so the input runs after the update ends.
                let app = app.clone();
                cx.defer(move |cx| app.update(cx, |app, cx| app.input(Input::Click, cx)));
            })
    }
}

/// The pill `t` seconds after its phase started.
fn face(snap: &Snap, t: f32) -> gpui::Div {
    let phase = snap.phase;
    let content = match phase {
        Phase::Error => error_line(snap.error.as_deref().unwrap_or("Error")).into_any_element(),
        Phase::Listening => listening(t, snap.mark == Some(Mark::Toggle)).into_any_element(),
        Phase::Transcribing => dots(t).into_any_element(),
        Phase::Waiting => waiting().into_any_element(),
        Phase::Preparing | Phase::Speaking | Phase::Hidden => bars(phase, t).into_any_element(),
    };
    let conversing = snap.mark == Some(Mark::Conversation);
    let colors = current_palette();
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .gap(STEP)
        .rounded(pill::ROUND)
        .bg(colors.hover.alpha(0.92))
        .border_1()
        .border_color(colors.control_border.hsla())
        .when(conversing, |el| el.child(conversation_mark()))
        .child(content)
}

fn bar(height: Pixels, color: Color, alpha: f32) -> impl IntoElement {
    div()
        .w(STEP)
        .h(height)
        .rounded(pill::ROUND)
        .bg(color.alpha(alpha))
}

/// Preparing: a slow wave. Speaking: loud and quiet syllables, 4 each second.
fn bars(phase: Phase, t: f32) -> impl IntoElement {
    let speaking = phase == Phase::Speaking;
    div()
        .flex()
        .items_center()
        .gap(STEP)
        .children((0..BARS).map(move |i| {
            let i = i as f32;
            let level = if speaking {
                let syllable = ((t * 4.0).sin() * 0.5 + 0.5) * (0.6 + 0.4 * (i * 1.7).sin().abs());
                1.0 + 6.0 * syllable
            } else {
                1.0 + 2.5 * (0.5 + 0.5 * (t * 5.5 + i * 0.8).sin())
            };
            bar(
                STEP * level.round(),
                current_palette().accent,
                if speaking { 1.0 } else { 0.6 },
            )
        }))
}

/// Listening: a red dot that pulses, and bars that follow the voice. Toggle dictation puts a
/// ring around the dot: the microphone stays open with no key held.
/// The level is a placeholder until the speech-in code reports the microphone level.
fn listening(t: f32, toggle: bool) -> impl IntoElement {
    let pulse = 0.55 + 0.45 * (t * 4.0).sin().abs();
    let dot = div()
        .size(STEP * 3.)
        .rounded(pill::ROUND)
        .bg(current_palette().danger.alpha(pulse));
    div()
        .flex()
        .items_center()
        .gap(STEP * 3.)
        .child(if toggle {
            div()
                .size(STEP * 5.)
                .flex()
                .items_center()
                .justify_center()
                .rounded(pill::ROUND)
                .border_1()
                .border_color(current_palette().danger.alpha(0.8))
                .child(dot)
                .into_any_element()
        } else {
            dot.into_any_element()
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap(STEP)
                .children((0..7).map(move |i| {
                    let i = i as f32;
                    let level = 1.0
                        + 4.0
                            * (0.5 + 0.5 * (t * 6.0 + i * 1.3).sin())
                            * (0.6 + 0.4 * (t * 2.3 + i).sin().abs());
                    bar(STEP * level.round(), current_palette().text, 0.85)
                })),
        )
}

/// Transcribing: three dots in a row, one lit at a time.
fn dots(t: f32) -> impl IntoElement {
    let lit = ((t * 3.0) as usize) % 3;
    div()
        .flex()
        .items_center()
        .gap(STEP * 2.)
        .children((0..3).map(move |i| {
            div()
                .size(STEP * 2.)
                .rounded(pill::ROUND)
                .bg(current_palette()
                    .accent
                    .alpha(if i == lit { 1.0 } else { 0.35 }))
        }))
}

/// Waiting: three dots, all lit at half strength. It does not move, so the pill draws no frame
/// while the pane works.
fn waiting() -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(STEP * 2.)
        .children((0..3).map(|_| {
            div()
                .size(STEP * 2.)
                .rounded(pill::ROUND)
                .bg(current_palette().accent.alpha(0.5))
        }))
}

/// Conversation mode: a small speech bubble before the phase. The microphone is open or ready.
fn conversation_mark() -> impl IntoElement {
    div()
        .w(STEP * 5.)
        .h(STEP * 4.)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .gap(STEP)
        .rounded(pill::BUBBLE)
        .border_1()
        .border_color(current_palette().accent.alpha(0.9))
        .children((0..2).map(|_| {
            div()
                .size(STEP)
                .rounded(pill::ROUND)
                .bg(current_palette().accent.alpha(0.9))
        }))
}

fn error_line(message: &str) -> impl IntoElement {
    kit::layout::line(Gap::Small)
        .px(STEP * 4.)
        .child(kit::Status::word(Work::Failed).text(message.to_owned()))
}

#[cfg(test)]
mod shots {
    use std::sync::Arc;

    use agentsi_ui::appearance::{ColorTheme, Motion};
    use agentsi_ui::tokens::font;
    use gpui::HeadlessAppContext;
    use gpui_renderer_wgpu::CosmicTextSystem;

    use gpui::Size;

    use super::*;

    /// Every phase of the pill, one under the other.
    struct Phases;

    impl Render for Phases {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let snap = |phase, mark| Snap {
                phase,
                mark,
                error: Some("The microphone does not answer. Look at Dictate and Talk.".into()),
                since: Instant::now(),
            };
            let all = [
                snap(Phase::Preparing, None),
                snap(Phase::Speaking, None),
                snap(Phase::Listening, None),
                snap(Phase::Listening, Some(Mark::Toggle)),
                snap(Phase::Transcribing, None),
                snap(Phase::Waiting, Some(Mark::Conversation)),
                snap(Phase::Error, None),
            ];
            kit::layout::fill().children(all.map(|s| {
                let size = pill::window(wide(s.phase));
                kit::layout::panel(Gap::Small)
                    .child(div().w(size.width).h(size.height).child(face(&s, 0.4)))
            }))
        }
    }

    /// `AGENTSI_SHOTS=<dir>`: images of the pill, light and dark. Its text does not
    /// follow the text size of the app. No test compares them.
    #[test]
    #[ignore = "writes images"]
    fn shots_of_the_pill() {
        let dir = std::path::PathBuf::from(std::env::var_os("AGENTSI_SHOTS").unwrap());
        std::fs::create_dir_all(&dir).unwrap();
        let mut cx = HeadlessAppContext::with_platform(
            Arc::new(CosmicTextSystem::new(font::UI)),
            Arc::new(kit::Assets),
            gpui_platform::current_headless_renderer,
        );
        cx.update(agentsi_ui::init);
        cx.update(|cx| Motion::Reduced.apply(cx));
        for (name, theme) in [("light", ColorTheme::Light), ("dark", ColorTheme::Dark)] {
            cx.update(|cx| theme.apply(cx));
            let size = Size::new(Pixels::from(380.), Pixels::from(540.));
            let window = cx.open_window(size, |_, cx| cx.new(|_| Phases)).unwrap();
            cx.run_until_parked();
            let image = cx.capture_screenshot(window.into()).unwrap();
            image.save(dir.join(format!("pill-{name}.png"))).unwrap();
        }
    }
}
