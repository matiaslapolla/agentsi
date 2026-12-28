//! The results of the search, in the order of the groups. The best ones of a group come first.

use agentsi_proto::search_api::SearchHit;
use agentsi_proto::threads_api::{FoundThread, ThreadView};
use agentsi_ui::kit::Icon;
use gpui_kit::*;

use super::{Kind, Mark, Opened, PaletteItem, Run, matches};
use crate::actions::{self, BINDINGS, ENTRIES, KEY_ACTIONS, OpenSettingsSection};
use crate::chats;
use crate::keys;
use crate::model::ProductRef;
use crate::needs::Go;
use crate::screens::ScreenSpec;
use crate::screens::settings::Section;
use crate::shell::Shell;

const NO_WORDS: &[&str] = &[];

/// The name of a product for a row, or its id when no core lists it.
fn name_of(products: &[(ProductRef, String)], id: &str) -> String {
    products
        .iter()
        .find(|(r, _)| r.id == id)
        .map_or_else(|| id.to_string(), |(_, n)| n.clone())
}

fn item(
    kind: Kind,
    id: String,
    label: impl Into<SharedString>,
    note: impl Into<SharedString>,
    icon: Icon,
    run: Run,
) -> PaletteItem {
    PaletteItem {
        id: id.into(),
        kind,
        label: label.into(),
        detail: None,
        note: note.into(),
        keys: None,
        icon: Mark::Kit(icon),
        run,
    }
}

/// Each result of `query`, in groups.
pub fn items(query: &str, shell: &Shell, cx: &App) -> Vec<PaletteItem> {
    let query = query.trim();
    let products = shell.products(cx);
    let mut all = Vec::new();
    if query.is_empty() {
        all.extend(recents(shell, &products));
    }
    all.extend(projects(query, shell, &products, cx));
    if !query.is_empty() {
        all.extend(chat_items(query, shell, &products, cx));
        all.extend(terminals(query, shell, &products, cx));
        all.extend(hits(shell, &products));
        all.extend(files(shell, &products));
    }
    all.extend(commands(query, cx));
    all
}

/// The targets that the owner opened last, newest first.
fn recents(shell: &Shell, products: &[(ProductRef, String)]) -> Vec<PaletteItem> {
    // A target of a product that the core does not list now stays in the list for the time it
    // comes back, and does not show.
    let here = |t: &&Opened| {
        t.product()
            .is_none_or(|p| products.iter().any(|(r, _)| r.id == p))
    };
    let targets = shell.recent.0.iter().filter(here);
    targets
        .map(|t| {
            let icon = match t {
                Opened::File(..) => Icon::File,
                Opened::Screen(_) => Icon::Detail,
            };
            let project = t.product().map(|p| name_of(products, p));
            let id = format!("recent:{}:{}", t.product().unwrap_or_default(), t.label());
            let run = Run::Recent(t.clone());
            item(
                Kind::Recent,
                id,
                t.label(),
                project.unwrap_or_default(),
                icon,
                run,
            )
        })
        .collect()
}

fn projects(
    query: &str,
    shell: &Shell,
    products: &[(ProductRef, String)],
    cx: &App,
) -> Vec<PaletteItem> {
    let live = products.iter().enumerate().map(|(n, (p, name))| {
        let mut i = item(
            Kind::Projects,
            format!("project:{}", p.id),
            name.clone(),
            "",
            Icon::Folder,
            Run::Product(p.clone()),
        );
        i.keys = actions::product_id(n)
            .map(|id| keys::text(cx, id))
            .map(SharedString::from)
            .filter(|k| !k.is_empty());
        i
    });
    let away = shell.core.read(cx).archived_products.iter().map(|p| {
        let id = format!("project:{}", p.id);
        let run = Run::Restore(ProductRef { id: p.id.clone() });
        let label = format!("Restore the project {}", p.name);
        item(Kind::Projects, id, label, "Archived", Icon::Undo, run)
    });
    live.chain(away)
        .filter(|i| matches(&i.label, NO_WORDS, query))
        .collect()
}

/// The chats whose title fits, which the app knows, and then the ones that the core found by a
/// title or a message.
fn chat_items(
    query: &str,
    shell: &Shell,
    products: &[(ProductRef, String)],
    cx: &App,
) -> Vec<PaletteItem> {
    let row = |t: &ThreadView, found: Option<&FoundThread>| {
        let mut note = name_of(products, &t.product);
        if t.archived_at.is_some() {
            note = format!("{note}, archived");
        }
        let mut i = item(
            Kind::Chats,
            format!("chat:{}", t.id),
            chats::title(t),
            note,
            Icon::Message,
            Run::Go(Go::Screen(ScreenSpec::chat(&t.product, &t.id))),
        );
        i.detail = found
            .and_then(|f| f.messages.first())
            .map(|m| one_line(&m.parts.iter().map(|p| p.text.as_str()).collect::<String>()));
        i
    };
    let core = shell.core.read(cx);
    let known = |t: &ThreadView| products.iter().any(|(p, _)| p.id == t.product);
    let mut titled: Vec<&ThreadView> = core
        .chats
        .all()
        .filter(|t| known(t) && t.title.is_some() && matches(&chats::title(t), NO_WORDS, query))
        .collect();
    // The ones in the archive come last.
    titled.sort_by(|a, b| {
        (a.archived_at.is_some(), &b.updated_at, &b.id).cmp(&(
            b.archived_at.is_some(),
            &a.updated_at,
            &a.id,
        ))
    });
    let mut out: Vec<PaletteItem> = titled.iter().map(|t| row(t, None)).collect();
    let found = shell.palette.iter().flat_map(|p| &p.remote.chats.hits);
    for f in found.filter(|f| known(&f.thread)) {
        if titled.iter().all(|t| t.id != f.thread.id) {
            out.push(row(&f.thread, Some(f)));
        }
    }
    out
}

fn terminals(
    query: &str,
    shell: &Shell,
    products: &[(ProductRef, String)],
    cx: &App,
) -> Vec<PaletteItem> {
    let core = shell.core.read(cx);
    core.terminals
        .values()
        .map(|t| {
            let project = t.product.as_deref().map(|p| name_of(products, p));
            item(
                Kind::Terminals,
                format!("terminal:{}", t.id),
                crate::pane::title(core, &t.id),
                project.unwrap_or_default(),
                Icon::Terminal,
                Run::Go(Go::Terminal(t.id.clone())),
            )
        })
        .filter(|i| matches(&i.label, &["terminal"], query))
        .collect()
}

/// The meetings, the stories and the tickets that the core found.
fn hits(shell: &Shell, products: &[(ProductRef, String)]) -> Vec<PaletteItem> {
    let Some(r) = shell.palette.as_ref().map(|p| &p.remote) else {
        return Vec::new();
    };
    type Open = fn(&str, &str) -> ScreenSpec;
    let groups: [(Kind, &[SearchHit], Icon, Open); 3] = [
        (
            Kind::Meetings,
            &r.minutes.hits,
            Icon::Agent,
            ScreenSpec::minute,
        ),
        (
            Kind::Stories,
            &r.stories.hits,
            Icon::Book,
            ScreenSpec::story,
        ),
        (
            Kind::Tickets,
            &r.tickets.hits,
            Icon::Ticket,
            ScreenSpec::ticket,
        ),
    ];
    let mut out = Vec::new();
    for (kind, hits, icon, open) in groups {
        for h in hits {
            let label = match kind {
                Kind::Meetings => one_line(&h.title),
                _ => one_line(&format!("{} {}", h.id, h.title)),
            };
            let mut i = item(
                kind,
                format!("{}:{}:{}", kind.name(), h.product, h.id),
                label,
                name_of(products, &h.product),
                icon,
                Run::Go(Go::Screen(open(&h.product, &h.id))),
            );
            i.detail = h.snippet.as_deref().map(one_line);
            out.push(i);
        }
    }
    out
}

/// The files of the active project that the core found.
fn files(shell: &Shell, products: &[(ProductRef, String)]) -> Vec<PaletteItem> {
    let Some(r) = shell.palette.as_ref().map(|p| &p.remote) else {
        return Vec::new();
    };
    let Some(product) = &r.product else {
        return Vec::new();
    };
    r.files
        .hits
        .iter()
        .map(|path| {
            let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
            let mut i = item(
                Kind::Files,
                format!("file:{path}"),
                name.to_string(),
                name_of(products, &product.id),
                Icon::File,
                Run::File(product.clone(), path.clone()),
            );
            i.detail = (!folder.is_empty()).then(|| folder.to_string().into());
            i
        })
        .collect()
}

/// The commands and the sections of the settings. One with the words in its name comes before one
/// with them in its keywords.
fn commands(query: &str, cx: &App) -> Vec<PaletteItem> {
    let key_of = |action: &dyn Action| {
        let at = BINDINGS
            .iter()
            .position(|(_, make)| make().partial_eq(action))?;
        let keys = keys::text(cx, KEY_ACTIONS.get(at)?.id);
        (!keys.is_empty()).then(|| keys.into())
    };
    let entries = ENTRIES.iter().map(|e| {
        let action = (e.action)();
        let keys = key_of(&*action);
        let (id, run) = (format!("command:{}", e.label), Run::Action(action));
        let mut i = item(Kind::Commands, id, e.label, "", Icon::Next, run);
        i.icon = Mark::Command(e.icon.clone());
        i.keys = keys;
        (i, e.keywords)
    });
    let sections = Section::ALL.into_iter().map(|section| {
        let label = actions::settings_entry(section);
        let run = Run::Action(Box::new(OpenSettingsSection { section }));
        let id = format!("command:{label}");
        let i = item(Kind::Commands, id, label, "", Icon::Settings, run);
        (i, &["settings", "section", "preferences"][..])
    });
    let mut found: Vec<(bool, PaletteItem)> = entries
        .chain(sections)
        .filter(|(i, words)| matches(&i.label, words, query))
        .map(|(i, _)| (!matches(&i.label, NO_WORDS, query), i))
        .collect();
    found.sort_by_key(|(by_keyword, _)| *by_keyword);
    found.into_iter().map(|(_, i)| i).collect()
}

fn one_line(text: &str) -> SharedString {
    text.split_whitespace().collect::<Vec<_>>().join(" ").into()
}
