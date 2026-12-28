//! The brief and the stories of a project, to read and to edit. Both are optional.

use agentsi_proto::desk_api::Objective;
use agentsi_proto::roles_api::{
    BriefChange, BriefView, RolesBriefSet, RolesBriefSetParams, SourceOfTruth,
};
use agentsi_proto::story_api::{StoryConfig, StoryConfigure, StoryConfigureParams, StorySetup};
use agentsi_ui::kit::{self, Area, Button, Field, Gap, Line, Section, Select, Text, layout};
use gpui_kit::*;

use super::{Part, ProjectScreen, press};
use crate::screens::detail;

/// The stages of a project, with the word of the core and the one of the screen.
const STAGES: [(&str, &str); 5] = [
    ("idea", "An idea"),
    ("building", "In the making"),
    ("launched", "Launched"),
    ("growing", "Growing"),
    ("maintenance", "In maintenance"),
];
const GOALS_MAX: usize = 3;

pub struct Goal {
    id: String,
    text: Line,
    signal: Line,
    due: Line,
}

pub struct BriefForm {
    what: Area,
    audience: Line,
    stage: usize,
    goals: Vec<Goal>,
    out: Area,
    stars: Area,
    sources: Area,
}

pub struct StoriesForm {
    test: Line,
    gate: Area,
    budget: Line,
    /// The folder of the repo, when it is not the first one of the project.
    repo: Option<String>,
}

fn line(value: &str, example: &'static str, window: &mut Window, cx: &mut App) -> Line {
    let line = kit::line(example, window, cx);
    line.update(cx, |l, cx| l.set_value(value.to_string(), window, cx));
    line
}

fn area(value: &str, example: &'static str, window: &mut Window, cx: &mut App) -> Area {
    let area = kit::area(example, window, cx);
    area.update(cx, |a, cx| a.set_value(value.to_string(), window, cx));
    area
}

fn text(line: &Line, cx: &App) -> String {
    line.read(cx).value().trim().to_string()
}

fn lines(area: &Area, cx: &App) -> Vec<String> {
    let text = area.read(cx).value();
    let lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    lines.map(String::from).collect()
}

fn goal(o: Option<&Objective>, window: &mut Window, cx: &mut App) -> Goal {
    let of = |f: fn(&Objective) -> &String| o.map(f).cloned().unwrap_or_default();
    Goal {
        id: of(|o| &o.id),
        text: line(&of(|o| &o.text), "Ten people use it each day", window, cx),
        signal: line(&of(|o| &o.signal), "Logins of a week", window, cx),
        due: line(&of(|o| &o.due), "2027-03-31", window, cx),
    }
}

/// `kind | where | note`, one for each line.
fn source_line(s: &SourceOfTruth) -> String {
    let mut parts = vec![s.kind.as_str(), s.reference.as_str()];
    if !s.note.is_empty() {
        parts.push(&s.note);
    }
    parts.join(" | ")
}

fn source_of(line: &str) -> SourceOfTruth {
    let mut parts = line.splitn(3, '|').map(|p| p.trim().to_string());
    let first = parts.next().unwrap_or_default();
    match parts.next() {
        Some(reference) => SourceOfTruth {
            kind: first,
            reference,
            note: parts.next().unwrap_or_default(),
        },
        // Only an address.
        None => SourceOfTruth {
            kind: "other".into(),
            reference: first,
            note: String::new(),
        },
    }
}

impl BriefForm {
    fn new(brief: Option<&BriefView>, window: &mut Window, cx: &mut App) -> BriefForm {
        let b = brief.cloned().unwrap_or_default();
        let stage = STAGES.iter().position(|(id, _)| *id == b.stage);
        let mut goals: Vec<Goal> = b
            .objectives
            .iter()
            .take(GOALS_MAX)
            .map(|o| goal(Some(o), window, cx))
            .collect();
        if goals.is_empty() {
            goals.push(goal(None, window, cx));
        }
        let sources: Vec<String> = b.sources_of_truth.iter().map(source_line).collect();
        BriefForm {
            what: area(
                &b.what,
                "A mail client for people with much mail",
                window,
                cx,
            ),
            audience: line(&b.audience, "Small teams", window, cx),
            stage: stage.unwrap_or(1),
            goals,
            out: area(&b.out_of_scope.join("\n"), "A web version", window, cx),
            stars: area(&b.north_stars.join("\n"), "docs/product.md", window, cx),
            sources: area(
                &sources.join("\n"),
                "issues | github.com/me/app | Open bugs",
                window,
                cx,
            ),
        }
    }

    /// The brief of the form, or what the owner must write first.
    fn read(&self, cx: &App) -> Result<BriefChange, String> {
        let what = self.what.read(cx).value().trim().to_string();
        if what.is_empty() {
            return Err("Write what the project is.".into());
        }
        let mut objectives = Vec::new();
        for (i, g) in self.goals.iter().enumerate() {
            let (said, signal, due) = (text(&g.text, cx), text(&g.signal, cx), text(&g.due, cx));
            if said.is_empty() && signal.is_empty() && due.is_empty() {
                continue;
            }
            if said.is_empty() {
                return Err(format!("Goal {} has no text.", i + 1));
            }
            if !is_date(&due) {
                return Err(format!(
                    "Goal {} needs a last day such as 2027-03-31.",
                    i + 1
                ));
            }
            objectives.push(Objective {
                id: g.id.clone(),
                text: said,
                signal,
                due,
            });
        }
        if objectives.is_empty() {
            return Err("Write one goal.".into());
        }
        Ok(BriefChange {
            what,
            audience: text(&self.audience, cx),
            stage: STAGES[self.stage].0.into(),
            objectives,
            north_stars: lines(&self.stars, cx),
            out_of_scope: lines(&self.out, cx),
            sources_of_truth: Some(
                lines(&self.sources, cx)
                    .iter()
                    .map(|l| source_of(l))
                    .collect(),
            ),
        })
    }
}

/// `YYYY-MM-DD`. The core checks that the day exists.
fn is_date(text: &str) -> bool {
    text.len() == 10
        && text.bytes().enumerate().all(|(i, b)| match i {
            4 | 7 => b == b'-',
            _ => b.is_ascii_digit(),
        })
}

impl StoriesForm {
    fn new(
        now: Option<&StoryConfig>,
        first: Option<&str>,
        window: &mut Window,
        cx: &mut App,
    ) -> StoriesForm {
        let test = now.map_or("", |c| &c.test);
        let gate = now.map(|c| c.gate.join("\n")).unwrap_or_default();
        let budget = now.map_or(5.0, |c| c.budget_usd);
        StoriesForm {
            test: line(test, "npm test -- {files}", window, cx),
            gate: area(&gate, "npm run lint", window, cx),
            budget: line(&budget.to_string(), "5", window, cx),
            repo: now
                .map(|c| c.repo.clone())
                .filter(|r| Some(r.as_str()) != first),
        }
    }

    fn read(&self, cx: &App) -> Result<StorySetup, String> {
        let test = text(&self.test, cx);
        if !test.contains("{files}") {
            return Err("The test command needs {files} where the test files go.".into());
        }
        let gate = lines(&self.gate, cx);
        if gate.is_empty() {
            return Err("Write one check at least.".into());
        }
        let budget = text(&self.budget, cx).replace(',', ".").parse::<f64>();
        let budget = budget.ok().filter(|b| b.is_finite() && *b > 0.0);
        let Some(budget) = budget else {
            return Err("The limit is a number of USD above 0.".into());
        };
        Ok(StorySetup {
            test,
            gate,
            repo: self.repo.clone(),
            budget_usd: Some(budget),
        })
    }
}

impl ProjectScreen {
    pub(super) fn edit_brief(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.brief.value().and_then(Option::as_ref).cloned();
        let form = BriefForm::new(now.as_ref(), window, cx);
        let focus = form.what.focus_handle(cx);
        self.brief_form = Some(form);
        self.flash = None;
        window.focus(&focus, cx);
        cx.notify();
    }

    pub(super) fn save_brief(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.brief_form.as_ref().filter(|_| !self.busy) else {
            return;
        };
        let brief = match form.read(cx) {
            Ok(brief) => brief,
            Err(why) => {
                self.failed(Part::Brief, why);
                cx.notify();
                return;
            }
        };
        self.busy = true;
        let params = RolesBriefSetParams {
            product: self.product.clone(),
            brief,
        };
        self.ask::<RolesBriefSet>(&params, cx, |this, r, _| {
            this.busy = false;
            match r {
                Ok(r) => {
                    this.brief.settle(Ok(r.brief));
                    this.brief_form = None;
                    this.done(Part::Brief, "The brief is saved.");
                }
                Err(e) => this.failed(Part::Brief, e.to_string()),
            }
        });
        cx.notify();
    }

    pub(super) fn edit_stories(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.stories.value().and_then(Option::as_ref).cloned();
        let first = self.paths().into_iter().next();
        let form = StoriesForm::new(now.as_ref(), first.as_deref(), window, cx);
        let focus = form.test.focus_handle(cx);
        self.stories_form = Some(form);
        self.flash = None;
        window.focus(&focus, cx);
        cx.notify();
    }

    pub(super) fn save_stories(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &self.stories_form else {
            return;
        };
        match form.read(cx) {
            Ok(setup) => self.set_stories(Some(setup), cx),
            Err(why) => {
                self.failed(Part::Stories, why);
                cx.notify();
            }
        }
    }

    fn set_stories(&mut self, stories: Option<StorySetup>, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        let said = if stories.is_some() {
            "Stories are on."
        } else {
            "Stories are off. The ones that are there stay."
        };
        let params = StoryConfigureParams {
            product: self.product.clone(),
            stories,
        };
        self.ask::<StoryConfigure>(&params, cx, move |this, r, cx| {
            this.busy = false;
            match r {
                Ok(_) => {
                    this.stories_form = None;
                    this.done(Part::Stories, said);
                    this.reload(cx);
                }
                Err(e) => this.failed(Part::Stories, e.to_string()),
            }
        });
        cx.notify();
    }

    pub(super) fn brief_part(&mut self, cx: &mut Context<Self>) -> Section {
        let part = Section::new("Brief");
        if self.brief_form.is_some() {
            return part
                .children(self.brief_fields(cx))
                .children(self.note(Part::Brief));
        }
        let again = press(cx, |this: &mut Self, _, cx| this.reload(cx));
        let Some(brief) = self.brief.value() else {
            return part.child(detail::not_loaded(&self.brief, "the brief", again).inline());
        };
        let edit = press(cx, |this: &mut Self, window, cx| {
            this.edit_brief(window, cx)
        });
        let Some(b) = brief else {
            return part
                .child(
                    Text::ui("The agents work without a brief. With one, they know what the project is for. The first meeting also asks for it.")
                        .quiet(),
                )
                .child(
                    layout::line(Gap::Small).child(
                        Button::secondary("brief-write", "Write the brief").on_press(edit),
                    ),
                )
                .children(self.note(Part::Brief));
        };
        let stage = STAGES.iter().find(|(id, _)| *id == b.stage);
        let mut part = part
            .action(Button::quiet("brief-edit", "Edit").small().on_press(edit))
            .child(Text::reading(b.what.clone()));
        if !b.audience.is_empty() {
            part = part.fact("For", b.audience.clone());
        }
        part = part.fact(
            "Stage",
            stage.map_or(b.stage.clone(), |(_, w)| w.to_string()),
        );
        for (i, o) in b.objectives.iter().enumerate() {
            let mut goal = format!("{} Until {}.", ended(&o.text), o.due);
            if !o.signal.is_empty() {
                goal.push_str(&format!(" Sign: {}", o.signal));
            }
            part = part.fact(format!("Goal {}", i + 1), goal);
        }
        for (name, items) in [
            ("Not part of it", &b.out_of_scope),
            ("Documents", &b.north_stars),
        ] {
            if !items.is_empty() {
                part = part.fact(name, items.join(", "));
            }
        }
        if !b.sources_of_truth.is_empty() {
            let all: Vec<_> = b
                .sources_of_truth
                .iter()
                .map(|s| s.reference.clone())
                .collect();
            part = part.fact("Sources", all.join(", "));
        }
        part.children(self.note(Part::Brief))
    }

    fn brief_fields(&self, cx: &mut Context<Self>) -> Option<Div> {
        let form = self.brief_form.as_ref()?;
        let me = cx.weak_entity();
        let stage = Select::new(
            "brief-stage",
            "Stage",
            STAGES.map(|(_, word)| word),
            Some(form.stage),
        )
        .on_choose(move |i, _, cx| {
            let _ = me.update(cx, |this, cx| {
                if let Some(f) = &mut this.brief_form {
                    f.stage = i;
                }
                cx.notify();
            });
        });
        let mut all = layout::form()
            .child(Field::area(
                "brief-what",
                "What is this project?",
                &form.what,
            ))
            .child(Field::line(
                "brief-audience",
                "Who is it for?",
                &form.audience,
            ))
            .child(stage);
        for (i, g) in form.goals.iter().enumerate() {
            let n = i + 1;
            all = all
                .child(Field::line(("goal", i), format!("Goal {n}"), &g.text))
                .child(Field::line(
                    ("goal-signal", i),
                    format!("How do you see goal {n}?"),
                    &g.signal,
                ))
                .child(
                    Field::line(("goal-due", i), format!("Last day of goal {n}"), &g.due)
                        .hint("Year, month and day: 2027-03-31"),
                );
        }
        if form.goals.len() < GOALS_MAX {
            let add = press(cx, |this: &mut Self, window, cx| {
                let new = goal(None, window, cx);
                if let Some(f) = &mut this.brief_form {
                    f.goals.push(new);
                }
                cx.notify();
            });
            all = all.child(
                layout::line(Gap::Small)
                    .child(Button::quiet("goal-add", "Add a goal").on_press(add)),
            );
        }
        let save = press(cx, |this: &mut Self, _, cx| this.save_brief(cx));
        let cancel = press(cx, |this: &mut Self, _, cx| {
            this.brief_form = None;
            this.flash = None;
            cx.notify();
        });
        Some(
            all.child(
                Field::area("brief-out", "What is not part of it?", &form.out)
                    .hint("One for each line"),
            )
            .child(
                Field::area("brief-stars", "Documents about the direction", &form.stars)
                    .hint("One path for each line, from the folder of the project"),
            )
            .child(
                Field::area("brief-sources", "Where the facts are", &form.sources)
                    .hint("One for each line: issues, analytics, docs or other | where | note"),
            )
            .child(
                layout::line(Gap::Small)
                    .child(Button::secondary("brief-cancel", "Cancel").on_press(cancel))
                    .child(
                        Button::primary("brief-save", "Save the brief")
                            .loading(self.busy)
                            .on_press(save),
                    ),
            ),
        )
    }

    pub(super) fn stories_part(&mut self, cx: &mut Context<Self>) -> Section {
        let part = Section::new("Stories");
        if let Some(form) = &self.stories_form {
            let save = press(cx, |this: &mut Self, _, cx| this.save_stories(cx));
            let cancel = press(cx, |this: &mut Self, _, cx| {
                this.stories_form = None;
                this.flash = None;
                cx.notify();
            });
            return part
                .child(
                    layout::form()
                        .child(
                            Field::line("stories-test", "Test command", &form.test)
                                .hint("{files} is where the test files go"),
                        )
                        .child(
                            Field::area("stories-gate", "Checks before a review", &form.gate)
                                .hint("One command for each line"),
                        )
                        .child(Field::line(
                            "stories-budget",
                            "Most cost of one story, in USD",
                            &form.budget,
                        ))
                        .child(
                            layout::line(Gap::Small)
                                .child(
                                    Button::secondary("stories-cancel", "Cancel").on_press(cancel),
                                )
                                .child(
                                    Button::primary("stories-save", "Save")
                                        .loading(self.busy)
                                        .on_press(save),
                                ),
                        ),
                )
                .children(self.note(Part::Stories));
        }
        let again = press(cx, |this: &mut Self, _, cx| this.reload(cx));
        let Some(stories) = self.stories.value() else {
            return part.child(detail::not_loaded(&self.stories, "the choice", again).inline());
        };
        let edit = press(cx, |this: &mut Self, window, cx| {
            this.edit_stories(window, cx)
        });
        let part = match stories {
            None => part
                .child(
                    Text::ui("Stories are off. A story is one piece of work that an agent does on its own branch, with your tests and checks.")
                        .quiet(),
                )
                .child(layout::line(Gap::Small).child(
                    Button::secondary("stories-on", "Turn stories on").on_press(edit),
                )),
            Some(c) => {
                let off = press(cx, |this: &mut Self, _, cx| this.set_stories(None, cx));
                part.action(Button::quiet("stories-edit", "Edit").small().on_press(edit))
                    .path("Test command", c.test.clone())
                    .path("Checks", c.gate.join(", "))
                    .fact("Most cost", format!("{} for one story", crate::format::usd(c.budget_usd)))
                    .child(
                        layout::line(Gap::Small).child(
                            Button::secondary("stories-off", "Turn stories off")
                                .loading(self.busy)
                                .on_press(off),
                        ),
                    )
            }
        };
        part.children(self.note(Part::Stories))
    }
}

/// `text` with an end.
fn ended(text: &str) -> String {
    let text = text.trim();
    if text.ends_with(['.', '!', '?']) {
        text.into()
    } else {
        format!("{text}.")
    }
}
