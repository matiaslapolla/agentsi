//! The section "Data": where the data is, the backups, and the delete.
//!
//! The owner selects what to delete and reviews the plan of the core. A question then names the
//! counts of the plan, and a backup runs before the delete (`data.clear_plan`, `data.clear`).
//! A change of the selection, of a project or of a date drops the plan, so the question always
//! names what the core will check. Spec: `docs/specs/agentsi-desktop-clear-data.md`.

use agentsi_proto::clear_api::{
    ClearItem, ClearItemPlan, ClearKind, DataClear, DataClearParams, DataClearPlan,
    DataClearPlanParams, DataClearPlanResult, DataClearResult,
};
use agentsi_proto::ops_api::{DataBackup, DataBackupParams, DataBackupResult};
use agentsi_proto::rpc::ErrorKind;
use agentsi_ui::kit::{self, Gap, Work, layout};
use gpui_kit::component::input::InputEvent;
use gpui_kit::*;

use super::models::bytes;
use super::{Load, Section, SettingsScreen, named, problem, said, why};
use crate::link::CallError;

/// Which choices a row has.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    /// One product, required.
    Product,
    /// One product or all of them.
    ProductOrAll,
    /// No product choice.
    Nothing,
}

struct Row {
    kind: ClearKind,
    id: &'static str,
    title: &'static str,
    note: &'static str,
    scope: Scope,
}

/// The items of the spec, in the order of its table.
const ROWS: [Row; 9] = [
    Row {
        kind: ClearKind::Product,
        id: "product",
        title: "Project",
        note: "One project with all that AgentSI has of it. Your repos stay.",
        scope: Scope::Product,
    },
    Row {
        kind: ClearKind::Meetings,
        id: "meetings",
        title: "Meetings",
        note: "The minutes with their priorities, decisions and calls.",
        scope: Scope::Product,
    },
    Row {
        kind: ClearKind::Stories,
        id: "stories",
        title: "Stories",
        note: "The stories that are done or rejected, with their logs. Branches and worktrees stay.",
        scope: Scope::Product,
    },
    Row {
        kind: ClearKind::RoleLearning,
        id: "role-learning",
        title: "What the agents learned",
        note: "Their memory, briefs and reflections.",
        scope: Scope::Product,
    },
    Row {
        kind: ClearKind::CallAudio,
        id: "call-audio",
        title: "Audio of calls",
        note: "The minutes stay.",
        scope: Scope::ProductOrAll,
    },
    Row {
        kind: ClearKind::VoiceTranscripts,
        id: "voice-transcripts",
        title: "Transcripts of Talk",
        note: "The text of what you said and what the agents answered.",
        scope: Scope::Nothing,
    },
    Row {
        kind: ClearKind::Logs,
        id: "logs",
        title: "Logs",
        note: "The log files of AgentSI.",
        scope: Scope::Nothing,
    },
    Row {
        kind: ClearKind::Backups,
        id: "backups",
        title: "Backups",
        note: "Each daily backup but the newest. The backups from before an update stay.",
        scope: Scope::Nothing,
    },
    Row {
        kind: ClearKind::Everything,
        id: "everything",
        title: "Everything",
        note: "All of the above, for each project. The newest backup and the backups from before an update stay.",
        scope: Scope::Nothing,
    },
];

/// The product choice of a row.
#[derive(Clone, Default, PartialEq, Eq)]
enum Choice {
    /// The active product, or the first.
    #[default]
    Default,
    Product(String),
    /// Every product. Only `Scope::ProductOrAll` rows have it.
    All,
}

/// A plan the owner reviewed.
#[derive(Clone)]
pub(super) struct Reviewed {
    items: Vec<ClearItem>,
    plan: DataClearPlanResult,
}

pub(super) enum Phase {
    Select,
    /// A call to the core runs.
    Working,
    Review(Reviewed),
    Confirm(Reviewed),
    Done(DataClearResult),
}

/// The text fields of the dates.
#[derive(Clone)]
struct Dates {
    meetings: kit::Line,
    transcripts: kit::Line,
}

pub(super) struct ClearState {
    /// The data folder and its size.
    root: Load<(String, u64)>,
    /// The folder that AgentSI used before, if the data moved.
    old_root: Option<String>,
    checked: Vec<ClearKind>,
    /// The product choice of each row, by row index.
    choice: Vec<Choice>,
    dates: Option<Dates>,
    pub(super) phase: Phase,
    error: Option<String>,
    /// A backup runs.
    backing_up: bool,
    /// The file of the last "Back up now", or its error.
    pub(super) backup: Option<Result<String, String>>,
}

impl Default for ClearState {
    fn default() -> Self {
        ClearState {
            root: Load::Loading,
            old_root: None,
            checked: Vec::new(),
            choice: vec![Choice::Default; ROWS.len()],
            dates: None,
            phase: Phase::Select,
            error: None,
            backing_up: false,
            backup: None,
        }
    }
}

fn row_of(kind: ClearKind) -> usize {
    ROWS.iter().position(|r| r.kind == kind).unwrap_or(0)
}

/// `Meetings of alpha before 2026-01-01`.
fn name(item: &ClearItem) -> String {
    let row = &ROWS[row_of(item.item)];
    let mut text = row.title.to_string();
    match (&item.product, row.scope) {
        (Some(p), _) => text.push_str(&format!(" of {p}")),
        (None, Scope::ProductOrAll) => text.push_str(" of all projects"),
        _ => {}
    }
    if let Some(d) = &item.before {
        text.push_str(&format!(" before {d}"));
    }
    text
}

/// What one item removes, in plain words.
fn describe(p: &ClearItemPlan) -> String {
    let mut parts: Vec<String> = p
        .tables
        .iter()
        .map(|t| format!("{} {}", t.rows, t.table.replace('_', " ")))
        .collect();
    if !p.files.is_empty() {
        parts.push(format!(
            "{} files or folders, {}",
            p.files.len(),
            bytes(p.bytes)
        ));
    }
    if p.registry {
        parts.push("the project in the list".into());
    }
    if parts.is_empty() {
        "Nothing to delete".into()
    } else {
        parts.join(", ")
    }
}

/// The sentence of the question: the counts of the plan.
pub(super) fn confirm_line(plan: &DataClearPlanResult) -> String {
    format!(
        "{} rows and {} files or folders go ({}). A backup runs first. After it, only that backup brings them back.",
        plan.rows,
        plan.files,
        bytes(plan.bytes)
    )
}

impl SettingsScreen {
    /// Reads the data folder and its size. The plan of no item gives them.
    pub(super) fn load_root(&mut self, cx: &mut Context<Self>) {
        let nothing = DataClearPlanParams { items: Vec::new() };
        self.ask::<DataClearPlan>(&nothing, cx, |this, result, cx| {
            this.finish_root(result, cx)
        });
    }

    fn finish_root(&mut self, result: Result<DataClearPlanResult, String>, cx: &mut Context<Self>) {
        self.clear.root.settle(result.map(|plan| {
            self.clear.old_root = plan.old_data_root;
            (plan.data_root, plan.root_bytes)
        }));
        cx.notify();
    }

    /// The product ids of the core, in order.
    fn clear_products(&self, cx: &App) -> Vec<String> {
        self.core
            .read(cx)
            .products
            .iter()
            .map(|p| p.id.clone())
            .collect()
    }

    /// The product of a row: the choice while it names a product of the core, else the
    /// active product, else the first. None means all products.
    fn product_of(&self, row: usize, cx: &App) -> Option<String> {
        let all = self.clear_products(cx);
        match &self.clear.choice[row] {
            Choice::All => return None,
            Choice::Product(p) if all.contains(p) => return Some(p.clone()),
            _ => {}
        }
        self.core
            .read(cx)
            .active
            .as_ref()
            .map(|a| a.id.clone())
            .filter(|p| all.contains(p))
            .or_else(|| all.first().cloned())
    }

    fn drop_plan(&mut self) {
        self.clear.phase = Phase::Select;
        self.clear.error = None;
    }

    fn toggle_clear(&mut self, kind: ClearKind, on: bool, cx: &mut Context<Self>) {
        self.clear.checked.retain(|k| *k != kind);
        if on {
            self.clear.checked.push(kind);
        }
        self.drop_plan();
        cx.notify();
    }

    fn choose_product(&mut self, row: usize, choice: Choice, cx: &mut Context<Self>) {
        self.clear.choice[row] = choice;
        self.drop_plan();
        cx.notify();
    }

    fn clear_dates(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Dates {
        if let Some(d) = &self.clear.dates {
            return d.clone();
        }
        let mut make = || {
            let line = kit::line("2026-01-31", window, cx);
            let changed = cx.subscribe_in(&line, window, |this, _, e: &InputEvent, _, cx| {
                if let InputEvent::Change = e {
                    this.drop_plan();
                    cx.notify();
                }
            });
            self._inputs.push(changed);
            line
        };
        let dates = Dates {
            meetings: make(),
            transcripts: make(),
        };
        self.clear.dates = Some(dates.clone());
        dates
    }

    /// The items the owner selected, in the order of the table.
    fn selected_items(&self, cx: &App) -> Result<Vec<ClearItem>, String> {
        let mut items = Vec::new();
        for (i, row) in ROWS.iter().enumerate() {
            if !self.clear.checked.contains(&row.kind) {
                continue;
            }
            let product = match row.scope {
                Scope::Nothing => None,
                _ => self.product_of(i, cx),
            };
            if row.scope == Scope::Product && product.is_none() {
                return Err(format!("{} needs a project, and there is none.", row.title));
            }
            let before = self.clear.dates.as_ref().and_then(|d| {
                let input = match row.kind {
                    ClearKind::Meetings => &d.meetings,
                    ClearKind::VoiceTranscripts => &d.transcripts,
                    _ => return None,
                };
                Some(input.read(cx).value().trim().to_string()).filter(|t| !t.is_empty())
            });
            items.push(ClearItem {
                item: row.kind,
                product,
                before,
            });
        }
        if items.is_empty() {
            return Err("Select what to delete first.".into());
        }
        Ok(items)
    }

    /// Asks the core for the clear plan of the selection.
    pub(super) fn review(&mut self, cx: &mut Context<Self>) {
        if matches!(self.clear.phase, Phase::Working) {
            return;
        }
        let items = match self.selected_items(cx) {
            Ok(items) => items,
            Err(e) => {
                self.clear.error = Some(e);
                cx.notify();
                return;
            }
        };
        self.clear.error = None;
        self.clear.phase = Phase::Working;
        let params = DataClearPlanParams {
            items: items.clone(),
        };
        self.ask::<DataClearPlan>(&params, cx, |this, result, cx| {
            this.finish_review(items, result, cx)
        });
        cx.notify();
    }

    fn finish_review(
        &mut self,
        items: Vec<ClearItem>,
        result: Result<DataClearPlanResult, String>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(plan) => {
                self.clear.root = Load::Ready((plan.data_root.clone(), plan.root_bytes));
                self.clear.phase = Phase::Review(Reviewed { items, plan });
            }
            Err(e) => {
                self.clear.error = Some(e);
                self.clear.phase = Phase::Select;
            }
        }
        cx.notify();
    }

    /// "Delete": asks, with the counts.
    pub(super) fn ask_delete(&mut self, cx: &mut Context<Self>) {
        if let Phase::Review(r) = &self.clear.phase {
            self.clear.phase = Phase::Confirm(r.clone());
            cx.notify();
        }
    }

    pub(super) fn cancel_delete(&mut self, cx: &mut Context<Self>) {
        if let Phase::Confirm(r) = &self.clear.phase {
            self.clear.phase = Phase::Review(r.clone());
            cx.notify();
        }
    }

    /// Yes: deletes the reviewed plan.
    pub(super) fn confirm_delete(&mut self, cx: &mut Context<Self>) {
        let Phase::Confirm(r) = &self.clear.phase else {
            return;
        };
        let (items, plan_id) = (r.items.clone(), r.plan.plan_id.clone());
        let call = self
            .core
            .read(cx)
            .link
            .call::<DataClear>(&DataClearParams { items, plan_id });
        let back = r.clone();
        self.clear.phase = Phase::Working;
        self.clear.error = None;
        cx.spawn(async move |this, cx| {
            let result = call.await;
            let _ = this.update(cx, |this, cx| this.finish_delete(back, result, cx));
        })
        .detach();
        cx.notify();
    }

    fn finish_delete(
        &mut self,
        back: Reviewed,
        result: Result<DataClearResult, CallError>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(done) => {
                self.clear.phase = Phase::Done(done);
                self.load_root(cx);
            }
            Err(CallError::Rpc(e)) if e.kind() == ErrorKind::PlanChanged => {
                self.clear.error = Some(format!("{} Review the plan again.", e.message));
                self.clear.phase = Phase::Select;
            }
            Err(e) => {
                // A busy product or a failed backup deleted nothing: the plan holds.
                self.clear.error = Some(why(&e));
                self.clear.phase = Phase::Review(back);
            }
        }
        cx.notify();
    }

    /// "Back up now": `data.backup` with the default number of backups to keep.
    pub fn back_up_now(&mut self, cx: &mut Context<Self>) {
        if self.clear.backing_up {
            return;
        }
        self.clear.backing_up = true;
        self.clear.backup = None;
        self.ask::<DataBackup>(&DataBackupParams::default(), cx, |this, result, cx| {
            this.finish_backup(result, cx)
        });
        cx.notify();
    }

    pub(super) fn finish_backup(
        &mut self,
        result: Result<DataBackupResult, String>,
        cx: &mut Context<Self>,
    ) {
        self.clear.backing_up = false;
        self.clear.backup = Some(result.map(|done| done.file));
        cx.notify();
    }

    /// Opens the Data section. With a product, it selects the row "Project" for it.
    pub fn reveal_data(&mut self, product: Option<String>, cx: &mut Context<Self>) {
        if let Some(p) = product {
            let row = row_of(ClearKind::Product);
            self.clear.choice[row] = Choice::Product(p);
            self.clear.checked.retain(|k| *k != ClearKind::Product);
            self.clear.checked.push(ClearKind::Product);
            self.drop_plan();
        }
        self.open_section(Section::Data, cx);
    }

    /// A thing to delete. Its project and its date show when it is selected.
    fn data_row(&self, i: usize, dates: &Dates, cx: &mut Context<Self>) -> Div {
        let row = &ROWS[i];
        let kind = row.kind;
        let on = self.clear.checked.contains(&kind);
        let busy = matches!(self.clear.phase, Phase::Working);
        let change = self.on(cx, move |this, on: bool, _, cx| {
            this.toggle_clear(kind, on, cx)
        });
        let check = kit::Choice::check(("clear-check", i), row.title, on, change)
            .hint(row.note)
            .disabled(busy);
        let line =
            layout::column(Gap::Medium).child(named(format!("clear-check:{}", row.id), check));
        if !on {
            return line;
        }
        let date = match kind {
            ClearKind::Meetings => Some(&dates.meetings),
            ClearKind::VoiceTranscripts => Some(&dates.transcripts),
            _ => None,
        };
        line.children((row.scope != Scope::Nothing).then(|| self.product_choice(i, busy, cx)))
            .children(date.map(|d| {
                kit::Field::line(("clear-date", i), "Only what is older than", d)
                    .hint("A date such as 2026-01-31. Empty: all of it.")
                    .disabled(busy)
            }))
    }

    fn product_choice(&self, i: usize, busy: bool, cx: &mut Context<Self>) -> Div {
        let mut choices: Vec<Choice> = self
            .clear_products(cx)
            .into_iter()
            .map(Choice::Product)
            .collect();
        if ROWS[i].scope == Scope::ProductOrAll {
            choices.push(Choice::All);
        }
        let now = match self.product_of(i, cx) {
            Some(p) => Choice::Product(p),
            None => Choice::All,
        };
        let at = choices.iter().position(|c| *c == now);
        let products = &self.core.read(cx).products;
        let names: Vec<String> = choices
            .iter()
            .map(|c| match c {
                Choice::Product(id) => products
                    .iter()
                    .find(|p| p.id == *id)
                    .map_or_else(|| id.clone(), |p| p.name.clone()),
                _ => "All projects".into(),
            })
            .collect();
        let choose = self.on(cx, move |this, c: usize, _, cx| {
            this.choose_product(i, choices[c].clone(), cx)
        });
        named(
            format!("clear-product:{}", ROWS[i].id),
            kit::Select::new(("clear-product", i), "Of the project", names, at)
                .searchable()
                .disabled(busy)
                .on_choose(choose),
        )
    }

    fn plan(&self, r: &Reviewed, cx: &mut Context<Self>) -> Div {
        let lines = r.plan.items.iter().map(|p| {
            layout::column(Gap::Tight)
                .child(kit::Text::ui(name(&p.item)).strong())
                .child(kit::Text::meta(describe(p)))
        });
        let delete = self.press(cx, |this, _, cx| this.ask_delete(cx));
        named(
            "clear-plan",
            layout::column(Gap::Medium)
                .child(kit::Text::ui("This goes:"))
                .children(lines)
                .child(
                    kit::Text::ui(format!(
                        "Together: {} rows and {} files or folders, {}.",
                        r.plan.rows,
                        r.plan.files,
                        bytes(r.plan.bytes)
                    ))
                    .quiet(),
                )
                .child(named(
                    "clear-delete",
                    kit::Button::danger("clear-delete", "Delete").on_press(delete),
                )),
        )
    }

    fn deleted(done: &DataClearResult) -> Div {
        named(
            "clear-done",
            layout::column(Gap::Small)
                .child(said(
                    Work::Done,
                    format!(
                        "Deleted: {} rows and {} files or folders, {}.",
                        done.rows,
                        done.files,
                        bytes(done.bytes)
                    ),
                ))
                .child(kit::Text::ui("The backup from before the delete:").quiet())
                .child(named(
                    "clear-backup",
                    kit::Text::mono(done.backup.clone()).path(),
                ))
                .children(done.failed.iter().map(|f| {
                    named(
                        "clear-failed",
                        said(
                            Work::NeedsYou,
                            format!(
                                "{} is still there: {}.",
                                f.path,
                                f.error.trim_end_matches('.')
                            ),
                        ),
                    )
                })),
        )
    }

    fn delete_question(&self, cx: &mut Context<Self>) -> kit::Dialog {
        let text = match &self.clear.phase {
            Phase::Confirm(r) => Some(confirm_line(&r.plan)),
            _ => None,
        };
        let no = |this: &Self, cx: &mut Context<Self>| {
            this.press(cx, |this, _, cx| this.cancel_delete(cx))
        };
        let yes = self.press(cx, |this, _, cx| this.confirm_delete(cx));
        kit::Dialog::new("clear-question", "Delete this data?", text.is_some())
            .text(text.unwrap_or_default())
            .action(kit::Button::secondary("clear-cancel", "Keep it").on_press(no(self, cx)))
            .action(kit::Button::danger("clear-confirm", "Delete").on_press(yes))
            .on_close(no(self, cx))
    }

    fn place_part(&self, cx: &mut Context<Self>) -> kit::Section {
        let part = kit::Section::new("Place");
        let part = match &self.clear.root {
            Load::Loading => {
                part.child(kit::Notice::loading("root", "Looking at the data folder").inline())
            }
            Load::Failed(e) => {
                let retry = self.press(cx, |this, _, cx| this.load_root(cx));
                part.child(
                    kit::Notice::error("root", "The data folder was not read", e, retry).inline(),
                )
            }
            Load::Ready((root, used)) => {
                part.path("Folder", root.clone()).fact("Size", bytes(*used))
            }
        };
        match &self.clear.old_root {
            Some(old) => part.path("Old folder", old.clone()).child(named(
                "clear-old-root",
                kit::Text::ui("Your data came from the old folder. AgentSI does not use it now and never changes it. Delete it when you are sure that you do not go back to the version before.").quiet(),
            )),
            None => part,
        }
    }

    fn backup_part(&self, cx: &mut Context<Self>) -> kit::Section {
        let backup = self.press(cx, |this, _, cx| this.back_up_now(cx));
        let outcome = self.clear.backup.as_ref().map(|outcome| {
            named(
                "backup-outcome",
                match outcome {
                    Ok(file) => layout::column(Gap::Tight)
                        .child(said(Work::Done, "The backup is here:"))
                        .child(kit::Text::mono(file.clone()).path()),
                    Err(e) => said(Work::Failed, format!("The backup failed. {e}")),
                },
            )
        });
        kit::Section::new("Backups")
            .child(
                kit::Text::ui("AgentSI makes one each day and keeps the last 14. The backup from before an update always stays.").quiet(),
            )
            .child(named(
                "backup-now",
                kit::Button::secondary("backup-now", "Back up now")
                    .loading(self.clear.backing_up)
                    .on_press(backup),
            ))
            .children(outcome)
    }

    pub(super) fn data_section(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let dates = self.clear_dates(window, cx);
        let rows: Vec<Div> = (0..ROWS.len())
            .map(|i| self.data_row(i, &dates, cx))
            .collect();
        let result = match &self.clear.phase {
            Phase::Review(r) | Phase::Confirm(r) => Some(self.plan(r, cx)),
            Phase::Done(d) => Some(Self::deleted(d)),
            _ => None,
        };
        let review = self.press(cx, |this, _, cx| this.review(cx));
        let delete = kit::Section::new("Delete data")
            .child(
                kit::Text::ui("Select what to delete, then look at what goes. A backup runs before each delete. Your repos, branches and voice models stay.").quiet(),
            )
            .child(
                layout::form()
                    .children(rows)
                    .child(named(
                        "clear-review",
                        kit::Button::secondary("clear-review", "Show what goes")
                            .loading(matches!(self.clear.phase, Phase::Working))
                            .on_press(review),
                    ))
                    .children(
                        problem(self.clear.error.clone()).map(|p| named("clear-error", p)),
                    )
                    .children(result),
            );
        layout::column(Gap::Page)
            .debug_selector(|| "clear-section".into())
            .child(self.place_part(cx))
            .child(self.backup_part(cx))
            .child(delete)
            .child(self.delete_question(cx))
    }
}

#[cfg(test)]
impl SettingsScreen {
    /// A plan to delete the meetings of a project, and the question about it.
    pub(super) fn data_for_shot(&mut self, asks: bool, cx: &mut Context<Self>) {
        let plan: DataClearPlanResult = serde_json::from_value(serde_json::json!({
            "plan_id": "p", "data_root": "/home/ana/.local/share/agentsi/data",
            "old_data_root": "/home/ana/work/a/very/long/folder/name/for/the/old/checkout/of/agentsi/data",
            "root_bytes": 48_200_000, "rows": 41, "files": 3, "bytes": 2_100_000,
            "items": [{"item": "meetings", "product": "lumen", "before": "2026-10-01",
                "tables": [{"table": "minutes", "rows": 12}, {"table": "priorities", "rows": 29}],
                "files": [], "rows": 41, "bytes": 2_100_000, "registry": false}],
        }))
        .unwrap();
        self.finish_root(Ok(plan.clone()), cx);
        self.finish_backup(
            Ok(DataBackupResult {
                file: "/home/ana/.local/share/agentsi/data/backups/agentsi-2026-12-28.db".into(),
                removed: vec![],
            }),
            cx,
        );
        self.clear.checked = vec![ClearKind::Meetings];
        self.finish_review(Vec::new(), Ok(plan), cx);
        if asks {
            self.ask_delete(cx);
        }
    }
}

#[cfg(test)]
mod tests {

    use agentsi_proto::clear_api::{DataClearPlanResult, DataClearResult};
    use agentsi_proto::desk_api::ProductInfo;
    use gpui::{TestAppContext, VisualTestContext};
    use serde_json::{Value, json};

    use super::{CallError, ClearItem, ClearKind, Load, Phase, Reviewed, confirm_line};
    use crate::screens::settings::tests::support::{Setup, draw, keys, press, setup};

    /// Reads the requests of the screen up to the next `method`.
    fn request_after(t: &mut Setup, method: &str) -> Value {
        t.core_end.set_nonblocking(true).unwrap();
        loop {
            let frame = agentsi_proto::frame::read_frame(&mut t.core_end)
                .ok()
                .flatten()
                .unwrap_or_else(|| panic!("the screen sent no {method}"));
            let v: Value = serde_json::from_slice(&frame.payload).unwrap();
            if v["method"] == method {
                return v;
            }
        }
    }

    fn plan_for(items: &[ClearItem], rows: u64) -> DataClearPlanResult {
        let listed: Vec<Value> = items
            .iter()
            .map(|i| {
                let mut p = serde_json::to_value(i).unwrap();
                p["tables"] = json!([{"table": "minutes", "rows": rows}]);
                p["files"] =
                    json!([{"path": "workspace/alpha/audio/m1", "bytes": 2048, "dir": true}]);
                p["rows"] = json!(rows);
                p["bytes"] = json!(2048);
                p["registry"] = json!(false);
                p
            })
            .collect();
        serde_json::from_value(json!({
            "plan_id": "plan-1", "data_root": "/data/root", "root_bytes": 2_500_000,
            "items": listed, "rows": rows * listed.len() as u64,
            "files": listed.len(), "bytes": 2048 * listed.len() as u64
        }))
        .unwrap()
    }

    fn with_products(t: &Setup, cx: &mut VisualTestContext) {
        let core = t.screen.read_with(cx, |s, _| s.core.clone());
        let info = |id: &str| ProductInfo {
            id: id.into(),
            name: id.into(),
            path: None,
            archived: false,
        };
        core.update(cx, |c, _| c.products = vec![info("alpha"), info("beta")]);
    }

    fn phase(t: &Setup, cx: &mut VisualTestContext) -> &'static str {
        t.screen.read_with(cx, |s, _| match s.clear.phase {
            Phase::Select => "select",
            Phase::Working => "working",
            Phase::Review(_) => "review",
            Phase::Confirm(_) => "confirm",
            Phase::Done(_) => "done",
        })
    }

    /// The plan that the screen holds in its Confirm.
    fn reviewed(t: &Setup, cx: &mut VisualTestContext) -> Reviewed {
        t.screen.read_with(cx, |s, _| match &s.clear.phase {
            Phase::Working => panic!("a delete runs"),
            Phase::Confirm(r) | Phase::Review(r) => r.clone(),
            _ => panic!("no plan"),
        })
    }

    fn rpc_error(kind: &str, message: &str) -> CallError {
        CallError::Rpc(
            serde_json::from_value(json!({
                "code": -32000, "message": message, "data": {"kind": kind, "hint": "Try again."}}))
            .unwrap(),
        )
    }

    /// Selects `id`, asks for the plan and takes the plan the core would send.
    fn review(t: &mut Setup, cx: &mut VisualTestContext, check: &'static str, rows: u64) -> Value {
        press(cx, check);
        press(cx, "clear-review");
        let asked = request_after(t, "data.clear_plan");
        let items: Vec<ClearItem> =
            serde_json::from_value(asked["params"]["items"].clone()).unwrap();
        t.screen.update(cx, |s, cx| {
            s.finish_review(items.clone(), Ok(plan_for(&items, rows)), cx)
        });
        draw(cx);
        asked
    }

    #[gpui::test]
    fn the_section_selects_reviews_confirms_and_shows_the_backup(cx: &mut TestAppContext) {
        let (mut t, cx) = setup(cx, None);
        t.open(cx, crate::screens::settings::Section::Data);
        with_products(&t, cx);
        draw(cx);

        // The section reads the data root and its size when it opens.
        let root = request_after(&mut t, "data.clear_plan");
        assert_eq!(root["params"]["items"], json!([]));
        t.screen
            .update(cx, |s, cx| s.finish_root(Ok(plan_for(&[], 0)), cx));
        draw(cx);
        assert_eq!(
            t.screen.read_with(cx, |s, _| match &s.clear.root {
                Load::Ready(root) => Some(root.clone()),
                _ => None,
            }),
            Some(("/data/root".to_string(), 2_500_000))
        );

        assert!(
            cx.debug_bounds("clear-delete").is_none(),
            "there is no Delete before a plan"
        );

        let asked = review(&mut t, cx, "clear-check:meetings", 41);
        assert!(
            t.screen
                .read_with(cx, |s, _| s.clear.checked == [ClearKind::Meetings])
        );
        assert_eq!(
            asked["params"]["items"],
            json!([{"item": "meetings", "product": "alpha"}])
        );
        assert_eq!(phase(&t, cx), "review");
        assert!(cx.debug_bounds("clear-plan").is_some(), "the plan shows");

        press(cx, "clear-delete");
        assert_eq!(phase(&t, cx), "confirm");
        let plan = reviewed(&t, cx).plan;
        assert_eq!(
            confirm_line(&plan),
            "41 rows and 1 files or folders go (2.0 KB). A backup runs first. After it, only that backup brings them back."
        );

        // The question has "Keep it" first, and Esc keeps the data too.
        keys(cx, "escape");
        assert_eq!(phase(&t, cx), "review");
        press(cx, "clear-delete");
        // Yes sends the items and the id of the plan that the owner saw.
        let seen = reviewed(&t, cx);
        keys(cx, "tab tab enter");
        assert_eq!(phase(&t, cx), "working");
        let del = request_after(&mut t, "data.clear");
        assert_eq!(del["params"]["plan_id"], "plan-1");
        assert_eq!(del["params"]["items"], asked["params"]["items"]);
        let backup = "/data/root/backups/agentsi-2026-11-07.db";
        let done: DataClearResult = serde_json::from_value(json!({
            "backup": backup, "rows": 41, "files": 0, "bytes": 2048,
            "registry_removed": [],
            "failed": [{"path": "workspace/alpha/audio/m1", "error": "denied"}]}))
        .unwrap();
        t.screen
            .update(cx, |s, cx| s.finish_delete(seen, Ok(done), cx));
        draw(cx);
        assert_eq!(phase(&t, cx), "done");
        assert!(
            cx.debug_bounds("clear-backup").is_some(),
            "the backup path shows"
        );
        assert!(
            cx.debug_bounds("clear-failed").is_some(),
            "the file that stayed shows"
        );
        let shown = t.screen.read_with(cx, |s, _| match &s.clear.phase {
            Phase::Done(d) => d.backup.clone(),
            _ => String::new(),
        });
        assert_eq!(shown, backup);
        // The section reads the size again.
        request_after(&mut t, "data.clear_plan");
    }

    #[gpui::test]
    fn a_change_after_the_review_drops_the_plan_and_a_refusal_keeps_it(cx: &mut TestAppContext) {
        let (mut t, cx) = setup(cx, None);
        t.open(cx, crate::screens::settings::Section::Data);
        with_products(&t, cx);
        draw(cx);
        review(&mut t, cx, "clear-check:logs", 0);

        // A busy product: the delete is refused, nothing went, and the plan holds.
        press(cx, "clear-delete");
        let seen = reviewed(&t, cx);
        keys(cx, "tab tab enter");
        request_after(&mut t, "data.clear");
        t.screen.update(cx, |s, cx| {
            s.finish_delete(
                seen,
                Err(rpc_error(
                    "busy",
                    "Running work blocks the delete: terminal t1.",
                )),
                cx,
            )
        });
        draw(cx);
        assert_eq!(phase(&t, cx), "review");
        assert!(cx.debug_bounds("clear-error").is_some());

        // A plan that no longer matches needs a new review.
        press(cx, "clear-delete");
        let seen = reviewed(&t, cx);
        keys(cx, "tab tab enter");
        request_after(&mut t, "data.clear");
        t.screen.update(cx, |s, cx| {
            s.finish_delete(
                seen,
                Err(rpc_error(
                    "plan_changed",
                    "The data changed since the plan.",
                )),
                cx,
            )
        });
        draw(cx);
        assert_eq!(phase(&t, cx), "select");

        // A new choice drops a shown plan, and Delete is off again.
        review(&mut t, cx, "clear-check:backups", 0);
        assert_eq!(phase(&t, cx), "review");
        press(cx, "clear-check:stories");
        assert_eq!(phase(&t, cx), "select");
        assert!(
            cx.debug_bounds("clear-delete").is_none(),
            "Delete is gone again"
        );
        assert!(quiet(&mut t), "no delete was sent");
    }

    /// True when the screen sent nothing more.
    fn quiet(t: &mut Setup) -> bool {
        t.core_end.set_nonblocking(true).unwrap();
        loop {
            match agentsi_proto::frame::read_frame(&mut t.core_end)
                .ok()
                .flatten()
            {
                None => return true,
                Some(f) => {
                    let v: Value = serde_json::from_slice(&f.payload).unwrap();
                    if v["method"] == "data.clear" {
                        return false;
                    }
                }
            }
        }
    }

    #[gpui::test]
    fn the_palette_entry_opens_the_data_section_and_a_product_selects_its_row(
        cx: &mut TestAppContext,
    ) {
        let (t, cx) = setup(cx, None);
        t.open(cx, crate::screens::settings::Section::You);
        with_products(&t, cx);
        draw(cx);
        assert!(
            cx.debug_bounds("clear-section").is_none(),
            "another section shows alone"
        );
        t.screen
            .update(cx, |s, cx| s.reveal_data(Some("beta".into()), cx));
        draw(cx);
        assert!(cx.debug_bounds("clear-section").is_some());
        assert!(cx.debug_bounds("clear-product:product").is_some());
        let (checked, choice) = t
            .screen
            .read_with(cx, |s, cx| (s.clear.checked.clone(), s.product_of(0, cx)));
        assert_eq!(checked, [ClearKind::Product]);
        assert_eq!(choice.as_deref(), Some("beta"));
    }
}
