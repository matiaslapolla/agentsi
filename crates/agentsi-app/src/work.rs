//! The state of a terminal, a meeting, a story session or an agent, in the order in which it
//! matters.

use agentsi_ui::kit::Work;

/// When two states apply, the first one of this list wins.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WorkState {
    Blocked,
    Failed,
    Review,
    Repairing,
    Working,
    Done,
    Off,
}

impl WorkState {
    /// The word that starts the text of an alert.
    pub fn word(self) -> &'static str {
        match self {
            WorkState::Blocked => "Blocked",
            WorkState::Failed => "Failed",
            WorkState::Review => "Review",
            WorkState::Repairing => "Repairing the minutes",
            WorkState::Working => "Working",
            WorkState::Done => "Done",
            WorkState::Off => "Off",
        }
    }

    /// How the kit shows this state.
    pub fn shown(self) -> Work {
        match self {
            WorkState::Blocked | WorkState::Review => Work::NeedsYou,
            WorkState::Failed => Work::Failed,
            WorkState::Repairing | WorkState::Working => Work::Running,
            WorkState::Done => Work::Done,
            WorkState::Off => Work::Idle,
        }
    }
}
