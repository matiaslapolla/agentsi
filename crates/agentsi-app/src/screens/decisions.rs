//! The decisions of a project that wait for the owner, from its meetings, its agents and the
//! owner. One press decides (`crate::verdicts`). The owner can add one, put one in the archive and
//! take it out again.

use agentsi_proto::marks_api::{
    ArchiveArchive, ArchiveKind, ArchiveParams, ArchiveRestore, ArchivedDecision, DecisionAdd,
    DecisionAddParams, DecisionArchived, DecisionArchivedParams,
};
use agentsi_ui::kit::{self, Gap, Work, layout};
use gpui_kit::*;

use super::detail;
use crate::link::CallError;
use crate::model::CoreState;
use crate::nav::Nav;
use crate::screens::ScreenSpec;
use crate::verdicts;

struct Form {
    text: kit::Line,
    why: kit::Area,
    action: kit::Line,
}

pub struct DecisionsScreen {
    product: String,
    core: Entity<CoreState>,
    form: Option<Form>,
    archived: Option<Vec<ArchivedDecision>>,
    busy: bool,
    said: Option<(Work, String)>,
    focus: FocusHandle,
    _subs: [Subscription; 2],
}

impl DecisionsScreen {
    pub fn new(product: String, core: Entity<CoreState>, cx: &mut Context<Self>) -> Self {
        let verdicts = verdicts::shared(&core, cx);
        DecisionsScreen {
            _subs: [
                cx.observe(&core, |_, _, cx| cx.notify()),
                cx.observe(&verdicts, |_, _, cx| cx.notify()),
            ],
            product,
            core,
            form: None,
            archived: None,
            busy: false,
            said: None,
            focus: cx.focus_handle().tab_stop(true),
        }
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    pub fn open_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let form = Form {
            text: kit::line("What to decide", window, cx),
            why: kit::area("Why it matters", window, cx),
            action: kit::line("What an agent does after a yes", window, cx),
        };
        window.focus(&form.text.focus_handle(cx), cx);
        self.form = Some(form);
        cx.notify();
    }

    fn add(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &self.form else { return };
        let text = form.text.read(cx).value().trim().to_string();
        let why = form.why.read(cx).value().trim().to_string();
        let action = form.action.read(cx).value().trim().to_string();
        if text.is_empty() || why.is_empty() {
            self.said = Some((Work::Failed, "Write what to decide, and why.".into()));
            cx.notify();
            return;
        }
        let call = self
            .core
            .read(cx)
            .link
            .call::<DecisionAdd>(&DecisionAddParams {
                product: self.product.clone(),
                text,
                why,
                action: Some(action).filter(|a| !a.is_empty()),
                agent: None,
            });
        self.write(call, "The decision is in the list.", cx, |this, _| {
            this.form = None
        });
    }

    fn archive(&mut self, id: i64, away: bool, cx: &mut Context<Self>) {
        let link = self.core.read(cx).link.clone();
        let params = ArchiveParams {
            product: self.product.clone(),
            kind: ArchiveKind::Decision,
            id: Some(id.to_string()),
        };
        let shown = self.archived.is_some();
        let after = move |this: &mut Self, cx: &mut Context<Self>| {
            if shown {
                this.read_archive(cx);
            }
        };
        if away {
            let call = link.call::<ArchiveArchive>(&params);
            self.write(call, "The decision is in the archive.", cx, after);
        } else {
            let call = link.call::<ArchiveRestore>(&params);
            self.write(call, "The decision waits again.", cx, after);
        }
    }

    fn write<T: 'static>(
        &mut self,
        call: impl Future<Output = Result<T, CallError>> + 'static,
        done: &'static str,
        cx: &mut Context<Self>,
        after: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
    ) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.said = None;
        cx.spawn(async move |this, cx| {
            let result = call.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(_) => {
                        this.said = Some((Work::Done, done.into()));
                        after(this, cx);
                    }
                    Err(e) => this.said = Some((Work::Failed, e.to_string())),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn toggle_archive(&mut self, cx: &mut Context<Self>) {
        if self.archived.take().is_none() {
            self.archived = Some(Vec::new());
            self.read_archive(cx);
        }
        cx.notify();
    }

    fn read_archive(&mut self, cx: &mut Context<Self>) {
        let call = self
            .core
            .read(cx)
            .link
            .call::<DecisionArchived>(&DecisionArchivedParams {
                product: self.product.clone(),
            });
        cx.spawn(async move |this, cx| {
            let result = call.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(r) => this.archived = Some(r.decisions),
                    Err(e) => this.said = Some((Work::Failed, e.to_string())),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn press<F>(&self, cx: &Context<Self>, f: F) -> impl Fn(&mut Window, &mut App) + use<F>
    where
        F: Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    {
        let me = cx.weak_entity();
        move |window, cx| {
            let _ = me.update(cx, |this, cx| f(this, window, cx));
        }
    }

    fn form(&self, cx: &Context<Self>) -> Option<Div> {
        let form = self.form.as_ref()?;
        Some(
            layout::form()
                .child(kit::Field::line("text", "Decision", &form.text))
                .child(kit::Field::area("why", "Why", &form.why))
                .child(kit::Field::line(
                    "action",
                    "Next step (optional)",
                    &form.action,
                ))
                .child(
                    layout::line(Gap::Small)
                        .child(
                            kit::Button::primary("add", "Add the decision")
                                .loading(self.busy)
                                .on_press(self.press(cx, |this, _, cx| this.add(cx))),
                        )
                        .child(
                            kit::Button::secondary("cancel", "Cancel").on_press(self.press(
                                cx,
                                |this, _, cx| {
                                    this.form = None;
                                    cx.notify();
                                },
                            )),
                        ),
                ),
        )
    }
}

impl Render for DecisionsScreen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pending = self
            .core
            .read(cx)
            .decisions
            .get(&self.product)
            .cloned()
            .unwrap_or_default();
        let new = |cx: &Context<Self>| {
            kit::Button::secondary("new", "New decision")
                .small()
                .on_press(self.press(cx, |this, window, cx| this.open_form(window, cx)))
        };
        let blocks: Vec<Div> = pending
            .iter()
            .map(|d| {
                let id = d.id;
                let (mut block, _) =
                    verdicts::block(&self.core, &self.product, id, d.text.clone(), "pending", cx);
                if let Some(why) = &d.why {
                    block = block.reason(why.clone());
                }
                let source = d.minutes_id.clone().map(|m| {
                    let spec = ScreenSpec::minute(&self.product, &m);
                    kit::Button::quiet(("source", id as usize), "Open the meeting")
                        .small()
                        .on_press(move |_, cx| Nav::open(cx, spec.clone()))
                });
                layout::column(Gap::Small).child(block).child(
                    layout::line(Gap::Small).children(source).child(
                        kit::Button::quiet(("archive", id as usize), "Put in the archive")
                            .small()
                            .on_press(
                                self.press(cx, move |this, _, cx| this.archive(id, true, cx)),
                            ),
                    ),
                )
            })
            .collect();
        let archived = self.archived.as_ref().map(|all| {
            let rows = all.iter().map(|d| {
                let id = d.id;
                layout::split()
                    .child(
                        layout::rest()
                            .child(kit::Text::ui(d.text.clone().unwrap_or_default()).quiet()),
                    )
                    .child(
                        kit::Button::quiet(("restore", id as usize), "Restore")
                            .small()
                            .on_press(
                                self.press(cx, move |this, _, cx| this.archive(id, false, cx)),
                            ),
                    )
            });
            layout::column(Gap::Small)
                .child(kit::Text::heading("Archive"))
                .children(
                    all.is_empty()
                        .then(|| kit::Text::meta("The archive is empty.")),
                )
                .children(rows)
        });
        let toggle = kit::Button::quiet(
            "show-archive",
            if archived.is_some() {
                "Hide the archive"
            } else {
                "Show the archive"
            },
        )
        .small()
        .on_press(self.press(cx, |this, _, cx| this.toggle_archive(cx)));
        let mut header = kit::Header::new("Decisions").meta(match blocks.len() {
            0 => "none waits".to_string(),
            1 => "1 waits".to_string(),
            n => format!("{n} wait"),
        });
        if !blocks.is_empty() && self.form.is_none() {
            header = header.action(new(cx));
        }
        let empty = (blocks.is_empty() && self.form.is_none())
            .then(|| detail::empty("No decision waits for you.", new(cx)));
        let content = layout::column(Gap::Wide)
            .children(
                self.said
                    .clone()
                    .map(|(work, text)| layout::said(work, text)),
            )
            .children(self.form(cx))
            .children(blocks)
            .children(empty)
            .child(layout::line(Gap::Small).child(toggle))
            .children(archived);
        detail::frame()
            .track_focus(&self.focus)
            .child(header)
            .child(detail::body("decisions", "Decisions", content))
    }
}
