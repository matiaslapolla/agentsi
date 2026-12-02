//! The overflow rules of `docs/specs/agentsi-desktop-text-overflow.md`: each test puts long
//! text in one element of a narrow box, and checks that the element stays inside the box.

use agentsi_ui::tokens::grid;
use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render,
    Styled as _, TestAppContext, VisualTestContext, Window, div,
};

/// The width of the box of the spec: 200 px.
pub const NARROW: Pixels = grid(50);

/// A word of 300 chars with no break.
pub fn word() -> String {
    "x".repeat(300)
}

/// A sentence of 300 chars.
pub fn sentence() -> String {
    "a long name ".repeat(25)
}

/// A path of 200 chars.
pub fn path() -> String {
    format!("/home/{}/src/main.rs", "folder/".repeat(26))
}

type Build = Box<dyn Fn(&mut Window, &mut gpui::App) -> AnyElement>;

/// A box of `width` that holds the element of `build`.
pub struct Narrow {
    width: Pixels,
    build: Build,
}

impl Render for Narrow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .debug_selector(|| "narrow".into())
            .w(self.width)
            .flex()
            .flex_col()
            .child((self.build)(window, cx))
    }
}

/// Draws the element of `build` in a box of [`NARROW`].
pub fn draw<E: IntoElement>(
    cx: &mut TestAppContext,
    build: impl Fn(&mut Window, &mut gpui::App) -> E + 'static,
) -> &mut VisualTestContext {
    draw_in(cx, NARROW, build)
}

/// Draws the element of `build` in a box of `width`.
pub fn draw_in<E: IntoElement>(
    cx: &mut TestAppContext,
    width: Pixels,
    build: impl Fn(&mut Window, &mut gpui::App) -> E + 'static,
) -> &mut VisualTestContext {
    cx.update(agentsi_ui::init);
    let (_, cx) = cx.add_window_view(move |_, _| Narrow {
        width,
        build: Box::new(move |w, cx| build(w, cx).into_any_element()),
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx
}

/// Panics when an element of `names` is not drawn, or reaches out of the box.
pub fn assert_inside(cx: &mut VisualTestContext, names: &[&'static str]) {
    let host = cx.debug_bounds("narrow").expect("the box is drawn");
    for name in names {
        let b = cx
            .debug_bounds(name)
            .unwrap_or_else(|| panic!("{name} is drawn"));
        assert!(
            b.left() >= host.left() && b.right() <= host.right(),
            "{name} spans {:?} to {:?}, out of the box {:?} to {:?}",
            b.left(),
            b.right(),
            host.left(),
            host.right()
        );
    }
}

/// The height of the element `name`.
pub fn height(cx: &mut VisualTestContext, name: &'static str) -> Pixels {
    cx.debug_bounds(name)
        .unwrap_or_else(|| panic!("{name} is drawn"))
        .size
        .height
}

/// Panics when `a` and `b` overlap on the x axis: `a` must end before `b` starts.
pub fn assert_before(cx: &mut VisualTestContext, a: &'static str, b: &'static str) {
    let (ba, bb) = (cx.debug_bounds(a).unwrap(), cx.debug_bounds(b).unwrap());
    assert!(
        ba.right() <= bb.left(),
        "{a} ends at {:?}, after {b} starts at {:?}",
        ba.right(),
        bb.left()
    );
}

mod shared {
    use gpui::{InteractiveElement as _, ParentElement as _, Styled as _, TestAppContext, div};

    use super::{assert_inside, draw, height, path, sentence, word};
    use crate::screens::parts::{
        Flash, failed_text, flash_line, mono, mono_path, notice, section, stat,
    };
    use crate::screens::settings::data::pair_row;
    use crate::screens::settings::pair;

    #[gpui::test]
    fn the_shared_texts_wrap_a_long_word_inside_the_box(cx: &mut TestAppContext) {
        let cx = draw(cx, |_, _| {
            div()
                .flex()
                .flex_col()
                .child(section(&word(), Some(3)))
                .child(stat(&word(), word()))
                .child(flash_line(&Flash::Failed(word())))
                .child(
                    div()
                        .debug_selector(|| "failed-long".into())
                        .child(failed_text(word())),
                )
                .child(
                    div()
                        .debug_selector(|| "short".into())
                        .child(failed_text("short")),
                )
                .child(div().h_32().child(notice(word(), Some(word()))))
        });
        assert_inside(
            cx,
            &["section", "stat", "flash-line", "failed-long", "notice"],
        );
        // The word breaks: 300 chars cannot fit in three lines of 200 px.
        assert!(height(cx, "failed-long") > height(cx, "short") * 3.);
    }

    #[gpui::test]
    fn a_mono_id_wraps_in_a_column_and_a_mono_path_keeps_one_line(cx: &mut TestAppContext) {
        let cx = draw(cx, |_, _| {
            div()
                .flex()
                .flex_col()
                .child(mono(word()).debug_selector(|| "mono".into()))
                .child(mono_path(path()).debug_selector(|| "path".into()))
                .child(
                    div()
                        .flex()
                        .child(mono_path(path()).debug_selector(|| "path-in-row".into()))
                        .child(div().flex_none().child("tag")),
                )
        });
        assert_inside(cx, &["mono", "path", "path-in-row"]);
        assert!(height(cx, "mono") > height(cx, "path") * 3.);
    }

    #[gpui::test]
    fn a_settings_pair_keeps_its_label_and_its_value_inside_the_row(cx: &mut TestAppContext) {
        let cx = draw(cx, |_, _| {
            div()
                .flex()
                .flex_col()
                .child(pair(word(), mono(sentence())))
                .child(pair_row(div().child(word()), div().child(path())))
        });
        assert_inside(cx, &["pair-label", "pair-value", "pair-row-left"]);
    }
}

mod sidebar {
    use agentsi_ui::components::ProductRow;
    use gpui::{InteractiveElement as _, ParentElement as _, Styled as _, TestAppContext, div};

    use super::{assert_before, assert_inside, draw, height, path, word};
    use crate::model::HostState;
    use crate::sidebar::{caption, host_header};

    #[gpui::test]
    fn a_long_host_a_long_notice_and_a_long_folder_stay_inside_the_sidebar(
        cx: &mut TestAppContext,
    ) {
        let cx = draw(cx, |_, _| {
            div()
                .flex()
                .flex_col()
                .child(host_header(&HostState::Up, word()))
                .child(
                    div()
                        .debug_selector(|| "notice".into())
                        .child(caption(word())),
                )
                .child(div().debug_selector(|| "short".into()).child(caption("x")))
                .child(ProductRow::new("p", word()).meta_path(path()))
        });
        assert_inside(
            cx,
            &[
                "host-header-name",
                "host-header-word",
                "notice",
                "tree-row:p:meta",
            ],
        );
        assert_before(cx, "host-header-name", "host-header-word");
        assert!(height(cx, "notice") > height(cx, "short") * 3.);
    }
}

mod prompt {
    use agentsi_ui::tokens::control;
    use gpui::TestAppContext;

    use super::{NARROW, sentence, word};
    use crate::prompt::{Choice, Prompt};

    #[gpui::test]
    fn a_long_choice_keeps_one_line_and_a_long_title_wraps_in_a_narrow_window(
        cx: &mut TestAppContext,
    ) {
        cx.update(agentsi_ui::init);
        let (_, cx) = cx.add_window_view(|window, cx| {
            Prompt::pick(
                word(),
                vec![Choice::new(sentence(), "a"), Choice::new(word(), "b")],
                0,
                window,
                cx,
            )
            .with_hint(word())
        });
        cx.simulate_resize(gpui::size(NARROW, control::WINDOW_HEIGHT));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        for name in [
            "prompt-title",
            "prompt-hint",
            "prompt-choice:a",
            "prompt-choice:b",
            "prompt-choice-label",
        ] {
            let b = cx
                .debug_bounds(name)
                .unwrap_or_else(|| panic!("{name} is drawn"));
            assert!(b.right() <= NARROW, "{name} reaches {:?}", b.right());
        }
        let (a, b) = (
            cx.debug_bounds("prompt-choice:a").unwrap(),
            cx.debug_bounds("prompt-choice:b").unwrap(),
        );
        assert_eq!(a.size.height, control::height_md());
        assert!(a.bottom() <= b.top(), "choice a draws over choice b");
        assert!(cx.debug_bounds("prompt-title").unwrap().size.height > control::height_md());
    }

    #[gpui::test]
    fn a_palette_row_keeps_a_long_name_and_a_long_path_on_one_line(cx: &mut TestAppContext) {
        use gpui::{InteractiveElement as _, ParentElement as _, Styled as _, div};
        use gpui_kit::component::IconName;

        use super::{assert_inside, draw, path};
        use crate::palette::label_row;
        let cx = draw(cx, |_, _| {
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex()
                        .debug_selector(|| "name-row".into())
                        .child(label_row(IconName::File, word().into(), false)),
                )
                .child(
                    div()
                        .flex()
                        .debug_selector(|| "path-row".into())
                        .child(label_row(IconName::File, path().into(), true)),
                )
        });
        assert_inside(cx, &["name-row", "path-row", "palette-label"]);
    }
}

mod settings {
    use agentsi_proto::models_api::{RoleVoice, VoicesResult};
    use gpui::{ParentElement as _, Styled as _, TestAppContext, div};

    use super::{assert_inside, draw, sentence, word};
    use crate::hosts::RemoteHost;
    use crate::model::HostState;
    use crate::screens::settings::{host_value, pair, voice_rows};

    #[gpui::test]
    fn a_long_voice_and_a_long_host_stay_inside_their_settings_rows(cx: &mut TestAppContext) {
        let cx = draw(cx, |_, _| {
            let host = RemoteHost {
                name: word(),
                ssh: word(),
                state: HostState::Off(sentence()),
                products: Vec::new(),
                note: Some(word()),
            };
            let voices = VoicesResult {
                source: word(),
                lang: "en".into(),
                default: word(),
                default_note: Some(word()),
                roles: vec![RoleVoice {
                    role: word(),
                    voice: word(),
                    note: Some(word()),
                }],
            };
            div()
                .flex()
                .flex_col()
                .child(pair(host.name.clone(), host_value(&host)))
                .child(voice_rows(&voices))
        });
        assert_inside(
            cx,
            &[
                "pair-label",
                "pair-value",
                "host-ssh",
                "host-note",
                "voice-id",
                "voice-note",
            ],
        );
    }
}

mod desk {
    use gpui::{InteractiveElement as _, ParentElement as _, TestAppContext, div};

    use super::{assert_before, assert_inside, draw, word};
    use crate::screens::desk::product_line;

    #[gpui::test]
    fn a_long_product_name_id_and_status_share_the_desk_header(cx: &mut TestAppContext) {
        let cx = draw(cx, |_, _| {
            div().debug_selector(|| "line".into()).child(product_line(
                &word(),
                &word(),
                Some(&word()),
            ))
        });
        assert_inside(
            cx,
            &[
                "desk-product-name",
                "desk-product-id",
                "desk-product-status",
            ],
        );
        assert_before(cx, "desk-product-name", "desk-product-id");
        assert_before(cx, "desk-product-id", "desk-product-status");
        let name = cx.debug_bounds("desk-product-name").unwrap();
        assert!(
            name.size.width > gpui::Pixels::ZERO,
            "the name keeps a part"
        );
    }
}

mod meeting {
    use agentsi_ui::tokens::size;
    use gpui::TestAppContext;

    use super::{assert_inside, draw, height, sentence, word};
    use crate::screens::meeting::notes_block;

    #[gpui::test]
    fn a_long_question_takes_three_lines_and_a_long_note_wraps(cx: &mut TestAppContext) {
        let cx = draw(cx, |_, _| {
            notes_block(Some(sentence().repeat(4)), vec![word()])
        });
        assert_inside(cx, &["meeting-question", "meeting-note"]);
        // A question of 1,200 chars needs more than ten lines of 200 px. It shows three, and
        // the word of the note shows in full.
        let question = height(cx, "meeting-question");
        assert!(
            question < size::sm() * 6.,
            "the question is {question:?} high"
        );
        assert!(height(cx, "meeting-note") > question * 2.);
    }
}

mod minute {
    use agentsi_proto::desk_api::MinutesDetail;
    use gpui::{ParentElement as _, Styled as _, TestAppContext, div};
    use serde_json::json;

    use super::{assert_before, assert_inside, draw, word};
    use crate::screens::minute::{decisions, roles, usage};

    fn long_minutes() -> MinutesDetail {
        serde_json::from_value(json!({
            "id": "m1", "product": "demo", "scope": null, "question": word(), "status": "valid",
            "created_at": null, "archived": false, "heard": false, "check": null,
            "priorities": [], "disagreements": [],
            "decisions": [{"id": null, "text": word(), "why": word(), "action": null,
                           "status": "pending"}],
            "roles": [{"role": word(), "model": word(), "answer": word(), "concerns": [],
                       "memory_notes": []}],
            "usage": [{"role": word(), "model": word(), "input_tokens": 1, "output_tokens": 2,
                       "cache_read": 3, "cache_write": 4, "cost_usd": 0.5}],
            "usage_totals": {"rows": 1, "input_tokens": 1, "output_tokens": 2,
                             "cache_read": 3, "cache_write": 4, "cost_usd": 0.5}
        }))
        .unwrap()
    }

    #[gpui::test]
    fn a_long_decision_role_and_model_stay_inside_their_cards(cx: &mut TestAppContext) {
        let cx = draw(cx, |_, _| {
            let m = long_minutes();
            div()
                .flex()
                .flex_col()
                .child(decisions(&m))
                .child(roles(&m))
                .child(usage(&m))
        });
        assert_inside(
            cx,
            &[
                "minute-decision",
                "minute-decision-tag",
                "minute-role",
                "minute-role-model",
                "minute-usage-role",
                "minute-usage-model",
            ],
        );
        assert_before(cx, "minute-decision", "minute-decision-tag");
        assert_before(cx, "minute-role", "minute-role-model");
    }
}

mod ticket {
    use gpui::{ParentElement as _, Styled as _, TestAppContext, div};

    use super::{assert_inside, draw, height, word};
    use crate::screens::ticket::field;

    #[gpui::test]
    fn a_long_ticket_field_keeps_one_line_inside_the_box(cx: &mut TestAppContext) {
        let cx = draw(cx, |_, _| {
            div().flex().flex_col().child(field("Assignee", word()))
        });
        assert_inside(cx, &["ticket-field-value"]);
        assert!(height(cx, "ticket-field-value") < agentsi_ui::tokens::size::sm() * 2.);
    }
}

mod memory {
    use agentsi_proto::reflect_api::MemoryEntry;
    use gpui::{ParentElement as _, Styled as _, TestAppContext, div};

    use super::{assert_before, assert_inside, draw, height, word};
    use crate::screens::memory::item_text;

    #[gpui::test]
    fn a_long_memory_item_wraps_its_text_and_shrinks_its_id_and_source(cx: &mut TestAppContext) {
        let cx = draw(cx, |_, _| {
            let item = MemoryEntry {
                id: word(),
                text: word(),
                kind: "lesson".into(),
                helpful: 1,
                harmful: 0,
                source: word(),
                created_at: "2026-12-02T00:00:00Z".into(),
                retired_at: None,
                retired_why: None,
            };
            div().flex().child(item_text(&item))
        });
        assert_inside(cx, &["memory-id", "memory-text", "memory-source"]);
        assert_before(cx, "memory-id", "memory-text");
        assert!(height(cx, "memory-text") > agentsi_ui::tokens::size::base() * 4.);
    }
}

mod roles {
    use gpui::TestAppContext;

    use super::{assert_inside, draw, word};
    use crate::screens::roles_report::table;

    #[gpui::test]
    fn a_long_agent_name_keeps_the_report_columns_inside_the_box(cx: &mut TestAppContext) {
        let cx = draw(cx, |_, _| {
            table(
                ["Agent", "Never helpful", "Unresolved"],
                vec![[word(), word(), "3".to_string()]],
            )
        });
        // The last cell drawn is the right one of the row.
        assert_inside(cx, &["report-cell"]);
    }
}

mod call {
    use gpui::{ParentElement as _, Styled as _, TestAppContext, div};

    use super::{assert_before, assert_inside, draw, height, word};
    use crate::screens::call::{segment_head, segment_text};

    #[gpui::test]
    fn a_long_speaker_and_segment_stay_inside_the_card(cx: &mut TestAppContext) {
        let cx = draw(cx, |_, _| {
            div()
                .flex()
                .flex_col()
                .child(segment_head(&word(), Some("01:02".into()), true))
                .child(segment_text(&word()))
        });
        assert_inside(
            cx,
            &[
                "call-segment-role",
                "call-segment-start",
                "call-segment-text",
            ],
        );
        assert_before(cx, "call-segment-role", "call-segment-start");
        assert!(height(cx, "call-segment-text") > height(cx, "call-segment-role") * 3.);
    }
}

mod setup {
    use gpui::{InteractiveElement as _, ParentElement as _, Styled as _, TestAppContext, div};

    use super::{assert_before, assert_inside, draw, word};
    use crate::screens::setup::{label, model_id};

    #[gpui::test]
    fn a_long_field_label_wraps_and_a_long_agent_id_keeps_its_box(cx: &mut TestAppContext) {
        let cx = draw(cx, |_, _| {
            div()
                .flex()
                .flex_col()
                .child(label(&word(), true, true))
                .child(
                    div()
                        .flex()
                        .child(model_id(&word()))
                        .child(div().debug_selector(|| "input".into()).flex_1().child("x")),
                )
        });
        assert_inside(cx, &["setup-label", "setup-model-id", "input"]);
        assert_before(cx, "setup-model-id", "input");
        assert_before(cx, "setup-model-id-text", "input");
    }
}
