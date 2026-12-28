use std::rc::Rc;

use gpui_kit::*;

use super::button::Button;
use super::code::Code;
use super::icon::Icon;
use super::scale::{Gap, Type, ink, measure, radius};
use super::status::{Status, Work};
use super::text::Text;
use super::touch::{bar, first_line, probe, stack};

/// What the owner answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Allow,
    AllowInChat,
    Deny,
}

/// Where a question of an agent is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    Waiting,
    /// The answer goes to the agent.
    Answering(Answer),
    Answered(Answer),
    /// It ended with no answer, and why.
    Ended(SharedString),
    /// The answer did not go, and why. The owner can answer again.
    Failed(SharedString),
}

type OnAnswer = Rc<dyn Fn(Answer, &mut Window, &mut App)>;

/// An agent asks before it acts. The block shows exactly what happens after a yes.
#[derive(IntoElement)]
pub struct PermissionBlock {
    id: ElementId,
    title: SharedString,
    what: (SharedString, SharedString, bool),
    now: Asked,
    quote: Option<(SharedString, SharedString)>,
    warnings: Vec<SharedString>,
    in_chat: Option<SharedString>,
    note: Option<SharedString>,
    on_answer: OnAnswer,
}

impl PermissionBlock {
    /// `title` is the action in plain words. `name` and `text` are the exact command.
    pub fn new(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        name: impl Into<SharedString>,
        text: impl Into<SharedString>,
        now: Asked,
        on_answer: impl Fn(Answer, &mut Window, &mut App) + 'static,
    ) -> PermissionBlock {
        PermissionBlock {
            id: id.into(),
            title: title.into(),
            what: (name.into(), text.into(), false),
            now,
            quote: None,
            warnings: Vec::new(),
            in_chat: None,
            note: None,
            on_answer: Rc::new(on_answer),
        }
    }
    /// The text is a patch.
    pub fn diff(mut self) -> PermissionBlock {
        self.what.2 = true;
        self
    }
    /// Why the agent asks, in its own words. The block shows them as a quote.
    pub fn quote(
        mut self,
        who: impl Into<SharedString>,
        words: impl Into<SharedString>,
    ) -> PermissionBlock {
        self.quote = Some((who.into(), words.into()));
        self
    }
    /// What the owner must know before a yes.
    pub fn warnings<S: Into<SharedString>>(
        mut self,
        warnings: impl IntoIterator<Item = S>,
    ) -> PermissionBlock {
        self.warnings = warnings.into_iter().map(Into::into).collect();
        self
    }
    /// Offers "Allow in this chat". The sentence says what it covers.
    pub fn in_chat(mut self, covers: impl Into<SharedString>) -> PermissionBlock {
        self.in_chat = Some(covers.into());
        self
    }
    /// A fact about the work, such as the files that are not in the copy.
    pub fn note(mut self, note: impl Into<SharedString>) -> PermissionBlock {
        self.note = Some(note.into());
        self
    }
}

impl RenderOnce for PermissionBlock {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let c = ink();
        let id = self.id;
        let part = |name: &'static str| (id.clone(), name);
        let open = matches!(self.now, Asked::Waiting | Asked::Failed(_));
        let status = match &self.now {
            Asked::Waiting => Status::word(Work::NeedsYou),
            Asked::Answering(_) => Status::word(Work::Running).text("Sending the answer"),
            Asked::Answered(Answer::Allow) => Status::word(Work::Done).text("Allowed"),
            Asked::Answered(Answer::AllowInChat) => {
                Status::word(Work::Done).text("Allowed in this chat")
            }
            Asked::Answered(Answer::Deny) => Status::word(Work::Idle).text("Denied"),
            Asked::Ended(_) => Status::word(Work::Idle).text("Ended"),
            Asked::Failed(_) => Status::word(Work::Failed).text("The answer did not go"),
        };
        let why = match &self.now {
            Asked::Ended(why) => Some(Text::ui(why.clone()).quiet()),
            Asked::Failed(why) => Some(Text::ui(why.clone()).color(c.danger)),
            _ => None,
        };
        let (name, text, diff) = self.what;
        let code = Code::new(part("what"), name, text);
        let warnings = self.warnings.into_iter().map(|w| {
            bar(Gap::Small)
                .items_start()
                .child(first_line(Icon::NeedsYou, true, Type::UI, c.warn))
                .child(div().flex_1().min_w_0().child(Text::ui(w)))
        });
        let quote = self.quote.map(|(who, words)| {
            stack(Gap::Tight)
                .pl(Gap::Medium.px())
                .border_l(measure::SIDE_LINE)
                .border_color(c.line)
                .child(Text::meta(format!("{who} says")))
                .child(Text::ui(format!("\u{201c}{words}\u{201d}")).quiet())
        });
        let answer = |a: Answer| {
            let f = self.on_answer.clone();
            move |window: &mut Window, cx: &mut App| f(a, window, cx)
        };
        let actions = open.then(|| {
            bar(Gap::Small)
                .debug_selector(|| "permission-answers".into())
                .flex_wrap()
                .child(
                    Button::primary(part("allow"), "Allow")
                        .small()
                        .on_press(answer(Answer::Allow)),
                )
                .children(self.in_chat.is_some().then(|| {
                    Button::secondary(part("in-chat"), "Allow in this chat")
                        .small()
                        .on_press(answer(Answer::AllowInChat))
                }))
                .child(
                    Button::secondary(part("deny"), "Deny")
                        .small()
                        .on_press(answer(Answer::Deny)),
                )
        });
        stack(Gap::Medium)
            .id(id.clone())
            .debug_selector(probe("permission"))
            .role(Role::Group)
            .aria_label(self.title.clone())
            .w_full()
            .p(Gap::Medium.px())
            .rounded(radius::SURFACE)
            .border(measure::LINE)
            .border_color(if open { c.warn } else { c.line })
            .child(
                stack(Gap::Tight)
                    .child(status)
                    .child(Text::ui(self.title).strong()),
            )
            .child(if diff { code.diff() } else { code })
            .children(warnings)
            .children(quote)
            .children(self.note.map(Text::meta))
            .children(why)
            .children(actions)
            .children(
                self.in_chat
                    .filter(|_| open)
                    .map(|covers| Text::meta(format!("Allow in this chat covers this: {covers}"))),
            )
    }
}
