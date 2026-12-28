//! Each component of the kit in each of its states. The gallery draws them, and the tests of
//! `tests/kit.rs` measure them.
use std::cell::Cell;
use std::rc::Rc;

use agentsi_ui::kit::layout::{column, form, line};
use agentsi_ui::kit::preview::{Preview, previewed};
use agentsi_ui::kit::*;
use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement as _, SharedString, Styled as _, Window, div, px,
};

pub type Build = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

/// One state of one component.
#[derive(Clone)]
pub struct Specimen {
    pub component: &'static str,
    pub state: &'static str,
    /// The room below the component for what floats, in px.
    pub room: f32,
    /// It covers the window, so it has its own image.
    pub scene: bool,
    pub build: Build,
}

/// The components of the kit, with the states that each one has.
pub const STATES: [(&str, &[&str]); 25] = [
    ("code", &["normal"]),
    ("text", &["normal"]),
    (
        "button",
        &["normal", "hover", "pressed", "focus", "disabled", "loading"],
    ),
    (
        "field",
        &[
            "normal",
            "empty",
            "focus",
            "disabled",
            "loading",
            "read only",
            "error",
        ],
    ),
    (
        "row",
        &[
            "normal", "hover", "pressed", "focus", "disabled", "selected", "loading", "tree",
        ],
    ),
    ("status", &["normal"]),
    ("header", &["normal"]),
    ("notice", &["empty", "loading", "error", "focus"]),
    (
        "overlay",
        &[
            "normal", "hover", "pressed", "focus", "menu", "popover", "tip", "dialog",
        ],
    ),
    (
        "choice",
        &[
            "normal", "hover", "pressed", "focus", "disabled", "selected", "error",
        ],
    ),
    (
        "select",
        &[
            "normal", "empty", "hover", "focus", "disabled", "loading", "error", "open", "search",
        ],
    ),
    ("section", &["normal", "focus"]),
    ("progress", &["normal", "empty", "full"]),
    ("page", &["normal", "focus", "narrow"]),
    (
        "tab",
        &[
            "normal",
            "hover",
            "pressed",
            "focus",
            "disabled",
            "selected",
            "needs you",
        ],
    ),
    ("palette", &["normal", "loading", "empty"]),
    ("toast", &["normal", "error", "focus"]),
    (
        "message",
        &["normal", "streaming", "stopped", "error", "focus"],
    ),
    (
        "composer",
        &[
            "normal", "empty", "focus", "loading", "running", "blocked", "error", "list",
        ],
    ),
    (
        "tool line",
        &[
            "normal", "hover", "pressed", "focus", "running", "open", "error",
        ],
    ),
    (
        "permission",
        &["normal", "diff", "sending", "allowed", "ended", "error"],
    ),
    ("chip", &["normal"]),
    ("transcript", &["normal"]),
    (
        "decision",
        &[
            "normal",
            "hover",
            "pressed",
            "focus",
            "loading",
            "approved",
            "rejected",
            "out of date",
            "error",
        ],
    ),
    (
        "object",
        &[
            "normal", "hover", "pressed", "focus", "loading", "error", "parts",
        ],
    ),
];

thread_local! {
    static LONG: Cell<bool> = const { Cell::new(false) };
}

/// Each text of the specimens gets 200 characters, one of them a long word with no space.
pub fn use_long_text(on: bool) {
    LONG.with(|l| l.set(on));
}

fn t(text: &str) -> SharedString {
    if !LONG.with(Cell::get) {
        return text.to_string().into();
    }
    let word = "/home/someone/projects/a-long-folder-name-with-no-space-in-it/src/reminders";
    let mut long = format!("{text} {word}");
    while long.chars().count() < 200 {
        long.push_str(" and more words");
    }
    long.chars().take(200).collect::<String>().into()
}

fn nothing(_: &mut Window, _: &mut App) {}

fn text_line(id: &'static str, value: &str, window: &mut Window, cx: &mut App) -> Line {
    let value = if value.is_empty() {
        "".into()
    } else {
        t(value)
    };
    window.use_keyed_state(id, cx, |window, cx| {
        InputState::new(window, cx)
            .placeholder(t("For example, Lumen"))
            .default_value(value)
    })
}

fn text_area(id: &'static str, value: &str, window: &mut Window, cx: &mut App) -> Area {
    let value = if value.is_empty() {
        "".into()
    } else {
        t(value)
    };
    window.use_keyed_state(id, cx, |window, cx| {
        TextareaState::new(window, cx)
            .placeholder("Ask, or type / for a command")
            .auto_grow(2, 8)
            .default_value(value)
    })
}

struct List(Vec<Specimen>);

impl List {
    fn add<E: IntoElement>(
        &mut self,
        component: &'static str,
        state: &'static str,
        build: impl Fn(&mut Window, &mut App) -> E + 'static,
    ) -> &mut Specimen {
        self.0.push(Specimen {
            component,
            state,
            room: 0.,
            scene: false,
            build: Rc::new(move |window, cx| build(window, cx).into_any_element()),
        });
        self.0.last_mut().expect("one was added")
    }

    /// The states that the pointer and the focus give, on the first control of `build`.
    fn touched<E: IntoElement>(
        &mut self,
        component: &'static str,
        build: impl Fn(&mut Window, &mut App) -> E + Clone + 'static,
    ) {
        for (state, preview) in [
            ("hover", Preview::Hover),
            ("pressed", Preview::Press),
            ("focus", Preview::Focus),
        ] {
            let build = build.clone();
            self.add(component, state, move |window, cx| {
                previewed(preview, build(window, cx))
            });
        }
    }
}

/// Every specimen, in the order of [`STATES`].
pub fn all() -> Vec<Specimen> {
    let mut list = List(Vec::new());
    let l = &mut list;
    basics(l);
    forms(l);
    overlays(l);
    conversation(l);
    list.0
}

fn basics(l: &mut List) {
    let code = || {
        let diff = "@@ -1,2 +1,2 @@\n-    queue.push(r);\n+    queue.push(r)?;";
        let diff = if LONG.with(Cell::get) {
            format!("+{}", t("a"))
        } else {
            diff.into()
        };
        Code::new("code", t("src/queue.rs"), diff).diff()
    };
    l.add("code", "normal", move |_, _| {
        column(Gap::Medium)
            .child(code())
            .child(line(Gap::Small).child(Badge::new(t("M")).tone(Tone::Warn)))
    });

    l.add("text", "normal", |_, _| {
        column(Gap::Small)
            .child(Text::title(t("Title: the reminder queue")))
            .child(Text::heading(t("Heading: decisions")))
            .child(Text::reading(t("Reading: the queue sends each reminder once, and it keeps what it could not send.")))
            .child(Text::ui(t("UI: 3 conversations")))
            .child(Text::ui(t("UI, quiet")).quiet())
            .child(Text::meta(t("Meta: 2 minutes ago")))
            .child(Text::mono(t("mono: Il1 O0 git switch -c redesign")))
            .child(Text::ui(t("One line that ends when there is no more room for it in the column, so the rest of this sentence does not show here")).one_line())
            .child(Text::mono(t("~/projects/lumen/a/long/path/that/keeps/its/end/crates/agentsi-ui/src/kit/text.rs")).path())
    });

    let buttons = |_: &mut Window, _: &mut App| {
        line(Gap::Small)
            .child(Button::primary("b1", t("Merge")).on_press(nothing))
            .child(
                Button::secondary("b2", t("Open"))
                    .with_icon(Icon::Open)
                    .on_press(nothing),
            )
            .child(Button::quiet("b3", t("Archive")).on_press(nothing))
            .child(Button::danger("b4", t("Delete")).on_press(nothing))
            .child(
                Button::secondary("b5", t("Small"))
                    .small()
                    .on_press(nothing),
            )
            .child(Button::icon("b6", Icon::Settings, "Settings").on_press(nothing))
    };
    l.add("button", "normal", buttons);
    for (state, preview) in [
        ("hover", Preview::Hover),
        ("pressed", Preview::Press),
        ("focus", Preview::Focus),
    ] {
        l.add("button", state, move |_, _| {
            let show = |b: Button| previewed(preview, b.on_press(nothing));
            line(Gap::Small)
                .child(show(Button::primary("b1", t("Merge"))))
                .child(show(
                    Button::secondary("b2", t("Open")).with_icon(Icon::Open),
                ))
                .child(show(Button::quiet("b3", t("Archive"))))
                .child(show(Button::danger("b4", t("Delete"))))
                .child(show(Button::secondary("b5", t("Small")).small()))
                .child(show(Button::icon("b6", Icon::Settings, "Settings")))
        })
        .room = if state == "focus" { 40. } else { 0. };
    }
    l.add("button", "disabled", |_, _| {
        line(Gap::Small)
            .child(Button::primary("b1", t("Merge")).disabled(true))
            .child(
                Button::secondary("b2", t("Open"))
                    .with_icon(Icon::Open)
                    .disabled(true),
            )
            .child(Button::quiet("b3", t("Archive")).disabled(true))
            .child(Button::danger("b4", t("Delete")).disabled(true))
    });
    l.add("button", "loading", |_, _| {
        line(Gap::Small)
            .child(Button::primary("b1", t("Merge")).loading(true))
            .child(Button::secondary("b2", t("Open")).loading(true))
    });

    let row = || {
        Row::new("r", t("Move the launch to March"))
            .icon(Icon::Message)
            .note("2 min")
            .on_open(nothing)
    };
    l.add("row", "normal", move |_, _| {
        Rows::new("rows", "Conversations")
            .row(row())
            .row(
                Row::new("r2", t("S001 Reminder queue"))
                    .status(Work::NeedsYou)
                    .detail(t("Ready to review, 3 files"))
                    .on_open(nothing),
            )
            .row(
                Row::new("r3", t("claude"))
                    .status(Work::Running)
                    .on_open(nothing),
            )
    });
    l.touched("row", move |_, _| row());
    l.add("row", "disabled", move |_, _| row().disabled(true));
    l.add("row", "selected", move |_, _| row().selected(true));
    l.add("row", "loading", move |_, _| row().loading(true));
    l.add("row", "tree", move |_, _| {
        Rows::new("tree", "Projects")
            .row(Row::heading("h", t("Projects")).note("2"))
            .row(
                Row::new("lumen", t("Lumen"))
                    .status(Work::NeedsYou)
                    .detail(t("Ana needs an answer"))
                    .branch(true, nothing)
                    .action(Icon::Add, "New chat", nothing)
                    .on_menu(|_, _, _| {})
                    .on_open(nothing),
            )
            .row(row().depth(2).on_menu(|_, _, _| {}).selected(true))
            .row(
                Row::new("t", t("claude"))
                    .depth(2)
                    .icon(Icon::Terminal)
                    .stale(true)
                    .on_open(nothing),
            )
            .row(
                Row::new("orchard", t("Orchard"))
                    .branch(false, nothing)
                    .on_open(nothing),
            )
    });

    l.add("status", "normal", |_, _| {
        column(Gap::Medium)
            .child(line(Gap::Large).children(Work::ALL.map(Status::mark)))
            .child(line(Gap::Large).children(Work::ALL.map(Status::word)))
            .child(line(Gap::Small).children(Work::ALL.map(Status::tag)))
            .child(Status::word(Work::Running).text(t("Waiting for CI")))
    });

    l.add("header", "normal", |_, _| {
        Header::new(t("Lumen"))
            .meta(t("main, 3 files changed"))
            .status(Work::Running)
            .action(Button::icon("more", Icon::More, "More"))
            .action(Button::primary("ask", "Ask all").small())
    });

    l.add("notice", "empty", |_, _| {
        Notice::empty(
            "n",
            t("No ticket is open."),
            Button::primary("new", "New ticket").on_press(nothing),
        )
    });
    l.add("notice", "loading", |_, _| {
        column(Gap::Small)
            .child(Notice::loading("n", t("Loading the tickets")))
            .child(Notice::loading("n2", t("Loading the tickets")).inline())
    });
    let failed = || {
        Notice::error(
            "n",
            t("The tickets did not load"),
            t("GitHub does not answer. The network can be off."),
            nothing,
        )
    };
    l.add("notice", "error", move |_, _| {
        column(Gap::Small)
            .child(failed().or(Button::quiet("set", "Open the settings").on_press(nothing)))
            .child(
                Notice::error(
                    "n3",
                    t("The branch did not load"),
                    t("Git stopped."),
                    nothing,
                )
                .inline(),
            )
    });
    l.add("notice", "focus", move |_, _| {
        previewed(Preview::Focus, failed())
    });

    let section = || {
        Section::new(t("Health"))
            .count(3)
            .action(
                Button::secondary("again", "Check again")
                    .small()
                    .on_press(nothing),
            )
            .fact("Model", t("Opus"))
            .path(
                "Folder",
                t("~/projects/lumen/a/long/path/that/keeps/its/end/crates/agentsi-ui/src/kit"),
            )
            .status("Database", Work::Done, t("Open, 12 MB"))
            .status("Codex", Work::Failed, t("Not signed in"))
    };
    l.add("section", "normal", move |_, _| section());
    l.add("section", "focus", move |_, _| {
        previewed(Preview::Focus, section())
    });
}

fn forms(l: &mut List) {
    l.add("field", "normal", |window, cx| {
        let name = text_line("name", "Lumen", window, cx);
        let about = text_area("about", "A reminder app for small teams.", window, cx);
        column(Gap::Medium)
            .child(Field::line("f1", t("Name"), &name).hint(t("3 to 40 letters.")))
            .child(Field::area("f2", t("Purpose"), &about))
    });
    l.add("field", "empty", |window, cx| {
        let name = text_line("name", "", window, cx);
        Field::line("f", t("Name"), &name)
    });
    l.add("field", "focus", |window, cx| {
        let name = text_line("name", "Lumen", window, cx);
        previewed(Preview::Focus, Field::line("f", t("Name"), &name))
    });
    l.add("field", "disabled", |window, cx| {
        let name = text_line("name", "Lumen", window, cx);
        Field::line("f", t("Name"), &name).disabled(true)
    });
    l.add("field", "loading", |window, cx| {
        let name = text_line("name", "Lumen", window, cx);
        Field::line("f", t("Name"), &name).loading(true)
    });
    l.add("field", "read only", |window, cx| {
        let name = text_line("name", "Lumen", window, cx);
        Field::line("f", t("Name"), &name).read_only(true)
    });
    l.add("field", "error", |window, cx| {
        let name = text_line("name", "Lu", window, cx);
        Field::line("f", t("Name"), &name).error(Some(t("Use 3 to 40 letters.")))
    });

    let theme = |chosen| {
        let options = [t("Light"), t("Dark"), t("System")];
        Choice::one_of("theme", t("Theme"), options, chosen, |_, _, _| {})
    };
    let check = |on| Choice::check("check", t("Run the tests first"), on, |_, _, _| {});
    let switch = |on| Choice::switch("switch", t("Watch CI"), on, |_, _, _| {});
    l.add("choice", "normal", move |_, _| {
        column(Gap::Medium)
            .child(theme(9).hint(t("System follows your desktop.")))
            .child(check(false))
            .child(switch(false))
    });
    for (state, preview) in [
        ("hover", Preview::Hover),
        ("pressed", Preview::Press),
        ("focus", Preview::Focus),
    ] {
        l.add("choice", state, move |_, _| {
            column(Gap::Medium)
                .child(previewed(preview, theme(1)))
                .child(previewed(preview, check(false)))
                .child(previewed(preview, switch(true)))
        });
    }
    l.add("choice", "disabled", move |_, _| {
        column(Gap::Medium)
            .child(theme(1).disabled(true))
            .child(check(true).disabled(true))
            .child(switch(true).disabled(true))
    });
    l.add("choice", "selected", move |_, _| {
        column(Gap::Medium)
            .child(theme(1))
            .child(check(true))
            .child(switch(true))
    });
    l.add("choice", "error", move |_, _| {
        switch(false).error(Some(t("CI did not answer. The switch is still off.")))
    });

    let select = |chosen| {
        let options = [t("Opus"), t("Sonnet"), t("Haiku")];
        Select::new("model", t("Model"), options, chosen).on_choose(|_, _, _| {})
    };
    l.add("select", "normal", move |_, _| select(Some(0)));
    l.add("select", "empty", move |_, _| select(None));
    l.add("select", "hover", move |_, _| {
        previewed(Preview::Hover, select(Some(0)))
    });
    l.add("select", "focus", move |_, _| {
        previewed(Preview::Focus, select(Some(0)))
    });
    l.add("select", "disabled", move |_, _| {
        select(Some(0)).disabled(true)
    });
    l.add("select", "loading", move |_, _| select(Some(0)).loading());
    l.add("select", "error", move |_, _| {
        select(None).error(t("The models did not load: no network."), nothing)
    });
    l.add("select", "open", move |_, _| select(Some(1)).start_open())
        .room = 130.;
    l.add("select", "search", move |_, _| {
        select(Some(1)).searchable().start_open()
    })
    .room = 170.;

    let tabs = |chosen| {
        Tabs::new("tabs", "Open", chosen, |_, _, _| {})
            .tab(Tab::new("t1", t("Lumen")).on_close(nothing))
            .tab(Tab::new("t2", t("S001 Reminder queue")).on_close(nothing))
            .tab(Tab::new("t3", t("claude")))
    };
    l.add("tab", "normal", move |_, _| tabs(9));
    l.touched("tab", move |_, _| tabs(1));
    l.add("tab", "disabled", |_, _| {
        Tabs::new("tabs", "Open", 0, |_, _, _| {})
            .tab(Tab::new("t1", t("Lumen")))
            .tab(Tab::new("t2", t("Agents")).disabled(true))
    });
    l.add("tab", "selected", move |_, _| tabs(0));
    l.add("tab", "needs you", |_, _| {
        Tabs::new("tabs", "Open", 0, |_, _, _| {})
            .tab(Tab::new("t1", t("Lumen")))
            .tab(
                Tab::new("t2", t("claude"))
                    .needs_you(true)
                    .on_close(nothing),
            )
    });
}

/// A page in an area that is lower than its content, beside or below the list of the places.
fn place(width: Option<f32>, focus: bool) -> AnyElement {
    let names = ["You", "Appearance", "Voice"];
    let list = Rows::new("places", "Places")
        .rows(names.map(|n| Row::new(n, t(n)).selected(n == "Voice").on_open(nothing)));
    let one = Select::new("place", "Place", names.map(t), Some(2)).on_choose(|_, _, _| {});
    let button = |id: &'static str| Button::secondary(id, t("Play")).on_press(nothing);
    let first = button("p1");
    let page = Page::new("voice")
        .child(Text::title(t("Voice")))
        .child(form().child(if focus {
            previewed(Preview::Focus, first).into_any_element()
        } else {
            first.into_any_element()
        }))
        .child(form().children(["p2", "p3", "p4", "p5", "p6"].map(button)));
    div()
        .h(px(280.))
        .when_some(width, |el, w| el.max_w(px(w)))
        .child(Sides::new(
            "sides",
            div().w(px(180.)).flex_none().child(list),
            one,
            page,
        ))
        .into_any_element()
}

fn overlays(l: &mut List) {
    l.add("progress", "normal", |_, _| {
        Progress::new(t("Parakeet"), 120, 310, t("120 MB of 310 MB"))
    });
    l.add("progress", "empty", |_, _| {
        Progress::new(t("Parakeet"), 0, 0, t("Waits for the first part"))
    });
    l.add("progress", "full", |_, _| {
        Progress::new(t("Characters"), 30_000, 30_000, t("30,000 of 30,000")).limit()
    });
    l.add("page", "normal", |_, _| place(None, false));
    l.add("page", "focus", |_, _| place(None, true));
    l.add("page", "narrow", |_, _| place(Some(400.), false));

    let menu = || {
        Menu::new("menu", t("Actions"))
            .item(
                MenuItem::new(t("Rename"), nothing)
                    .icon(Icon::Edit)
                    .keys("F2"),
            )
            .item(MenuItem::new(t("Open in a terminal"), nothing).icon(Icon::Terminal))
            .item(MenuItem::new(t("Merge"), nothing).disabled(true))
            .item(
                MenuItem::new(t("Delete"), nothing)
                    .icon(Icon::Trash)
                    .danger()
                    .group(),
            )
    };
    l.add("overlay", "normal", move |_, _| {
        line(Gap::Small)
            .child(menu())
            .child(Menu::more("more", "Actions of Lumen"))
            .child(Popover::new("why", t("Why"), |_, _, _| Text::ui("Because")))
    });
    l.touched("overlay", move |_, _| menu());
    l.add("overlay", "menu", move |_, _| menu().start_open())
        .room = 170.;
    l.add("overlay", "popover", |_, _| {
        Popover::new("cost", t("Cost"), |_, _, _| {
            column(Gap::Small)
                .child(Text::heading(t("This month")))
                .child(Text::ui(t("12 meetings and 40 stories used 18 dollars.")).quiet())
        })
        .start_open()
    })
    .room = 130.;
    l.add("overlay", "tip", |_, _| {
        previewed(
            Preview::Focus,
            Button::icon("tip", Icon::Add, "New terminal")
                .keys("Ctrl+Shift+N")
                .on_press(nothing),
        )
    })
    .room = 40.;
    l.add("overlay", "dialog", |_, _| {
        Dialog::new("d", t("Merge S001 into main?"), true)
            .text(t(
                "The branch has 3 commits and 4 green checks. You can revert it later.",
            ))
            .action(Button::secondary("no", "Cancel").on_press(nothing))
            .action(Button::primary("yes", "Merge").on_press(nothing))
    })
    .scene = true;

    let palette =
        |id: &'static str, value: &'static str, found: bool, window: &mut Window, cx: &mut App| {
            let query = text_line(id, value, window, cx);
            let found = found.then(|| {
                [
                    Found::new(t("Move the launch to March"), t("Lumen"), nothing)
                        .group("Chats")
                        .detail(t("the retry of the queue must come first"))
                        .icon(Icon::Message),
                    Found::new(t("S001 Reminder queue"), t("Lumen"), nothing)
                        .group("Stories")
                        .icon(Icon::Book),
                    Found::new(t("New terminal"), "", nothing)
                        .group("Commands")
                        .keys("Ctrl+Shift+N"),
                ]
            });
            Palette::new("palette", &query, found.into_iter().flatten(), nothing)
        };
    l.add("palette", "normal", move |window, cx| {
        palette("q", "re", true, window, cx)
    });
    l.add("palette", "loading", move |window, cx| {
        palette("q", "re", true, window, cx)
            .note(t("The files did not load: the folder was not found."))
            .loading(true)
    });
    l.add("palette", "empty", move |window, cx| {
        palette("q", "zebra", false, window, cx)
    });

    let toasts = |error: bool| {
        move |window: &mut Window, cx: &mut App| {
            window.use_keyed_state("toasts", cx, |_, cx| {
                let mut toasts = Toasts::default();
                if error {
                    let why = t("Git found a conflict in 2 files.");
                    let toast = Toast::error(t("S001 did not merge"), why);
                    toasts.show(toast.action("Open", nothing), cx);
                } else {
                    toasts.show(Toast::info(t("The backup is ready.")), cx);
                }
                toasts
            })
        }
    };
    for (state, error, room) in [("normal", false, 90.), ("error", true, 150.)] {
        let toasts = toasts(error);
        l.add("toast", state, move |window, cx| toasts(window, cx))
            .room = room;
    }
    let shown = toasts(true);
    l.add("toast", "focus", move |window, cx| {
        previewed(Preview::Focus, shown(window, cx))
    })
    .room = 150.;
}

const REPLY: &str = "The queue sends each reminder **once**. Two things are open:\n\n\
    1. What happens after `3` failed tries.\n2. Who sees the list.\n\n\
    ```rust\nfn send(reminder: &Reminder) -> Result<()> {\n    queue.push(reminder)\n}\n```\n";

fn conversation(l: &mut List) {
    let reply = |state| Message::reply("m2", t("PM"), REPLY, state).time("10:42");
    l.add("message", "normal", move |_, _| {
        column(Gap::Large)
            .child(Message::owner("m1", t("What is next?")).time("10:41"))
            .child(
                reply(Reply::Complete)
                    .child(ToolLine::new("s1", t("Read 3 files"), Work::Done).note("2 s")),
            )
    });
    let short = |state| Message::reply("m", t("PM"), t("The queue sends each"), state);
    l.add("message", "streaming", move |_, _| short(Reply::Streaming));
    l.add("message", "stopped", move |_, _| {
        short(Reply::Stopped).on_retry(nothing)
    });
    l.add("message", "error", move |_, _| {
        short(Reply::Failed(t("Claude Code closed."))).on_retry(nothing)
    });
    l.add("message", "focus", move |_, _| {
        previewed(Preview::Focus, short(Reply::Complete))
    })
    .room = 40.;

    let composer = |value: &'static str, now: Composing, window: &mut Window, cx: &mut App| {
        let text = text_area("text", value, window, cx);
        Composer::new("composer", &text, now, |_, _, _| {})
            .on_stop(nothing)
            .child(
                Button::quiet("model", "Opus, high")
                    .small()
                    .on_press(nothing),
            )
    };
    let ask = "Which reminders did we lose last week?";
    l.add("composer", "normal", move |window, cx| {
        composer(ask, Composing::Ready, window, cx)
    });
    l.add("composer", "empty", move |window, cx| {
        composer("", Composing::Ready, window, cx)
    });
    l.add("composer", "focus", move |window, cx| {
        previewed(Preview::Focus, composer("", Composing::Ready, window, cx))
    });
    l.add("composer", "loading", move |window, cx| {
        composer(ask, Composing::Sending, window, cx)
    });
    l.add("composer", "running", move |window, cx| {
        composer("", Composing::Running, window, cx)
    });
    l.add("composer", "blocked", move |window, cx| {
        let why = t("Claude Code is not signed in.");
        composer(ask, Composing::Blocked(why), window, cx)
    });
    l.add("composer", "error", move |window, cx| {
        composer(
            ask,
            Composing::Failed(t("Not sent: the core stopped.")),
            window,
            cx,
        )
    });

    l.add("composer", "list", move |window, cx| {
        let row = |id: &'static str, name: &str| Row::new(id, t(name)).icon(Icon::File);
        let rows = vec![
            row("a", "queue.ts").note(t("src")),
            row("b", "queue.test.ts"),
        ];
        let list = Suggestions::new(rows, 0, |_, _, _| {}, |_, _, _| {}, nothing);
        let text = text_area("text", "Look at @qu", window, cx);
        // The list is over the composer, so it needs room there.
        div().pt(px(160.)).child(
            Composer::new("composer", &text, Composing::Ready, |_, _, _| {})
                .suggest(Some(list))
                .attached([Chip::new("c", Icon::Ticket, t("C014"))
                    .on_remove(nothing)
                    .into_any_element()]),
        )
    });

    let ask = |now| {
        PermissionBlock::new(
            "p",
            t("Run a command in the work copy"),
            t("Command"),
            t("cargo test -p core"),
            now,
            |_, _, _| {},
        )
        .warnings([t("The files of the tests can change later.")])
        .quote(t("Dev"), t("I want to see the failure."))
        .in_chat(t("Each run of exactly this command."))
        .note(t("2 files with open changes are not in the work copy."))
    };
    l.add("permission", "normal", move |_, _| ask(Asked::Waiting));
    l.add("permission", "diff", |_, _| {
        PermissionBlock::new(
            "p",
            t("Change src/queue.ts"),
            t("Change"),
            t("@@ -1 +1 @@\n-send(job)\n+retry(job)"),
            Asked::Waiting,
            |_, _, _| {},
        )
        .diff()
    });
    l.add("permission", "sending", move |_, _| {
        ask(Asked::Answering(Answer::Allow))
    });
    l.add("permission", "allowed", move |_, _| {
        ask(Asked::Answered(Answer::AllowInChat))
    });
    l.add("permission", "ended", move |_, _| {
        ask(Asked::Ended(t("The run ended, and nothing was done.")))
    });
    l.add("permission", "error", move |_, _| {
        ask(Asked::Failed(t("It has an answer already.")))
    });
    l.add("chip", "normal", |_, _| {
        line(Gap::Small)
            .child(Chip::new("a", Icon::File, t("src/queue.ts")).on_remove(nothing))
            .child(Chip::new("b", Icon::Ticket, t("C014")))
    });
    l.add("transcript", "normal", |_, _| {
        let place = Place::new(nothing);
        place.splice(0..0, 2);
        div()
            .h(px(200.))
            .child(Transcript::new("t", "Messages", &place, |i, _, _| {
                Message::owner(("m", i), t("What is next?")).into_any_element()
            }))
    });

    let tool = || {
        ToolLine::new("tool", t("Ran the tests"), Work::Done)
            .note("12 s")
            .output(t("test result: ok. 214 passed; 0 failed"))
    };
    l.add("tool line", "normal", move |_, _| {
        column(Gap::Tight)
            .child(ToolLine::new("a", t("Read 3 files"), Work::Done).note("2 s"))
            .child(tool())
    });
    l.touched("tool line", move |_, _| tool());
    l.add("tool line", "running", |_, _| {
        ToolLine::new("tool", t("Runs the tests"), Work::Running).note("4 s")
    });
    l.add("tool line", "open", move |_, _| tool().start_open());
    l.add("tool line", "error", |_, _| {
        ToolLine::new("tool", t("Ran the tests"), Work::Failed)
            .note("12 s")
            .error(t("2 tests failed: queue::retry, queue::order"))
            .output(t("thread 'queue::retry' panicked"))
    });

    let decision = |now| {
        DecisionBlock::new("d", t("Move the launch to March"), now, |_, _, _| {})
            .from(t("PM"))
            .reason(t("The queue needs two more weeks of tests."))
            .on_undo(nothing)
    };
    l.add("decision", "normal", move |_, _| {
        column(Gap::Large).child(decision(Decision::Pending)).child(
            DecisionBlock::new(
                "p",
                t("Fix the lost reminders"),
                Decision::Pending,
                |_, _, _| {},
            )
            .priority(1),
        )
    });
    l.touched("decision", move |_, _| decision(Decision::Pending));
    l.add("decision", "loading", move |_, _| {
        decision(Decision::Saving(Verdict::Approve))
    });
    l.add("decision", "approved", move |_, _| {
        decision(Decision::Approved)
    });
    l.add("decision", "rejected", move |_, _| {
        decision(Decision::Rejected)
    });
    l.add("decision", "out of date", move |_, _| {
        decision(Decision::Stale)
    });
    l.add("decision", "error", move |_, _| {
        decision(Decision::Failed(
            Verdict::Approve,
            t("The core did not answer."),
        ))
    });

    let ticket = || {
        let object = Object::Ticket {
            status: Work::NeedsYou,
            text: t("Reminders with no date stay in the queue."),
        };
        ObjectBlock::new("o", t("T-12 Lost reminders"), object).on_open(nothing)
    };
    l.add("object", "normal", move |_, _| {
        let cells = |a: &str, b: &str, c: &str| vec![t(a), t(b), t(c)];
        let table = Object::Table {
            columns: cells("Role", "Runs", "Approved"),
            rows: vec![cells("PM", "12", "80 %"), cells("QA", "7", "64 %")],
        };
        let diff = "@@ -1,3 +1,4 @@\n fn send() {\n-    queue.push(r);\n+    queue.push(r)?;\n+    log(r);\n }";
        let diff = if LONG.with(Cell::get) { format!("+{}", t("a")) } else { diff.into() };
        let chart = [("Monday", 4.), ("Tuesday", 9.), ("Wednesday", 0.)];
        column(Gap::Large)
            .child(ObjectBlock::new("o1", t("Roles this month"), table).on_open(nothing))
            .child(
                ObjectBlock::new("o2", t("src/queue.rs"), Object::Diff(diff.into()))
                    .note("+2 -1")
                    .on_open(nothing),
            )
            .child(ticket())
            .child(ObjectBlock::new(
                "o3",
                t("S001 Reminder queue"),
                Object::Story { status: Work::Done, text: t("4 checks passed.") },
            ))
            .child(ObjectBlock::new(
                "o4",
                t("Lost reminders by day"),
                Object::Chart(chart.map(|(n, v)| (t(n), v)).into()),
            ))
    });
    l.touched("object", move |_, _| ticket());
    l.add("object", "parts", |_, _| {
        ObjectBlock::new(
            "o",
            t("Fix the retry"),
            Object::Parts(vec![
                (Work::Done, t("Write a failing test")),
                (Work::Running, t("Add the wait")),
            ]),
        )
        .copies("Fix the retry")
        .child(
            Button::secondary("x", t("Change it"))
                .small()
                .on_press(nothing),
        )
    });
    l.add("object", "loading", |_, _| {
        ObjectBlock::new("o", t("T-12"), Object::Loading)
    });
    l.add("object", "error", |_, _| {
        ObjectBlock::new(
            "o",
            t("T-12"),
            Object::failed(t("GitHub does not answer."), nothing),
        )
    });
}
