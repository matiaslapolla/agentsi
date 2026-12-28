//! The agents that the owner can start from. The build holds the files of `plugin/agents/` of
//! this repo.

use super::text;
use agentsi_proto::agents_api::{Access, AgentContent};
use std::sync::LazyLock;

/// The id, the name for a person and the file of each template, in the order of a roster.
const FILES: [(&str, &str, &str); 5] = [
    (
        "pm",
        "Product manager",
        include_str!("../../../../plugin/agents/pm.md"),
    ),
    (
        "social",
        "Social",
        include_str!("../../../../plugin/agents/social.md"),
    ),
    (
        "dev",
        "Developer",
        include_str!("../../../../plugin/agents/dev.md"),
    ),
    ("qa", "QA", include_str!("../../../../plugin/agents/qa.md")),
    (
        "scout",
        "Scout",
        include_str!("../../../../plugin/agents/scout.md"),
    ),
];

/// The ids of the templates, in the order of a roster.
pub const IDS: [&str; 5] = [FILES[0].0, FILES[1].0, FILES[2].0, FILES[3].0, FILES[4].0];

static ALL: LazyLock<Vec<(&str, AgentContent)>> = LazyLock::new(|| {
    FILES
        .iter()
        .map(|(id, _, file)| {
            let content = text::parse(id, file, &mut Vec::new()).whole(id);
            // Only the owner lets an agent write code. The five always could.
            let access = Access::Work;
            (*id, AgentContent { access, ..content })
        })
        .collect()
});

pub fn all() -> &'static [(&'static str, AgentContent)] {
    &ALL
}

pub fn get(id: &str) -> Option<&'static AgentContent> {
    ALL.iter().find(|(t, _)| *t == id).map(|(_, c)| c)
}

pub fn is_template(id: &str) -> bool {
    IDS.contains(&id)
}

/// The name of an agent that has none: the one of its template, else the words of its id.
pub fn name_of(id: &str) -> String {
    if let Some((_, name, _)) = FILES.iter().find(|(t, _, _)| *t == id) {
        return (*name).to_string();
    }
    let words = id.replace(['-', '.'], " ");
    let mut chars = words.chars();
    chars.next().map_or(String::new(), |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// The place of an id in a list: the templates in their order, then the others by id.
pub fn rank(id: &str) -> (usize, &str) {
    let at = IDS.iter().position(|t| *t == id);
    (at.unwrap_or(IDS.len()), id)
}
