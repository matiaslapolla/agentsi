use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::button::Button;
use super::icon::Icon;
use super::scale::{Gap, ink, measure};
use super::status::{Status, Work};
use super::text::Text;
use super::touch::{bar, stack};
use super::{Handler, handler};

/// What the owner says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Approve,
    Reject,
}

/// Where a decision is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    Pending,
    /// The owner decided. It applies in some seconds, and Undo takes it back.
    Saving(Verdict),
    Approved,
    Rejected,
    /// The owner approved it, but what it changes was another one by then.
    Stale,
    /// The verdict did not apply, and why.
    Failed(Verdict, SharedString),
}

type Decide = Rc<dyn Fn(Verdict, &mut Window, &mut App)>;

/// A decision that an agent proposes, or a priority. One press decides.
#[derive(IntoElement)]
pub struct DecisionBlock {
    id: ElementId,
    text: SharedString,
    kind: SharedString,
    reason: Option<SharedString>,
    from: Option<SharedString>,
    now: Decision,
    on_decide: Decide,
    on_undo: Option<Handler>,
}

impl DecisionBlock {
    pub fn new(
        id: impl Into<ElementId>,
        text: impl Into<SharedString>,
        now: Decision,
        on_decide: impl Fn(Verdict, &mut Window, &mut App) + 'static,
    ) -> DecisionBlock {
        DecisionBlock {
            id: id.into(),
            text: text.into(),
            kind: "Decision".into(),
            reason: None,
            from: None,
            now,
            on_decide: Rc::new(on_decide),
            on_undo: None,
        }
    }
    /// It is a priority of the project, with its place: 1 is the first.
    pub fn priority(mut self, place: usize) -> DecisionBlock {
        self.kind = format!("Priority {place}").into();
        self
    }
    /// Why the agent proposes it.
    pub fn reason(mut self, reason: impl Into<SharedString>) -> DecisionBlock {
        self.reason = Some(reason.into());
        self
    }
    /// The agent that proposes it.
    pub fn from(mut self, agent: impl Into<SharedString>) -> DecisionBlock {
        self.from = Some(agent.into());
        self
    }
    /// Takes the verdict back while it is [`Decision::Saving`].
    pub fn on_undo(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> DecisionBlock {
        self.on_undo = Some(handler(f));
        self
    }
}

impl RenderOnce for DecisionBlock {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = ink();
        let id = self.id;
        // Approve, Undo and "Try again" share one focus, so the keyboard stays in the block.
        let focus = window
            .use_keyed_state((id.clone(), "focus"), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let waits = matches!(self.now, Decision::Pending | Decision::Failed(..));
        let decide = |verdict| {
            let f = self.on_decide.clone();
            move |window: &mut Window, cx: &mut App| f(verdict, window, cx)
        };
        let status = match &self.now {
            Decision::Pending => Status::word(Work::NeedsYou),
            Decision::Saving(Verdict::Approve) => Status::word(Work::Running).text("Approving"),
            Decision::Saving(Verdict::Reject) => Status::word(Work::Running).text("Rejecting"),
            Decision::Approved => Status::word(Work::Done).text("Approved"),
            Decision::Rejected => Status::word(Work::Idle).text("Rejected"),
            Decision::Stale => Status::word(Work::Idle).text("Out of date"),
            Decision::Failed(Verdict::Approve, _) => {
                Status::word(Work::Failed).text("Not approved")
            }
            Decision::Failed(Verdict::Reject, _) => Status::word(Work::Failed).text("Not rejected"),
        };
        let part = |name: &'static str| (id.clone(), name);
        let actions = match &self.now {
            Decision::Pending => Some(
                bar(Gap::Small)
                    .child(
                        Button::primary(part("approve"), "Approve")
                            .small()
                            .focus(&focus)
                            .on_press(decide(Verdict::Approve)),
                    )
                    .child(
                        Button::secondary(part("reject"), "Reject")
                            .small()
                            .on_press({
                                let (reject, focus) = (decide(Verdict::Reject), focus.clone());
                                move |window, cx| {
                                    if window.last_input_was_keyboard() {
                                        focus.focus(window, cx);
                                    }
                                    reject(window, cx);
                                }
                            }),
                    ),
            ),
            Decision::Saving(_) => self.on_undo.map(|f| {
                bar(Gap::Small).child(
                    Button::secondary(part("undo"), "Undo")
                        .small()
                        .with_icon(Icon::Undo)
                        .focus(&focus)
                        .on_press_rc(Some(f)),
                )
            }),
            Decision::Failed(verdict, _) => {
                // The owner can also change their mind.
                let (other, word, key) = match verdict {
                    Verdict::Approve => (Verdict::Reject, "Reject", "reject"),
                    Verdict::Reject => (Verdict::Approve, "Approve", "approve"),
                };
                Some(
                    bar(Gap::Small)
                        .flex_wrap()
                        .child(
                            Button::secondary(part("retry"), "Try again")
                                .small()
                                .with_icon(Icon::TryAgain)
                                .focus(&focus)
                                .on_press(decide(*verdict)),
                        )
                        .child(
                            Button::secondary(part(key), word)
                                .small()
                                .on_press(decide(other)),
                        ),
                )
            }
            Decision::Approved | Decision::Rejected | Decision::Stale => None,
        };
        let why = match &self.now {
            Decision::Failed(_, why) => Some(why.clone()),
            Decision::Stale => Some(
                "You approved it, but what it changes had changed before. Nothing applied.".into(),
            ),
            _ => None,
        };
        let about = match &self.from {
            Some(from) => SharedString::from(format!("{} from {from}", self.kind)),
            None => self.kind.clone(),
        };
        stack(Gap::Small)
            .id(id.clone())
            .role(Role::Group)
            .aria_label(SharedString::from(format!("{about}: {}", self.text)))
            .w_full()
            .pl(Gap::Medium.px())
            .pt(Gap::Tight.px())
            .pb(Gap::Tight.px())
            .border_l(measure::SIDE_LINE)
            // The line marks what waits. A closed decision keeps its place and loses the line.
            .border_color(match &self.now {
                Decision::Failed(..) => c.danger.hsla(),
                _ if waits => c.warn.hsla(),
                _ => c.line.hsla(),
            })
            .child(
                bar(Gap::Medium)
                    .flex_wrap()
                    .child(Text::meta(about).one_line())
                    .child(div().flex_none().child(status)),
            )
            .child(Text::reading(self.text).strong())
            .children(self.reason.map(|r| Text::ui(r).quiet()))
            .when_some(why, |el, w| el.child(Text::meta(w).color(c.danger)))
            .children(actions)
    }
}
