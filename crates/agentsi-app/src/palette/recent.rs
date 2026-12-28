//! The recent targets of the palette, which the saved layout keeps, and the terminals that closed
//! in this run.

use gpui_kit::{App, Global};

use crate::layout::RecentSave;
use crate::model::ProductRef;
use crate::screens::{ScreenKind, ScreenSpec};

/// The most recent targets that the palette keeps.
pub const RECENT_MAX: usize = 20;
/// The most closed terminals that the app keeps.
pub const CLOSED_MAX: usize = 20;

/// A target that the owner opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Opened {
    Screen(ScreenSpec),
    /// A file of a project, by its path from the folder of the project.
    File(ProductRef, String),
}

impl Opened {
    /// The recent target of a screen. The guide and "Add a project" are no target to go back to, and the
    /// palette lists each chat already.
    pub fn screen(spec: &ScreenSpec) -> Option<Opened> {
        let other = matches!(
            spec.kind,
            ScreenKind::Guide | ScreenKind::AddProject | ScreenKind::Desk
        );
        (!other).then(|| Opened::Screen(spec.clone()))
    }

    /// The id of the project, or `None` for a screen of no project.
    pub fn product(&self) -> Option<&str> {
        match self {
            Opened::Screen(s) => Some(s.product.as_str()).filter(|p| !p.is_empty()),
            Opened::File(p, _) => Some(&p.id),
        }
    }

    /// The text of the palette row, before the name of the project.
    pub fn label(&self) -> String {
        match self {
            Opened::Screen(s) => s.kind.title(s.arg.as_deref()),
            Opened::File(_, path) => path.clone(),
        }
    }

    fn save(&self) -> RecentSave {
        let (kind, target) = match self {
            Opened::Screen(s) => (
                "screen",
                match &s.arg {
                    Some(arg) => format!("{}:{arg}", s.kind.name()),
                    None => s.kind.name().to_string(),
                },
            ),
            Opened::File(_, path) => ("file", path.clone()),
        };
        RecentSave {
            label: self.label(),
            product: self.product().map(String::from),
            kind: kind.into(),
            target,
        }
    }

    fn load(s: &RecentSave) -> Option<Opened> {
        match s.kind.as_str() {
            "file" => Some(Opened::File(
                ProductRef {
                    id: s.product.clone()?,
                },
                s.target.clone(),
            )),
            "screen" => {
                let (name, arg) = match s.target.split_once(':') {
                    Some((name, arg)) => (name, Some(arg.to_string())),
                    None => (s.target.as_str(), None),
                };
                let kind = ScreenKind::parse(name)?;
                let product = s.product.clone().unwrap_or_default();
                if product.is_empty() != kind.of_no_product() {
                    return None;
                }
                Opened::screen(&ScreenSpec { kind, product, arg })
            }
            _ => None,
        }
    }
}

/// The recent targets, newest first.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Recent(pub Vec<Opened>);

impl Recent {
    /// Puts `target` first. An older row of the same target goes, and the list keeps 20.
    pub fn push(&mut self, target: Opened) -> bool {
        if self.0.first() == Some(&target) {
            return false;
        }
        self.0.retain(|t| *t != target);
        self.0.insert(0, target);
        self.0.truncate(RECENT_MAX);
        true
    }

    pub fn save(&self) -> Vec<RecentSave> {
        self.0.iter().map(Opened::save).collect()
    }

    /// The list of the saved layout. A row that does not read is skipped.
    pub fn load(saved: &[RecentSave]) -> Recent {
        let mut r = Recent::default();
        for t in saved.iter().rev().filter_map(Opened::load) {
            r.push(t);
        }
        r
    }
}

/// A terminal that the owner closed. It opens again as a new terminal with the same program in
/// the same folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClosedTerminal {
    pub product: Option<String>,
    pub argv: Vec<String>,
    pub cwd: String,
}

/// The terminals that the owner closed in this run, newest last.
#[derive(Default)]
pub struct Closed(pub Vec<ClosedTerminal>);

impl Global for Closed {}

impl Closed {
    pub fn push(cx: &mut App, terminal: ClosedTerminal) {
        let list = &mut cx.default_global::<Closed>().0;
        list.push(terminal);
        if list.len() > CLOSED_MAX {
            list.remove(0);
        }
    }

    pub fn pop(cx: &mut App) -> Option<ClosedTerminal> {
        cx.default_global::<Closed>().0.pop()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str) -> Opened {
        Opened::File(ProductRef { id: "a".into() }, path.into())
    }

    #[test]
    fn a_target_opened_again_moves_first_and_the_list_keeps_the_newest_20() {
        let mut r = Recent::default();
        for n in 0..25 {
            r.push(file(&format!("f{n}")));
        }
        assert_eq!(r.0.len(), RECENT_MAX);
        assert_eq!(r.0[0], file("f24"));
        assert_eq!(r.0[19], file("f5"));
        assert!(r.push(file("f10")));
        assert_eq!(r.0[0], file("f10"));
        assert_eq!(r.0.iter().filter(|t| **t == file("f10")).count(), 1);
        assert_eq!(r.0.len(), RECENT_MAX);
        assert!(!r.push(file("f10")), "the first row again is no change");
    }

    #[test]
    fn the_list_round_trips_and_a_row_that_this_version_does_not_know_is_skipped() {
        let mut r = Recent::default();
        r.push(Opened::screen(&ScreenSpec::git("a")).unwrap());
        r.push(Opened::screen(&ScreenSpec::ticket("a", "C001")).unwrap());
        r.push(file("src/main.rs"));
        let mut saved = r.save();
        for (kind, target) in [
            ("command", "cargo build"),
            ("folder", "/w"),
            ("screen", "map"),
        ] {
            saved.push(RecentSave {
                label: "x".into(),
                product: Some("a".into()),
                kind: kind.into(),
                target: target.into(),
            });
        }
        assert_eq!(Recent::load(&saved), r);
        assert_eq!(Opened::screen(&ScreenSpec::guide()), None);
    }
}
