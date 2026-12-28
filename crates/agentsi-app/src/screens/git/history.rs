//! The History tab: the commit list, and for the selected commit its files at the left and
//! the diff of one file at the right, in the diff view of Changes.

use super::{DiffPane, DiffView, GitScreen, day, from_top, letter_tone, patch_view, press, short};
use crate::columns::{self, ScreenColumn};
use crate::screens::detail::{self, Fetch};
use agentsi_proto::git_api::{GitShow, GitShowFile, GitShowParams, GitShowResult};
use agentsi_ui::kit::{self, Gap, Text, layout};
use gpui_kit::component::diff::DiffState;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

#[derive(Default)]
pub(super) struct History {
    /// The id of the selected commit.
    commit: Option<String>,
    /// Its repo, when it is not the one of the list.
    repo: Option<String>,
    show: Option<Fetch<GitShowResult>>,
    /// The selected file of the commit.
    pub(super) file: usize,
    pub(super) view: Option<DiffView>,
    diff: Option<Entity<DiffState>>,
    patch: SharedString,
}

/// The part of a commit patch that belongs to one file: from its `diff --git` line to the
/// next one. `None` when the patch has no such part, for example past the cut.
pub fn file_patch(patch: &str, file: &GitShowFile) -> Option<String> {
    let head = format!(
        "diff --git a/{} b/{}",
        file.orig_path.as_deref().unwrap_or(&file.path),
        file.path
    );
    let start = patch
        .match_indices("diff --git ")
        .map(|(i, _)| i)
        .filter(|&i| i == 0 || patch.as_bytes()[i - 1] == b'\n')
        .find(|&i| patch[i..].lines().next() == Some(head.as_str()))?;
    let rest = &patch[start + 1..];
    let end = rest
        .find("\ndiff --git ")
        .map_or(patch.len(), |i| start + 1 + i + 1);
    Some(patch[start..end].to_string())
}

/// The command that shows the whole diff of a file in a commit. It works in any folder.
fn whole_commit(repo: &str, id: &str, path: &str) -> String {
    let repo = crate::format::shell_word(repo);
    format!("git -C {repo} show {} -- {}", short(id), from_top(path))
}

impl GitScreen {
    /// Reads the files and the patch of a commit.
    pub fn select_commit(&mut self, id: String, cx: &mut Context<Self>) {
        self.select_commit_of(None, id, cx);
    }

    /// Reads a commit of a repo of the project. With no repo, it is the one of the list.
    pub(super) fn select_commit_of(
        &mut self,
        repo: Option<String>,
        id: String,
        cx: &mut Context<Self>,
    ) {
        if self.history.commit.as_deref() == Some(id.as_str()) {
            return;
        }
        self.history.repo = repo.clone();
        self.history.commit = Some(id.clone());
        self.history.show = Some(Fetch::default());
        self.history.view = None;
        self.history.file = 0;
        let call = self.core.read(cx).link.call::<GitShow>(&GitShowParams {
            product: self.product.clone(),
            repo,
            commit: id.clone(),
        });
        cx.spawn(async move |this, cx| {
            let result = call.await.map_err(|e| e.to_string());
            let _ = this.update(cx, |this, cx| this.show_loaded(&id, result, cx));
        })
        .detach();
        cx.notify();
    }

    /// The answer of `git.show`. It counts only while the commit is still the selected one.
    pub fn show_loaded(
        &mut self,
        id: &str,
        result: Result<GitShowResult, String>,
        cx: &mut Context<Self>,
    ) {
        if self.history.commit.as_deref() != Some(id) {
            return;
        }
        let mut show = Fetch::default();
        show.settle(result);
        self.history.show = Some(show);
        self.select_commit_file(0, cx);
    }

    pub fn select_commit_file(&mut self, i: usize, cx: &mut Context<Self>) {
        self.history.file = i;
        let Some(show) = self.history.show.as_ref().and_then(Fetch::value) else {
            self.history.view = None;
            cx.notify();
            return;
        };
        let patch = show
            .files
            .get(i)
            .map(|f| (file_patch(&show.patch, f), show.truncated));
        self.history.patch = SharedString::default();
        self.history.view = patch.map(|(patch, truncated)| match patch {
            Some(patch) => {
                self.history.patch = patch.clone().into();
                patch_view(&patch, truncated, &mut self.history.diff, cx)
            }
            None if truncated => {
                DiffView::Message("This file is past the 512 KiB that show here.".into())
            }
            None => DiffView::Message("This file has no text change to show.".into()),
        });
        cx.notify();
    }

    fn commit_list(&self, cx: &mut Context<Self>) -> Div {
        let again = press(cx, |this: &mut Self, _, cx| this.reload(cx));
        let Some(commits) = self.log.value() else {
            return layout::rest().child(detail::not_loaded(&self.log, "the history", again));
        };
        if commits.is_empty() {
            let refresh = kit::Button::secondary("git-history-refresh", "Refresh").on_press(again);
            return layout::rest().child(detail::empty("No commit yet.", refresh));
        }
        let rows = commits.iter().enumerate().map(|(i, c)| {
            let id = c.id.clone();
            kit::Row::new(("git-commit-row", i), c.subject.clone())
                .detail(format!("{} · {} · {}", short(&c.id), c.author, day(c.time)))
                .selected(self.history.commit.as_deref() == Some(c.id.as_str()))
                .on_open(press(cx, move |this, _, cx| {
                    this.select_commit(id.clone(), cx)
                }))
        });
        layout::rest()
            .debug_selector(|| "git-history".into())
            .child(
                kit::Rows::new("git-history", "Commits")
                    .scrolls()
                    .rows(rows),
            )
    }

    /// Reads the selected commit again, after a failed read.
    fn retry_commit(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.history.commit.take() {
            self.select_commit_of(self.history.repo.clone(), id, cx);
        }
    }

    fn commit_files(&self, cx: &mut Context<Self>) -> Option<Div> {
        let fetch = self.history.show.as_ref()?;
        let again = press(cx, |this: &mut Self, _, cx| this.retry_commit(cx));
        let Some(show) = fetch.value() else {
            return Some(layout::rest().child(detail::not_loaded(fetch, "the commit", again)));
        };
        if show.files.is_empty() {
            return Some(layout::rest().child(
                layout::panel(Gap::Small).child(Text::ui("This commit changes no file.").quiet()),
            ));
        }
        let rows = show.files.iter().enumerate().map(|(i, f)| {
            let row = kit::Row::new(("git-commit-file", i), f.path.clone())
                .selected(self.history.file == i)
                .badge(f.letter.clone(), letter_tone(&f.letter))
                .on_open(press(cx, move |this: &mut Self, _, cx| {
                    this.select_commit_file(i, cx)
                }));
            match &f.orig_path {
                Some(o) => row.detail(format!("from {o}")),
                None => row,
            }
        });
        Some(
            layout::rest()
                .debug_selector(|| "git-commit-files".into())
                .child(
                    layout::edge().h_full().child(
                        kit::Rows::new("git-commit-files", "Files of the commit")
                            .scrolls()
                            .rows(rows),
                    ),
                ),
        )
    }

    fn commit_diff(&self, cx: &mut Context<Self>) -> Div {
        let show = self.history.show.as_ref().and_then(Fetch::value);
        let (Some(show), Some(view)) = (show, &self.history.view) else {
            let text = match self.history.commit {
                None => "Select a commit to see its files and its diff.",
                Some(_) => "No file to show.",
            };
            return layout::rest().child(layout::panel(Gap::Small).child(Text::ui(text).quiet()));
        };
        let path = show
            .files
            .get(self.history.file)
            .map(|f| f.path.clone())
            .unwrap_or_default();
        let pane = DiffPane {
            id: "git-commit-text",
            title: format!("{} · {path}", short(&show.commit.id)),
            view,
            patch: &self.history.patch,
            state: self.history.diff.as_ref(),
            truncated: show.truncated,
            cut: "git-commit-cut",
            whole: whole_commit(&self.folder(), &show.commit.id, &path),
            wrap: !self.room.side_by_side(),
        };
        let again = press(cx, |this: &mut Self, _, cx| {
            this.select_commit_file(this.history.file, cx)
        });
        pane.render(None, again)
            .debug_selector(|| "git-commit-diff".into())
    }

    pub(super) fn history_view(&self, cx: &mut Context<Self>) -> Div {
        let wide = self.room.side_by_side();
        // With no commit, a narrow panel has nothing to put below the list.
        if !wide && self.log.value().is_none_or(Vec::is_empty) {
            return self.commit_list(cx);
        }
        let files = self.commit_files(cx);
        let column = layout::rest()
            .size_full()
            .child(self.commit_list(cx))
            .when_some(files, |el, files| {
                el.child(layout::separator()).child(files)
            });
        let diff = self.commit_diff(cx);
        if !wide {
            return layout::rest()
                .child(column)
                .child(layout::separator())
                .child(diff);
        }
        layout::rest().child(
            columns::on_column_drag(div(), ScreenColumn::GitHistory, cx)
                .size_full()
                .flex()
                .child(columns::screen_column(ScreenColumn::GitHistory, column, cx))
                .child(diff),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::file_patch;
    use agentsi_proto::git_api::GitShowFile;

    fn file(path: &str, orig: Option<&str>) -> GitShowFile {
        GitShowFile {
            path: path.into(),
            orig_path: orig.map(String::from),
            letter: "M".into(),
        }
    }

    #[test]
    fn the_patch_of_one_file_is_cut_out_of_the_commit_patch() {
        let patch = "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-a\n+b\n\
            diff --git a/old b c b/new\nsimilarity index 90%\nrename from old b c\nrename to new\n\
            diff --git a/z.txt b/z.txt\n--- a/z.txt\n+++ b/z.txt\n@@ -1 +1 @@\n-y\n+z\n";
        assert_eq!(
            file_patch(patch, &file("a.txt", None)).unwrap(),
            "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-a\n+b\n"
        );
        assert!(
            file_patch(patch, &file("new", Some("old b c")))
                .unwrap()
                .ends_with("rename to new\n")
        );
        assert!(
            file_patch(patch, &file("z.txt", None))
                .unwrap()
                .ends_with("+z\n")
        );
        assert_eq!(file_patch(patch, &file("missing", None)), None);
    }
}
