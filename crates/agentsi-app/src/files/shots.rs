//! The images of the files screen. See `crate::shots`.

use agentsi_proto::desk_api::ProductInfo;
use agentsi_proto::files_api::{FileEntry, FileGit, FileKind, FilesListResult};
use gpui_kit::{AnyView, App, AppContext as _, Entity, Window};

use super::FileTree;
use crate::model::{CoreState, LinkState, ProductRef};

fn mine() -> ProductRef {
    ProductRef { id: "a".into() }
}

fn entry(name: &str, kind: FileKind, git: Option<FileGit>) -> FileEntry {
    FileEntry {
        name: name.into(),
        kind,
        size: 0,
        modified: None,
        git,
    }
}

fn listing(path: &str, entries: Vec<FileEntry>) -> FilesListResult {
    FilesListResult {
        path: path.into(),
        entries,
        truncated: false,
    }
}

fn tree(
    folder: Option<&str>,
    window: &mut Window,
    cx: &mut App,
) -> (
    Entity<FileTree>,
    Entity<CoreState>,
    std::os::unix::net::UnixStream,
) {
    let (core, other) = crate::shots::core(cx);
    core.update(cx, |s, cx| {
        s.set_products(
            vec![ProductInfo {
                id: "a".into(),
                name: "Lumen".into(),
                path: folder.map(Into::into),
                archived: false,
            }],
            cx,
        );
        s.active = Some(mine());
    });
    let files = cx.new(|cx| FileTree::new(mine(), core.clone(), window, cx));
    files.update(cx, |f, cx| f.set_shown(true, cx));
    (files, core, other)
}

fn full(files: &Entity<FileTree>, cx: &mut App) {
    files.update(cx, |f, cx| {
        let long = "a_very_long_file_name_that_does_not_fit_in_a_narrow_panel_at_all.rs";
        let root = vec![
            entry("docs", FileKind::Folder, Some(FileGit::Changed)),
            entry("src", FileKind::Folder, None),
            entry("target", FileKind::Folder, Some(FileGit::Ignored)),
            entry("Cargo.toml", FileKind::File, Some(FileGit::Changed)),
            entry("README.md", FileKind::File, None),
            entry(long, FileKind::File, Some(FileGit::New)),
            entry("latest", FileKind::Link, None),
        ];
        f.loaded(&mine(), String::new(), Ok(listing("", root)), cx);
        f.set_folder_open("docs", true, cx);
        let docs = vec![
            entry("guide.md", FileKind::File, Some(FileGit::New)),
            entry("specs", FileKind::Folder, None),
        ];
        f.loaded(&mine(), "docs".into(), Ok(listing("docs", docs)), cx);
        f.set_folder_open("docs/specs", true, cx);
        f.set_folder_open("src", true, cx);
        f.loaded(&mine(), "src".into(), Err("Permission denied.".into()), cx);
        f.select_ix(1, cx);
    });
}

fn take(
    state: &str,
    folder: Option<&str>,
    set: impl Fn(&Entity<FileTree>, &Entity<CoreState>, &mut Window, &mut App),
) {
    crate::shots::take(&format!("files-{state}"), |window, cx| {
        let (files, core, other) = tree(folder, window, cx);
        set(&files, &core, window, cx);
        (AnyView::from(files), other)
    });
}

#[::core::prelude::v1::test]
#[ignore = "writes images"]
fn shots_of_files_full() {
    take("full", Some("/w/a"), |files, _, window, cx| {
        full(files, cx);
        files.update(cx, |f, cx| f.take_focus(window, cx));
    });
}

#[::core::prelude::v1::test]
#[ignore = "writes images"]
fn shots_of_files_naming() {
    take("naming", Some("/w/a"), |files, _, window, cx| {
        full(files, cx);
        files.update(cx, |f, cx| {
            f.start_naming(
                String::new(),
                super::NameFor::Rename("Cargo.toml".into()),
                window,
                cx,
            );
            f.note = Some("Cargo.lock exists.".into());
        });
    });
}

#[::core::prelude::v1::test]
#[ignore = "writes images"]
fn shots_of_files_states() {
    take("loading", Some("/w/a"), |_, _, _, _| {});
    take("empty", Some("/w/a"), |files, _, _, cx| {
        files.update(cx, |f, cx| {
            f.loaded(&mine(), String::new(), Ok(listing("", Vec::new())), cx)
        });
    });
    take("error", Some("/w/a"), |files, _, _, cx| {
        files.update(cx, |f, cx| {
            f.loaded(
                &mine(),
                String::new(),
                Err("The folder /w/a is gone.".into()),
                cx,
            )
        });
    });
    take("stale", Some("/w/a"), |files, core, _, cx| {
        full(files, cx);
        core.update(cx, |s, _| {
            s.link_state = LinkState::Off("The core stopped.".into());
        });
        files.update(cx, |f, cx| f.follow_link(cx));
    });
    take("no-folder", None, |_, _, _, _| {});
}

#[::core::prelude::v1::test]
#[ignore = "writes images"]
fn shots_of_files_long() {
    take("long", Some("/w/a"), |files, _, _, cx| {
        let many = (0..5000)
            .map(|i| entry(&format!("file-{i:04}.rs"), FileKind::File, None))
            .collect();
        files.update(cx, |f, cx| {
            let mut list = listing("", many);
            list.truncated = true;
            f.loaded(&mine(), String::new(), Ok(list), cx);
        });
    });
}
