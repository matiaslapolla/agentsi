//! The sources of the palette.

use gpui_kit::component::IconName;
use gpui_kit::*;

use super::{Kind, Opened, PaletteItem, PaletteSource, Run};
use crate::actions::{self, ENTRIES, OpenSettingsSection};
use crate::model::ProductRef;
use crate::needs::Go;
use crate::screens::settings::Section;
use crate::shell::Shell;

/// The source of `kind`.
pub fn source(kind: Kind) -> &'static dyn PaletteSource {
    match kind {
        Kind::Recent => &Recents,
        Kind::Actions => &Actions,
        Kind::Places => &Places,
        Kind::Settings => &Settings,
        Kind::Files => &Files,
    }
}

/// The name of a product for a row, or its id when no core lists it.
fn name_of(products: &[(ProductRef, String)], p: &ProductRef) -> String {
    products
        .iter()
        .find(|(r, _)| r == p)
        .map_or_else(|| p.id.clone(), |(_, n)| n.clone())
}

/// The entries of `ENTRIES` in their order, then a "Go to" entry for each product.
struct Actions;

impl PaletteSource for Actions {
    fn items(&self, query: &str, shell: &Shell, cx: &App) -> Vec<PaletteItem> {
        let entries = ENTRIES.iter().map(|e| {
            PaletteItem::new(
                Kind::Actions,
                e.label,
                e.icon.clone(),
                Run::Action((e.action)()),
            )
            .keywords(e.keywords.iter().copied())
        });
        let products = shell
            .products(cx)
            .into_iter()
            .enumerate()
            .map(|(n, (p, name))| {
                let run = match actions::select_product(n) {
                    Some(a) => Run::Action(a),
                    None => Run::Product(p),
                };
                PaletteItem::new(
                    Kind::Actions,
                    format!("Go to {name}"),
                    IconName::ArrowRight,
                    run,
                )
                .keywords(["project", "select"])
            });
        let archived = shell.core.read(cx).archived_products.iter().map(|p| {
            PaletteItem::new(
                Kind::Actions,
                format!("Restore the project {}", p.name),
                IconName::Undo2,
                Run::Restore(ProductRef { id: p.id.clone() }),
            )
            .keywords(["project", "archive"])
        });
        entries
            .chain(products)
            .chain(archived)
            .filter(|i| i.matches(query))
            .collect()
    }

    fn run(&self, run: Run, shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
        match run {
            Run::Product(p) => shell.select_product(&p, window, cx),
            Run::Restore(p) => shell.restore_product(p, cx),
            _ => {}
        }
    }
}

/// The conversations and the terminals, with the name of their project.
struct Places;

impl PaletteSource for Places {
    fn items(&self, query: &str, shell: &Shell, cx: &App) -> Vec<PaletteItem> {
        let products = shell.products(cx);
        shell
            .places(cx)
            .into_iter()
            .map(|place| {
                let project = place.product.as_ref().map(|p| name_of(&products, p));
                let (icon, word) = match place.go {
                    Go::Terminal(_) => (IconName::SquareTerminal, "terminal"),
                    Go::Screen(_) => (IconName::Bot, "chat"),
                };
                let label = match &project {
                    Some(project) => format!("{} · {project}", place.title),
                    None => place.title.clone(),
                };
                PaletteItem::new(Kind::Places, label, icon, Run::Go(place.go))
                    .keywords([word.to_string()])
            })
            .filter(|i| i.matches(query))
            .collect()
    }

    fn run(&self, run: Run, shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
        if let Run::Go(go) = run {
            shell.go(go, window, cx);
        }
    }
}

/// Each section of the settings.
struct Settings;

impl PaletteSource for Settings {
    fn items(&self, query: &str, _: &Shell, _: &App) -> Vec<PaletteItem> {
        Section::ALL
            .into_iter()
            .map(|section| {
                PaletteItem::new(
                    Kind::Settings,
                    actions::settings_entry(section),
                    IconName::Settings,
                    Run::Action(Box::new(OpenSettingsSection { section })),
                )
                .keywords(["settings", "section", "preferences"])
            })
            .filter(|i| i.matches(query))
            .collect()
    }

    fn run(&self, _: Run, _: &mut Shell, _: &mut Window, _: &mut Context<Shell>) {}
}

/// The files of the active product that the core found for the query.
struct Files;

impl PaletteSource for Files {
    fn items(&self, query: &str, shell: &Shell, _: &App) -> Vec<PaletteItem> {
        let Some(found) = shell.palette.as_ref().map(|p| &p.files) else {
            return Vec::new();
        };
        let Some(product) = found.product.as_ref().filter(|_| found.query == query) else {
            return Vec::new();
        };
        found
            .paths
            .iter()
            .map(|path| {
                PaletteItem::new(
                    Kind::Files,
                    path.clone(),
                    IconName::File,
                    Run::File(product.clone(), path.clone()),
                )
            })
            .collect()
    }

    fn run(&self, run: Run, shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
        if let Run::File(product, path) = run {
            shell.open_file(product, path, window, cx);
        }
    }
}

/// The targets that the owner opened last, newest first.
struct Recents;

impl PaletteSource for Recents {
    fn items(&self, query: &str, shell: &Shell, cx: &App) -> Vec<PaletteItem> {
        // A target of a product that the core does not list now stays in the list for the time
        // it comes back, and does not show.
        let products = shell.products(cx);
        shell
            .recent
            .0
            .iter()
            .filter(|t| {
                t.product()
                    .is_none_or(|p| products.iter().any(|(r, _)| r.id == p))
            })
            .map(|t| {
                let icon = match t {
                    Opened::File(..) => IconName::File,
                    Opened::Screen(_) => IconName::LayoutDashboard,
                };
                let label = match t.product() {
                    Some(p) => {
                        let p = ProductRef { id: p.to_string() };
                        format!("{} · {}", t.label(), name_of(&products, &p))
                    }
                    None => t.label(),
                };
                PaletteItem::new(Kind::Recent, label, icon, Run::Recent(t.clone()))
                    .keywords(["recent"])
            })
            .filter(|i| i.matches(query))
            .collect()
    }

    fn run(&self, run: Run, shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
        if let Run::Recent(t) = run {
            shell.open_recent(t, window, cx);
        }
    }
}
