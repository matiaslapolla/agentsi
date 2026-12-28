//! "What's new": what changed in this version, from the entry of the version in `CHANGELOG.md`. The
//! program holds the text. The shell opens it one time after an update, and the palette each time.

use agentsi_ui::kit::{Button, Gap, Scroller, Text, agent_text, layout};
use gpui_kit::component::text::{TextView, TextViewState};
use gpui_kit::*;

use crate::actions::ToggleDetail;
use crate::guide;
use crate::nav::{Nav, ScreenRequest};

/// The version of this program.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const CHANGELOG: &str = include_str!("../../../../CHANGELOG.md");

/// The entry of `version`, without its heading, or `None` when it has none.
pub fn entry(version: &str) -> Option<&'static str> {
    entry_of(CHANGELOG, version)
}

fn entry_of<'a>(changelog: &'a str, version: &str) -> Option<&'a str> {
    let heading = format!("## [{version}]");
    let mut start = None;
    let mut at = 0;
    for line in changelog.split_inclusive('\n') {
        let next = at + line.len();
        if let Some(start) = start {
            // The next version, or the links at the end of the file.
            if line.starts_with("## [") || line.starts_with('[') && line.contains("]: ") {
                return filled(&changelog[start..at]);
            }
        } else if line.starts_with(&heading) {
            start = Some(next);
        }
        at = next;
    }
    filled(&changelog[start?..])
}

fn filled(entry: &str) -> Option<&str> {
    Some(entry.trim()).filter(|e| !e.is_empty())
}

/// The numbers of a version such as `0.3.0`.
fn numbers(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.split('.').map(|p| p.parse().ok());
    let version = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(version)
}

/// True for the first start of `version` after an older one, when it has an entry. Before 0.3.0 no
/// version was saved, so there `updated_data` decides.
pub fn is_new(seen: Option<&str>, updated_data: bool, version: &str) -> bool {
    let updated = match seen {
        Some(seen) => numbers(seen) < numbers(version),
        None => updated_data,
    };
    updated && entry(version).is_some()
}

/// The page "Go back" of the guide is about this version.
fn can_go_back() -> bool {
    guide::GO_BACK.contains(VERSION)
}

pub struct NewsScreen {
    text: Entity<TextViewState>,
    focus: FocusHandle,
}

impl NewsScreen {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let text = entry(VERSION).unwrap_or("This version has no list of changes.");
        NewsScreen {
            text: cx.new(|cx| TextViewState::markdown(text, cx)),
            focus: cx.focus_handle(),
        }
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for NewsScreen {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let back = can_go_back().then(|| {
            Button::quiet("news-go-back", "How to go back")
                .on_press(|_, cx| Nav::open(cx, ScreenRequest::guide_go_back()))
        });
        layout::fill()
            .debug_selector(|| "news".into())
            .track_focus(&self.focus)
            .child(
                layout::band()
                    .child(Text::ui(format!("Version {VERSION}")).strong())
                    .child(layout::spring())
                    .children(back)
                    .child(
                        Button::primary("news-close", "Close").on_press(|window, cx| {
                            window.dispatch_action(Box::new(ToggleDetail), cx)
                        }),
                    ),
            )
            .child(layout::rest().child(Scroller::new(
                "news-text",
                "What's new",
                layout::panel(Gap::Large).child(agent_text(TextView::new(&self.text))),
            )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    const LOG: &str = "# Changelog\n\n## [Unreleased]\n\n## [0.3.0] - 2027-01-02\n\n### Added\n\n\
                       - Chats.\n\n## [0.2.0] - 2026-12-28\n\nThe last one.\n\n[0.2.0]: https://x\n";

    #[test]
    fn the_entry_of_a_version_ends_at_the_next_one_and_at_the_links() {
        assert_eq!(entry_of(LOG, "0.3.0"), Some("### Added\n\n- Chats."));
        assert_eq!(entry_of(LOG, "0.2.0"), Some("The last one."));
        assert_eq!(entry_of(LOG, "0.4.0"), None);
        assert_eq!(entry_of("## [1.0.0]\n\n", "1.0.0"), None, "an empty entry");
        assert!(entry("0.2.0").unwrap().contains("The last version before"));
    }

    #[test]
    fn it_shows_after_an_update_and_not_in_a_new_install() {
        // 0.2.0 has an entry in the file of this repo, and 9.0.0 has none.
        assert!(is_new(Some("0.1.0"), false, "0.2.0"));
        assert!(!is_new(Some("0.2.0"), true, "0.2.0"), "seen already");
        assert!(!is_new(Some("0.10.0"), true, "0.2.0"), "an older program");
        assert!(is_new(None, true, "0.2.0"), "old data and no saved version");
        assert!(!is_new(None, false, "0.2.0"), "a new install");
        assert!(!is_new(Some("0.2.0"), true, "9.0.0"), "no entry");
    }
}
