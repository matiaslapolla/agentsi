//! The panes: the tools outside the dock (Products, Files, Alerts, Agents, Meetings and
//! Tickets), in pane stacks in three columns: left, right and bottom.
//!
//! A column holds pane stacks. A stack holds one or more panes as tabs, with one pane in front.
//! A hidden pane keeps its place in its stack and takes no room. A stack with no open pane takes
//! no room, and a column with no open pane takes no width, or no height for the bottom column.
//! Each shown stack has a share of the length of its column: of the height in a side column, of
//! the width in the bottom column. The panes are global: each space shows the same columns.
//! `layout.json` keeps them in `panes`.

use std::collections::{BTreeMap, BTreeSet};

use agentsi_ui::tokens::control;
use gpui_kit::Pixels;
use serde::{Deserialize, Serialize};

/// One tool outside the dock. Agents and Meetings show an empty state until their
/// specs fill them: each new pane adds its content view in `shell/pane_actions.rs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PaneKind {
    Products,
    Files,
    Alerts,
    Agents,
    Meetings,
    Tickets,
}

impl PaneKind {
    /// The order of the toggles in the pane bar.
    pub const ALL: [PaneKind; 6] = [
        PaneKind::Products,
        PaneKind::Files,
        PaneKind::Alerts,
        PaneKind::Agents,
        PaneKind::Meetings,
        PaneKind::Tickets,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            PaneKind::Products => "Products",
            PaneKind::Files => "Files",
            PaneKind::Alerts => "Alerts",
            PaneKind::Agents => "Agents",
            PaneKind::Meetings => "Meetings",
            PaneKind::Tickets => "Tickets",
        }
    }

    /// The id of its key in `keys.toml`, for a pane with a key.
    pub const fn key_id(self) -> Option<&'static str> {
        match self {
            PaneKind::Products => Some("toggle-products"),
            PaneKind::Files => Some("toggle-files"),
            PaneKind::Alerts => Some("toggle-alerts"),
            PaneKind::Tickets => Some("toggle-tickets"),
            PaneKind::Agents | PaneKind::Meetings => None,
        }
    }

    /// The test selectors of a pane use this word.
    pub const fn word(self) -> &'static str {
        match self {
            PaneKind::Products => "products",
            PaneKind::Files => "files",
            PaneKind::Alerts => "alerts",
            PaneKind::Agents => "agents",
            PaneKind::Meetings => "meetings",
            PaneKind::Tickets => "tickets",
        }
    }
}

/// A column of pane stacks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Left,
    Right,
    /// Under the dock, between the left and the right column. Its stacks stand side by side.
    Bottom,
}

impl Side {
    pub const ALL: [Side; 3] = [Side::Left, Side::Right, Side::Bottom];

    pub const fn word(self) -> &'static str {
        match self {
            Side::Left => "left",
            Side::Right => "right",
            Side::Bottom => "bottom",
        }
    }
}

/// One stack in `layout.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StackSave {
    pub column: Side,
    /// Its share of the length of its column, against the other shown stacks there.
    #[serde(default)]
    pub share: f32,
    /// Its panes as tabs, in order. A pane that does not read is dropped.
    #[serde(deserialize_with = "readable")]
    pub panes: Vec<PaneKind>,
    /// A front that does not read, or is not in `panes`, reads as the first pane.
    #[serde(default, deserialize_with = "lenient")]
    pub front: Option<PaneKind>,
}

/// One folder of a pane in `layout.json`: a name, the open state, and the keys of its items.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderSave {
    pub name: String,
    #[serde(default)]
    pub open: bool,
    #[serde(default)]
    pub items: Vec<String>,
}

/// A section of the Tickets pane, a folder that the owner opens and closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TicketsSection {
    Tickets,
    Planning,
}

/// The field `panes` of `layout.json`. A stack or a value that does not read is dropped, and
/// `Panes::load` fills its default: a file of a newer app, or one edited by hand, must not cost
/// the spaces of the rest of the file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PanesSave {
    /// The stacks of each column, the left column first, each column in its order.
    #[serde(default, deserialize_with = "readable")]
    pub stacks: Vec<StackSave>,
    #[serde(default, deserialize_with = "readable")]
    pub open: Vec<PaneKind>,
    /// The widths of the side columns and the height of the bottom column, in px. A missing
    /// value reads as 0, which `load` resets.
    #[serde(default)]
    pub left_width: f32,
    #[serde(default)]
    pub right_width: f32,
    #[serde(default)]
    pub bottom_height: f32,
    /// The panes that "Toggle all panes" hid, to show again.
    #[serde(
        default,
        deserialize_with = "readable",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub stashed: Vec<PaneKind>,
    /// The folders of the Products pane, by `look::key` of their product.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub folders: BTreeMap<String, Vec<FolderSave>>,
    /// The sections of the Tickets pane that the owner closed.
    #[serde(
        default,
        deserialize_with = "readable",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub tickets_closed: Vec<TicketsSection>,
}

/// The items of a list that read as `T`.
fn readable<'de, D, T>(d: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    let values = Vec::<serde_json::Value>::deserialize(d)?;
    Ok(values
        .into_iter()
        .filter_map(|v| serde_json::from_value(v).ok())
        .collect())
}

/// A value that reads as `T`, or `None`.
fn lenient<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    let value = Option::<serde_json::Value>::deserialize(d)?;
    Ok(value.and_then(|v| serde_json::from_value(v).ok()))
}

/// The field `panes` of `layout.json`, or `None` when it does not read at all.
pub fn read_saved<'de, D>(d: D) -> Result<Option<PanesSave>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    lenient(d)
}

/// The largest share that a file can give a stack. A larger one, or one that is not a positive
/// number, reads as 1: the sum of the shares of a column must stay finite.
const SHARE_MAX: f32 = 1e4;

#[derive(Clone, Debug, PartialEq)]
struct Stack {
    side: Side,
    share: f32,
    /// Never empty.
    panes: Vec<PaneKind>,
    front: PaneKind,
}

/// A stack as the window shows it: its open panes as tabs, the one in front, and its share.
#[derive(Clone, Debug, PartialEq)]
pub struct ShownStack {
    pub tabs: Vec<PaneKind>,
    pub front: PaneKind,
    pub share: f32,
}

/// Where a dragged pane drops.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drop {
    /// Into the stack that holds this pane, as a tab in front.
    Join(PaneKind),
    /// Into a new stack in column `side`: before the stack that holds `before`, or at the end of
    /// the column for `None`.
    Split {
        side: Side,
        before: Option<PaneKind>,
    },
}

/// A point of a pane drag inside a column, in px from the start of the column: `along` the axis
/// of its stacks (down a side column, right in the bottom column), and `across` it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pointer {
    pub along: f32,
    pub across: f32,
}

/// The places, sizes and open state of the panes.
#[derive(Clone, Debug, PartialEq)]
pub struct Panes {
    /// Each pane in one stack. The stacks of a column keep the order of this list, and the
    /// list keeps the order of `Side::ALL`.
    stacks: Vec<Stack>,
    open: BTreeSet<PaneKind>,
    left: f32,
    right: f32,
    bottom: f32,
    stashed: Vec<PaneKind>,
}

impl Default for Panes {
    /// Products open on the left with Files hidden in its stack. Alerts and Agents hidden in
    /// one stack on the right, Meetings and Tickets hidden on the right. The bottom is empty.
    fn default() -> Panes {
        let stack = |side, panes: &[PaneKind]| Stack {
            side,
            share: 1.,
            panes: panes.to_vec(),
            front: panes[0],
        };
        let width = f32::from(control::PANE_COLUMN_WIDTH);
        Panes {
            stacks: vec![
                stack(Side::Left, &[PaneKind::Products, PaneKind::Files]),
                stack(Side::Right, &[PaneKind::Alerts, PaneKind::Agents]),
                stack(Side::Right, &[PaneKind::Meetings]),
                stack(Side::Right, &[PaneKind::Tickets]),
            ],
            open: BTreeSet::from([PaneKind::Products]),
            left: width,
            right: width,
            bottom: f32::from(control::PANE_BOTTOM_HEIGHT),
            stashed: Vec::new(),
        }
    }
}

/// The width of a side column in a window `window` px wide: between `PANE_COLUMN_MIN` and
/// `PANE_COLUMN_MAX` of the window. A window too narrow for both gives the half.
pub fn clamp_width(width: f32, window: f32) -> f32 {
    let max = window * control::PANE_COLUMN_MAX;
    width.max(f32::from(control::PANE_COLUMN_MIN)).min(max)
}

/// The height of the bottom column in a window `window` px high: between `PANE_MIN_HEIGHT`
/// and `PANE_BOTTOM_MAX` of the window. A window too low for both gives the half.
pub fn clamp_height(height: f32, window: f32) -> f32 {
    let max = window * control::PANE_BOTTOM_MAX;
    height.max(f32::from(control::PANE_MIN_HEIGHT)).min(max)
}

/// A size of the file, or `default` when it is not a positive number.
fn size_or(value: f32, default: Pixels) -> f32 {
    if value.is_finite() && value > 0. {
        value
    } else {
        f32::from(default)
    }
}

impl Panes {
    /// The panes of the file. A pane that the file lacks gets its place of the default, hidden:
    /// in the stack of a pane that shares its default stack, else in a new stack.
    pub fn load(saved: Option<&PanesSave>) -> Panes {
        let Some(saved) = saved else {
            return Panes::default();
        };
        let mut stacks: Vec<Stack> = Vec::new();
        let mut seen = BTreeSet::new();
        for s in &saved.stacks {
            let panes: Vec<PaneKind> = s
                .panes
                .iter()
                .copied()
                .filter(|k| seen.insert(*k))
                .collect();
            let Some(&first) = panes.first() else {
                continue;
            };
            stacks.push(Stack {
                side: s.column,
                share: if s.share > 0. && s.share <= SHARE_MAX {
                    s.share
                } else {
                    1.
                },
                front: s.front.filter(|f| panes.contains(f)).unwrap_or(first),
                panes,
            });
        }
        for d in Panes::default().stacks {
            let missing: Vec<PaneKind> = d
                .panes
                .iter()
                .copied()
                .filter(|k| !seen.contains(k))
                .collect();
            for kind in missing {
                let partner = stacks
                    .iter()
                    .position(|s| s.panes.iter().any(|k| d.panes.contains(k)));
                match partner {
                    Some(i) => stacks[i].panes.push(kind),
                    None => stacks.push(Stack {
                        panes: vec![kind],
                        front: kind,
                        ..d.clone()
                    }),
                }
                seen.insert(kind);
            }
        }
        stacks.sort_by_key(|s| s.side as u8);
        let mut stashed = saved.stashed.clone();
        stashed.dedup();
        Panes {
            stacks,
            open: saved.open.iter().copied().collect(),
            left: size_or(saved.left_width, control::PANE_COLUMN_WIDTH),
            right: size_or(saved.right_width, control::PANE_COLUMN_WIDTH),
            bottom: size_or(saved.bottom_height, control::PANE_BOTTOM_HEIGHT),
            stashed,
        }
    }

    /// The panes for `layout.json`. The folders and the sections of the panes are not part of
    /// the panes: the caller adds them.
    pub fn save(&self) -> PanesSave {
        PanesSave {
            stacks: self
                .stacks
                .iter()
                .map(|s| StackSave {
                    column: s.side,
                    share: s.share,
                    panes: s.panes.clone(),
                    front: Some(s.front),
                })
                .collect(),
            open: self.open.iter().copied().collect(),
            left_width: self.left,
            right_width: self.right,
            bottom_height: self.bottom,
            stashed: self.stashed.clone(),
            ..PanesSave::default()
        }
    }

    fn stack_of(&self, kind: PaneKind) -> usize {
        self.stacks
            .iter()
            .position(|s| s.panes.contains(&kind))
            .expect("each pane is in a stack")
    }

    /// The open panes of stack `i`, in tab order.
    fn tabs(&self, i: usize) -> Vec<PaneKind> {
        self.stacks[i]
            .panes
            .iter()
            .copied()
            .filter(|k| self.open.contains(k))
            .collect()
    }

    /// The stacks of a column with an open pane, in order.
    fn shown(&self, side: Side) -> Vec<usize> {
        (0..self.stacks.len())
            .filter(|i| self.stacks[*i].side == side && !self.tabs(*i).is_empty())
            .collect()
    }

    fn shown_stack(&self, i: usize) -> ShownStack {
        let tabs = self.tabs(i);
        let s = &self.stacks[i];
        let front = if tabs.contains(&s.front) {
            s.front
        } else {
            tabs[0]
        };
        ShownStack {
            tabs,
            front,
            share: s.share,
        }
    }

    pub fn is_open(&self, kind: PaneKind) -> bool {
        self.open.contains(&kind)
    }

    pub fn side(&self, kind: PaneKind) -> Side {
        self.stacks[self.stack_of(kind)].side
    }

    /// The open panes: each column in the order of `Side::ALL`, each stack in its order, each
    /// stack in tab order.
    pub fn open(&self) -> Vec<PaneKind> {
        (0..self.stacks.len()).flat_map(|i| self.tabs(i)).collect()
    }

    /// True when `kind` is open and in front of its stack: the window draws its content.
    pub fn is_shown(&self, kind: PaneKind) -> bool {
        self.is_open(kind) && self.shown_stack(self.stack_of(kind)).front == kind
    }

    /// The shown stacks of a column, in order.
    pub fn column(&self, side: Side) -> Vec<ShownStack> {
        self.shown(side)
            .into_iter()
            .map(|i| self.shown_stack(i))
            .collect()
    }

    /// The size that the owner gave the column, before the clamp to the window: the width of a
    /// side column, the height of the bottom column.
    pub fn size(&self, side: Side) -> f32 {
        match side {
            Side::Left => self.left,
            Side::Right => self.right,
            Side::Bottom => self.bottom,
        }
    }

    fn size_mut(&mut self, side: Side) -> &mut f32 {
        match side {
            Side::Left => &mut self.left,
            Side::Right => &mut self.right,
            Side::Bottom => &mut self.bottom,
        }
    }

    /// The width that a column takes in a window `window` px wide: 0 for a side column with no
    /// open pane. When the two side columns would leave the dock less than `DOCK_MIN_WIDTH`,
    /// both get narrower in the same ratio. The bottom column takes the width between them.
    pub fn shown_width(&self, side: Side, window: Pixels) -> Pixels {
        let window = f32::from(window);
        let clamped = |s: Side| {
            if self.shown(s).is_empty() {
                0.
            } else {
                clamp_width(self.size(s), window)
            }
        };
        let both = clamped(Side::Left) + clamped(Side::Right);
        let room = (window - f32::from(control::DOCK_MIN_WIDTH)).max(0.);
        let fit = |own: f32| if both > room { own * room / both } else { own };
        Pixels::from(match side {
            Side::Bottom => window - fit(both),
            s => fit(clamped(s)),
        })
    }

    /// The height that the bottom column takes in a window `window` px high: 0 with no open
    /// pane there.
    pub fn shown_height(&self, window: Pixels) -> Pixels {
        if self.shown(Side::Bottom).is_empty() {
            return Pixels::ZERO;
        }
        Pixels::from(clamp_height(self.bottom, f32::from(window)))
    }

    /// Opens or hides a pane. An opened pane comes to the front of its stack. Returns false
    /// when nothing changed.
    pub fn set_open(&mut self, kind: PaneKind, open: bool) -> bool {
        if !open {
            return self.open.remove(&kind);
        }
        let added = self.open.insert(kind);
        self.bring_to_front(kind) || added
    }

    /// Puts an open pane in front of its stack. Returns false when nothing changed.
    pub fn bring_to_front(&mut self, kind: PaneKind) -> bool {
        if !self.is_open(kind) {
            return false;
        }
        let i = self.stack_of(kind);
        let was = self.shown_stack(i).front;
        self.stacks[i].front = kind;
        was != kind
    }

    pub fn toggle(&mut self, kind: PaneKind) {
        let open = !self.is_open(kind);
        self.set_open(kind, open);
    }

    /// Hides each open pane and keeps them. With no open pane it shows the kept panes again,
    /// or Products when none is kept.
    pub fn toggle_all(&mut self) {
        let open = self.open();
        if !open.is_empty() {
            self.open.clear();
            self.stashed = open;
            return;
        }
        let back = std::mem::take(&mut self.stashed);
        if back.is_empty() {
            self.set_open(PaneKind::Products, true);
        }
        for k in back {
            self.open.insert(k);
        }
    }

    /// Sets the size of a column from the size of the window: the width of a side column from
    /// the window width, the height of the bottom column from the window height. Returns false
    /// when it stays.
    pub fn set_size(&mut self, side: Side, size: f32, window: f32) -> bool {
        let size = match side {
            Side::Bottom => clamp_height(size, window),
            _ => clamp_width(size, window),
        };
        self.put_size(side, size)
    }

    fn put_size(&mut self, side: Side, size: f32) -> bool {
        let slot = self.size_mut(side);
        if *slot == size {
            return false;
        }
        *slot = size;
        true
    }

    /// The double click on the edge of a column: back to the first size.
    pub fn reset_size(&mut self, side: Side) -> bool {
        let first = match side {
            Side::Bottom => control::PANE_BOTTOM_HEIGHT,
            _ => control::PANE_COLUMN_WIDTH,
        };
        self.put_size(side, f32::from(first))
    }

    /// The smallest length of a stack along its column.
    fn min_length(side: Side) -> f32 {
        f32::from(match side {
            Side::Bottom => control::PANE_COLUMN_MIN,
            _ => control::PANE_MIN_HEIGHT,
        })
    }

    /// The lengths of the shown stacks of a column `length` px long, in order: heights in a
    /// side column, widths in the bottom column.
    pub fn lengths(&self, side: Side, length: f32) -> Vec<f32> {
        let shown = self.shown(side);
        let total: f32 = shown.iter().map(|i| self.stacks[*i].share).sum();
        shown
            .iter()
            .map(|i| self.stacks[*i].share / total * length)
            .collect()
    }

    /// Moves the edge after the shown stack `n` of a column to `at` px from the start of the
    /// column. The stacks on both sides of the edge share their length, and each keeps its
    /// minimum. Returns false when nothing changed.
    pub fn drag_split(&mut self, side: Side, n: usize, at: f32, length: f32) -> bool {
        let shown = self.shown(side);
        let lengths = self.lengths(side, length);
        let (Some(&first), Some(&second)) = (lengths.get(n), lengths.get(n + 1)) else {
            return false;
        };
        let min = Self::min_length(side);
        let pair = first + second;
        if pair < 2. * min {
            return false;
        }
        let start: f32 = lengths[..n].iter().sum();
        let new_first = (at - start).max(min).min(pair - min);
        if (new_first - first).abs() < f32::EPSILON {
            return false;
        }
        let total: f32 = shown.iter().map(|i| self.stacks[*i].share).sum();
        let per_px = total / length;
        self.stacks[shown[n]].share = new_first * per_px;
        self.stacks[shown[n + 1]].share = (pair - new_first) * per_px;
        true
    }

    /// Where a pane dragged to `at` in the column `side`, `length` px long, drops. The header
    /// of a stack, `header` px from the start of the stack across a side column and from the
    /// top of the bottom column, joins that stack. Elsewhere the pane goes into a new stack
    /// before the first shown stack whose middle is past `at`. A stack that holds only the
    /// dragged pane does not count.
    pub fn place_at(
        &self,
        moved: PaneKind,
        side: Side,
        at: Pointer,
        length: f32,
        header: f32,
    ) -> Drop {
        let mut start = 0.;
        for (i, l) in self.shown(side).into_iter().zip(self.lengths(side, length)) {
            let stack = self.shown_stack(i);
            if at.along >= start && at.along < start + l {
                let on_header = match side {
                    Side::Bottom => at.across < header,
                    _ => at.along - start < header,
                };
                if on_header {
                    return Drop::Join(stack.front);
                }
            }
            if stack.tabs != [moved] && at.along < start + l / 2. {
                return Drop::Split {
                    side,
                    before: Some(stack.front),
                };
            }
            start += l;
        }
        Drop::Split { side, before: None }
    }

    /// The next shown stack after stack `i` in its column.
    fn next_shown(&self, i: usize) -> Option<usize> {
        let side = self.stacks[i].side;
        self.shown(side).into_iter().find(|j| *j > i)
    }

    /// True when a drop at `drop` leaves `moved` where it is.
    pub fn is_same_place(&self, moved: PaneKind, drop: Drop) -> bool {
        let own = self.stack_of(moved);
        match drop {
            Drop::Join(k) => self.stack_of(k) == own,
            Drop::Split { side, before } => {
                if self.stacks[own].side != side || self.tabs(own) != [moved] {
                    return false;
                }
                match before {
                    Some(b) => {
                        let at = self.stack_of(b);
                        at == own || Some(at) == self.next_shown(own)
                    }
                    None => self.next_shown(own).is_none(),
                }
            }
        }
    }

    /// A pane other than `moved` in the stack of `kind`, to find that stack after `moved`
    /// leaves it.
    fn anchor(&self, kind: PaneKind, moved: PaneKind) -> Option<PaneKind> {
        self.stacks[self.stack_of(kind)]
            .panes
            .iter()
            .copied()
            .find(|k| *k != moved)
    }

    /// Puts `moved` at `drop`, open and in front. Returns false when it was there already.
    pub fn move_to(&mut self, moved: PaneKind, drop: Drop) -> bool {
        if self.is_same_place(moved, drop) {
            return false;
        }
        let target = match drop {
            Drop::Join(k) => Some(k),
            Drop::Split { before, .. } => before,
        };
        let anchor = match target {
            Some(k) => match self.anchor(k, moved) {
                Some(a) => Some(a),
                None => return false,
            },
            None => None,
        };
        let own = self.stack_of(moved);
        self.stacks[own].panes.retain(|k| *k != moved);
        if self.stacks[own].panes.is_empty() {
            self.stacks.remove(own);
        } else if self.stacks[own].front == moved {
            self.stacks[own].front = self.stacks[own].panes[0];
        }
        self.open.insert(moved);
        match drop {
            Drop::Join(_) => {
                let i = self.stack_of(anchor.expect("a join has a target"));
                self.stacks[i].panes.push(moved);
                self.stacks[i].front = moved;
            }
            Drop::Split { side, .. } => {
                // A new stack takes the mean share of its column, so it does not crush or fill
                // the column.
                let shown = self.shown(side);
                let share = if shown.is_empty() {
                    1.
                } else {
                    shown.iter().map(|i| self.stacks[*i].share).sum::<f32>() / shown.len() as f32
                };
                let at = match anchor {
                    Some(a) => self.stack_of(a),
                    None => self
                        .stacks
                        .iter()
                        .rposition(|s| s.side == side)
                        .map_or(self.stacks.len(), |i| i + 1),
                };
                self.stacks.insert(
                    at,
                    Stack {
                        side,
                        share,
                        panes: vec![moved],
                        front: moved,
                    },
                );
                self.stacks.sort_by_key(|s| s.side as u8);
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Drop, PaneKind, Panes, PanesSave, Pointer, ShownStack, Side, TicketsSection, clamp_width,
    };
    use agentsi_ui::tokens::control;

    const P: PaneKind = PaneKind::Products;
    const F: PaneKind = PaneKind::Files;
    const A: PaneKind = PaneKind::Alerts;
    const G: PaneKind = PaneKind::Agents;
    const M: PaneKind = PaneKind::Meetings;
    const T: PaneKind = PaneKind::Tickets;

    fn split(side: Side, before: Option<PaneKind>) -> Drop {
        Drop::Split { side, before }
    }

    fn stack(tabs: &[PaneKind], front: PaneKind, share: f32) -> ShownStack {
        ShownStack {
            tabs: tabs.to_vec(),
            front,
            share,
        }
    }

    /// The fronts of the shown stacks of a column.
    fn fronts(p: &Panes, side: Side) -> Vec<PaneKind> {
        p.column(side).into_iter().map(|s| s.front).collect()
    }

    #[test]
    fn the_default_has_products_with_files_hidden_on_the_left_and_an_empty_bottom() {
        let p = Panes::default();
        assert_eq!(p.open(), [P]);
        assert_eq!(p.column(Side::Left), [stack(&[P], P, 1.)]);
        assert!(p.column(Side::Right).is_empty());
        assert!(p.column(Side::Bottom).is_empty());
        assert_eq!(p.side(F), Side::Left);
        for k in [A, G, M, T] {
            assert_eq!(p.side(k), Side::Right, "{k:?}");
            assert!(!p.is_open(k));
        }
        assert_eq!(
            p.shown_height(gpui_kit::Pixels::from(820.)),
            gpui_kit::Pixels::ZERO,
            "the empty bottom takes no height"
        );
        let mut both = p.clone();
        both.set_open(A, true);
        both.set_open(G, true);
        assert_eq!(both.column(Side::Right), [stack(&[A, G], G, 1.)]);
    }

    #[test]
    fn each_pane_drops_into_each_column() {
        for kind in PaneKind::ALL {
            for side in Side::ALL {
                let mut p = Panes::default();
                p.set_open(kind, true);
                p.move_to(kind, split(side, None));
                assert_eq!(p.side(kind), side, "{kind:?} to {side:?}");
                assert!(p.is_shown(kind), "{kind:?} to {side:?}");
                assert_eq!(fronts(&p, side).last(), Some(&kind), "{kind:?} to {side:?}");
                for s in Side::ALL {
                    assert!(p.column(s).iter().all(|st| st.share == 1.));
                }
            }
        }
    }

    #[test]
    fn two_panes_join_a_stack_and_split_again_with_their_order_and_shares() {
        let mut p = Panes::default();
        assert!(p.set_open(F, true));
        assert_eq!(p.column(Side::Left), [stack(&[P, F], F, 1.)]);
        assert!(p.bring_to_front(P));
        assert!(!p.bring_to_front(P));

        assert!(p.move_to(F, split(Side::Left, None)));
        assert_eq!(
            p.column(Side::Left),
            [stack(&[P], P, 1.), stack(&[F], F, 1.)]
        );
        assert!(p.drag_split(Side::Left, 0, 200., 600.));
        assert_eq!(p.lengths(Side::Left, 600.), [200., 400.]);

        assert!(p.move_to(F, Drop::Join(P)));
        assert_eq!(p.column(Side::Left).len(), 1);
        assert_eq!(p.column(Side::Left)[0].tabs, [P, F]);
        assert_eq!(p.column(Side::Left)[0].front, F);

        assert!(p.move_to(F, split(Side::Left, Some(P))));
        assert_eq!(fronts(&p, Side::Left), [F, P], "Files above Products");

        // Alerts joins the stack of Products, and the right column empties.
        p.set_open(A, true);
        assert!(p.move_to(A, Drop::Join(P)));
        assert_eq!(p.column(Side::Left)[1].tabs, [P, A]);
        assert!(p.column(Side::Right).is_empty());
        assert_eq!(p.side(G), Side::Right, "Agents keeps the stack of Alerts");

        // Two stacks in the bottom column share its width.
        assert!(p.move_to(A, split(Side::Bottom, None)));
        p.set_open(T, true);
        assert!(p.move_to(T, split(Side::Bottom, None)));
        assert_eq!(fronts(&p, Side::Bottom), [A, T]);
        assert_eq!(p.lengths(Side::Bottom, 800.), [400., 400.]);
        assert!(p.drag_split(Side::Bottom, 0, 10., 800.));
        let min = f32::from(control::PANE_COLUMN_MIN);
        let widths = p.lengths(Side::Bottom, 800.);
        assert!((widths[0] - min).abs() < 0.01, "{widths:?}");
        assert!((widths[0] + widths[1] - 800.).abs() < 0.01, "{widths:?}");
    }

    #[test]
    fn a_drop_at_its_own_place_changes_nothing() {
        let mut p = Panes::default();
        p.set_open(F, true);
        assert!(p.is_same_place(F, Drop::Join(P)));
        assert!(!p.move_to(F, Drop::Join(F)));
        p.move_to(F, split(Side::Left, None));
        assert!(p.is_same_place(F, split(Side::Left, None)));
        assert!(p.is_same_place(P, split(Side::Left, Some(F))));
        assert!(p.is_same_place(P, split(Side::Left, Some(P))));
        assert!(!p.is_same_place(P, split(Side::Right, None)));
        let before = p.clone();
        assert!(!p.move_to(P, split(Side::Left, Some(F))));
        assert_eq!(p, before);
    }

    #[test]
    fn the_pointer_joins_on_a_header_and_splits_elsewhere() {
        let mut p = Panes::default();
        p.set_open(F, true);
        p.move_to(F, split(Side::Left, None));
        p.set_open(A, true);
        let at = |along, across| Pointer { along, across };
        // Products takes 0 to 300 px, Files 300 to 600 px. A header is 28 px.
        assert_eq!(
            p.place_at(A, Side::Left, at(10., 0.), 600., 28.),
            Drop::Join(P)
        );
        assert_eq!(
            p.place_at(A, Side::Left, at(310., 0.), 600., 28.),
            Drop::Join(F)
        );
        assert_eq!(
            p.place_at(A, Side::Left, at(100., 0.), 600., 28.),
            split(Side::Left, Some(P))
        );
        assert_eq!(
            p.place_at(A, Side::Left, at(200., 0.), 600., 28.),
            split(Side::Left, Some(F))
        );
        assert_eq!(
            p.place_at(A, Side::Left, at(500., 0.), 600., 28.),
            split(Side::Left, None)
        );
        assert_eq!(
            p.place_at(A, Side::Right, at(100., 0.), 600., 28.),
            split(Side::Right, None),
            "a stack of the dragged pane alone does not count"
        );
        // In the bottom column the header is at the top, across the column.
        p.move_to(A, split(Side::Bottom, None));
        p.set_open(T, true);
        assert_eq!(
            p.place_at(T, Side::Bottom, at(100., 10.), 800., 28.),
            Drop::Join(A)
        );
        assert_eq!(
            p.place_at(T, Side::Bottom, at(100., 100.), 800., 28.),
            split(Side::Bottom, Some(A))
        );
        assert_eq!(
            p.place_at(T, Side::Bottom, at(700., 100.), 800., 28.),
            split(Side::Bottom, None)
        );
    }

    #[test]
    fn toggle_all_hides_the_open_panes_and_shows_the_same_ones_again() {
        let mut p = Panes::default();
        p.set_open(A, true);
        p.toggle_all();
        assert!(p.open().is_empty());
        p.toggle_all();
        assert_eq!(p.open(), [P, A]);
        // A pane opened by hand in between is what the next use hides.
        p.toggle_all();
        p.toggle(F);
        p.toggle_all();
        assert!(p.open().is_empty());
        p.toggle_all();
        assert_eq!(p.open(), [F]);
    }

    #[test]
    fn a_side_column_stays_between_its_minimum_and_half_the_window() {
        let mut p = Panes::default();
        p.set_size(Side::Left, 40., 1280.);
        assert_eq!(p.size(Side::Left), 180.);
        p.set_size(Side::Left, 900., 1280.);
        assert_eq!(p.size(Side::Left), 640.);
        assert_eq!(
            clamp_width(248., 300.),
            150.,
            "a narrow window gives the half"
        );
        assert!(p.reset_size(Side::Left));
        assert_eq!(p.size(Side::Left), 248.);
        assert!(!p.reset_size(Side::Left));
        p.toggle(P);
        assert_eq!(
            p.shown_width(Side::Left, gpui_kit::Pixels::from(1280.)),
            gpui_kit::Pixels::ZERO,
            "a column with no open pane takes no width"
        );
    }

    #[test]
    fn the_bottom_column_stays_between_its_minimum_and_half_the_window() {
        let window = gpui_kit::Pixels::from(820.);
        let mut p = Panes::default();
        p.set_open(A, true);
        p.move_to(A, split(Side::Bottom, None));
        assert_eq!(p.shown_height(window), control::PANE_BOTTOM_HEIGHT);
        p.set_size(Side::Bottom, 900., 820.);
        assert_eq!(p.size(Side::Bottom), 410.);
        p.set_size(Side::Bottom, 10., 820.);
        assert_eq!(p.size(Side::Bottom), f32::from(control::PANE_MIN_HEIGHT));
        assert!(p.reset_size(Side::Bottom));
        assert_eq!(p.shown_height(window), control::PANE_BOTTOM_HEIGHT);
        // The saved height is kept, and a lower window clamps it at draw time.
        p.set_size(Side::Bottom, 400., 820.);
        assert_eq!(
            p.shown_height(gpui_kit::Pixels::from(600.)),
            gpui_kit::Pixels::from(300.)
        );
    }

    #[test]
    fn two_wide_columns_leave_the_dock_its_minimum_width() {
        let window = gpui_kit::Pixels::from(1280.);
        let mut p = Panes::default();
        p.set_open(A, true);
        p.set_size(Side::Left, 640., 1280.);
        p.set_size(Side::Right, 640., 1280.);
        let (l, r) = (
            p.shown_width(Side::Left, window),
            p.shown_width(Side::Right, window),
        );
        assert_eq!(l, r, "both columns give up the same ratio");
        assert_eq!(window - l - r, control::DOCK_MIN_WIDTH);
        assert_eq!(p.shown_width(Side::Bottom, window), control::DOCK_MIN_WIDTH);
        let narrow = gpui_kit::Pixels::from(300.);
        let both = p.shown_width(Side::Left, narrow) + p.shown_width(Side::Right, narrow);
        assert_eq!(narrow - both, control::DOCK_MIN_WIDTH);
    }

    #[test]
    fn a_stack_or_a_value_that_does_not_read_is_dropped_and_the_file_still_reads() {
        let text = r#"{"version":4,"spaces":{},"panes":{
            "stacks":[
                {"column":"left","share":1,"panes":["git"],"front":"git"},
                {"column":"middle","share":1,"panes":["files"],"front":"files"},
                {"column":"right","share":2,"panes":["git","products"],"front":"git"}
            ],
            "open":["products","git"],
            "stashed":["git","files"]
        }}"#;
        let layout: crate::layout::Layout = serde_json::from_str(text).expect("the file reads");
        let saved = layout.panes.expect("the panes read");
        assert_eq!(saved.stacks.len(), 2, "the stack of an unknown column goes");
        assert_eq!(saved.open, [P]);
        assert_eq!(saved.stashed, [F]);
        let p = Panes::load(Some(&saved));
        assert_eq!(p.column(Side::Right), [stack(&[P], P, 2.)]);
        assert!(p.column(Side::Left).is_empty());
        assert_eq!(p.side(F), Side::Right, "Files joins the stack of Products");
        assert_eq!(p.size(Side::Left), f32::from(control::PANE_COLUMN_WIDTH));
        assert_eq!(p.size(Side::Bottom), f32::from(control::PANE_BOTTOM_HEIGHT));

        let text = r#"{"version":4,"panes":"newer"}"#;
        let layout: crate::layout::Layout = serde_json::from_str(text).expect("the file reads");
        assert_eq!(layout.panes, None);
    }

    #[test]
    fn a_huge_share_reads_as_one_so_the_sum_stays_finite() {
        let mut saved = Panes::default().save();
        for s in &mut saved.stacks {
            s.share = 3e38;
            s.column = Side::Left;
        }
        saved.open = vec![P, A, M];
        let mut p = Panes::load(Some(&saved));
        assert!(p.lengths(Side::Left, 600.).iter().all(|h| *h == 200.));
        p.move_to(A, split(Side::Right, None));
        assert!(p.save().stacks.iter().all(|s| s.share.is_finite()));
    }

    #[test]
    fn a_layout_with_the_tickets_pane_open_and_a_closed_section_round_trips() {
        let mut panes = Panes::default();
        panes.toggle(T);
        panes.move_to(T, split(Side::Bottom, None));
        let saved = PanesSave {
            tickets_closed: vec![TicketsSection::Planning],
            ..panes.save()
        };
        let json = serde_json::to_string(&saved).unwrap();
        let back: PanesSave = serde_json::from_str(&json).unwrap();
        assert_eq!(back, saved);
        let again = Panes::load(Some(&back));
        assert_eq!(again, panes);
        assert!(again.is_shown(T));
        assert_eq!(again.side(T), Side::Bottom);
    }

    #[test]
    fn a_section_that_does_not_read_is_dropped_and_none_closed_is_not_written() {
        let back: PanesSave =
            serde_json::from_str(r#"{"tickets_closed": ["planning", "board", 3]}"#).unwrap();
        assert_eq!(back.tickets_closed, [TicketsSection::Planning]);
        let json = serde_json::to_value(Panes::default().save()).unwrap();
        assert!(json.get("tickets_closed").is_none(), "{json}");
    }
}
