//! What goes with a message: the check of each attachment, the text and the images that the
//! agent gets, and the lists of the composer.

use super::{registry, rpc_store, unknown_product};
use crate::state::{Core, lock};
use agentsi_agency::agents::{self, Agent};
use agentsi_agency::compose::files::FileList;
use agentsi_agency::compose::secret::is_secret;
use agentsi_agency::compose::{image_type, skills, title_of};
use agentsi_agency::files::{self, Root};
use agentsi_agency::provider::Image;
use agentsi_agency::tickets;
use agentsi_proto::base64;
use agentsi_proto::rpc::{ErrorKind, RpcError};
use agentsi_proto::threads_api::{
    ATTACHMENTS_MAX, Attachment, IMAGE_BYTES_MAX, IMAGES_MAX, Message, SuggestKind, Suggestion,
    TEXT_MAX, ThreadsImageResult, ThreadsSuggestParams,
};
use agentsi_store::Store;
use agentsi_store::threads::{self as rows, Thread};
use rusqlite::Connection;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn files_error(e: files::Error) -> RpcError {
    match e {
        files::Error::NotFound(m) => RpcError::new(
            ErrorKind::NotFound,
            m,
            "The file may have moved. Choose it again.",
        ),
        other => RpcError::invalid_params(other.to_string()),
    }
}

pub(super) fn root_of(core: &Core, product: &str) -> Result<Root, RpcError> {
    let registry = registry(core)?;
    let product = registry
        .product(product)
        .map_err(|_| unknown_product(product))?;
    Root::of(product).map_err(files_error)
}

fn missing(what: &str) -> RpcError {
    RpcError::new(
        ErrorKind::NotFound,
        format!("{what} does not exist any more."),
        "Take it out of the message.",
    )
}

// ---- The check ------------------------------------------------------------------------------

/// The message as it is stored, or why it cannot be sent.
pub(super) fn checked(
    core: &Core,
    store: &Store,
    row: &Thread,
    message: Message,
) -> Result<Message, RpcError> {
    let text = message.text.trim().to_string();
    let mut attachments: Vec<Attachment> = Vec::new();
    for a in message.attachments {
        if !attachments.contains(&a) {
            attachments.push(a);
        }
    }
    let message = Message { text, attachments };
    if message.is_empty() {
        return Err(RpcError::invalid_params("The message is empty."));
    }
    let n = message.text.chars().count();
    if n > TEXT_MAX {
        return Err(RpcError::invalid_params(format!(
            "The message has {n} characters. The limit is {TEXT_MAX}. Attach a file instead."
        )));
    }
    let images = message
        .attachments
        .iter()
        .filter(|a| matches!(a, Attachment::Image { .. }))
        .count();
    if message.attachments.len() > ATTACHMENTS_MAX || images > IMAGES_MAX {
        return Err(RpcError::invalid_params(format!(
            "A message takes {ATTACHMENTS_MAX} attachments at most, and {IMAGES_MAX} images."
        )));
    }
    // The same reads that the delivery does, so a message that is stored can be sent.
    ready(core, store, row, &message)?;
    Ok(message)
}

/// The file must be in the project, also at the end of its links, and must hold no secret.
fn check_file(root: &Root, path: &str) -> Result<(), RpcError> {
    let resolved = root.file(path).map_err(files_error)?;
    let real = root.relative(&resolved).unwrap_or_default();
    if is_secret(path) || is_secret(&real) {
        return Err(RpcError::invalid_params(format!(
            "{path} can hold a password or a key, so AgentSI does not give it to an agent."
        )));
    }
    Ok(())
}

// ---- The delivery ---------------------------------------------------------------------------

/// What the agent gets for one message.
pub(super) struct Ready {
    /// The text of the owner, then the attachments.
    pub text: String,
    pub images: Vec<Image>,
}

pub(super) fn ready(
    core: &Core,
    store: &Store,
    row: &Thread,
    message: &Message,
) -> Result<Ready, RpcError> {
    let mut parts = Vec::new();
    let mut paths = Vec::new();
    let mut images = Vec::new();
    let needs_root =
        |a: &Attachment| matches!(a, Attachment::File { .. } | Attachment::Skill { .. });
    let root = message
        .attachments
        .iter()
        .any(needs_root)
        .then(|| root_of(core, &row.product))
        .transpose()?;
    for a in &message.attachments {
        match (a, &root) {
            (Attachment::File { path }, Some(root)) => {
                check_file(root, path)?;
                paths.push(format!("- {path}"));
            }
            (Attachment::Skill { name }, Some(root)) => {
                let skill = skills::list(root, &skills::owner_folders())
                    .into_iter()
                    .find(|s| s.name == *name)
                    .ok_or_else(|| missing(&format!("The skill {name}")))?;
                let body = skills::body(root, &skill).map_err(files_error)?;
                parts.push(format!(
                    "Follow the skill \"{name}\" for this message. Its folder is {}.\n<skill name=\"{name}\">\n{body}\n</skill>",
                    skill.folder.display()
                ));
            }
            (Attachment::File { .. } | Attachment::Skill { .. }, None) => {}
            (Attachment::Ticket { id }, _) => {
                let ticket = store
                    .read(|c| Ok(tickets::find(c, &row.product, id)))
                    .map_err(rpc_store)?
                    .map_err(|e| RpcError::internal(e.to_string()))?
                    .ok_or_else(|| missing(&format!("The ticket {id}")))?;
                parts.push(format!(
                    "<ticket id=\"{id}\">\n{}\n</ticket>",
                    tickets::text::markdown(&ticket).trim_end()
                ));
            }
            (Attachment::Image { id, name }, _) => {
                let image = store
                    .read(|c| rows::image(c, &row.id, id))
                    .map_err(rpc_store)?
                    .ok_or_else(|| missing(&format!("The image {name}")))?;
                images.push(Image {
                    mime: image.mime,
                    bytes: image.bytes,
                });
            }
        }
    }
    if !paths.is_empty() {
        parts.insert(
            0,
            format!(
                "The owner attached these files of the project. Read them.\n{}",
                paths.join("\n")
            ),
        );
    }
    if !message.text.is_empty() {
        parts.insert(0, message.text.clone());
    } else if parts.is_empty() {
        parts.push("Look at the attached image.".into());
    }
    Ok(Ready {
        text: parts.join("\n\n"),
        images,
    })
}

/// The title that a message gives, also one with only an attachment.
pub(super) fn title(message: &Message) -> Option<String> {
    title_of(&message.text).or_else(|| {
        message.attachments.first().and_then(|a| {
            title_of(match a {
                Attachment::File { path } => path.rsplit('/').next().unwrap_or(path),
                Attachment::Ticket { id } => id,
                Attachment::Skill { name } | Attachment::Image { name, .. } => name,
            })
        })
    })
}

/// The characters of the earlier messages that an agent gets when its provider does not have
/// them, and the most of one message.
const RECAP_CHARS: usize = 24_000;
const RECAP_ONE: usize = 6_000;

/// The last messages of a conversation before `before`, for an agent whose provider does not
/// have them. Empty when there is none.
pub(super) fn recap(
    c: &Connection,
    thread: &str,
    before: i64,
    intro: &str,
) -> agentsi_store::Result<String> {
    let mut lines = Vec::new();
    let mut left = RECAP_CHARS;
    for (kind, agent, text) in rows::last_messages(c, thread, before, 40)? {
        let n = text.chars().count();
        let text = if n > RECAP_ONE {
            let cut: String = text.chars().take(RECAP_ONE).collect();
            format!("{cut}…")
        } else {
            text
        };
        let used = text.chars().count();
        if used > left {
            break;
        }
        left -= used;
        let who = match (kind.as_str(), agent) {
            ("owner", _) => "owner".to_string(),
            (_, agent) => agent.unwrap_or_else(|| "agent".into()),
        };
        lines.push(format!("<message from=\"{who}\">\n{text}\n</message>"));
    }
    if lines.is_empty() {
        return Ok(String::new());
    }
    lines.reverse();
    Ok(format!(
        "{intro}\n<earlier>\n{}\n</earlier>\n\n",
        lines.join("\n")
    ))
}

// ---- Images ---------------------------------------------------------------------------------

/// Checks and stores an image of a conversation.
pub fn add_image(core: &Core, id: &str, name: &str, data: &str) -> Result<Attachment, RpcError> {
    let store = super::open_store(core)?;
    super::row(&store, id)?;
    let too_large = || {
        RpcError::invalid_params(format!(
            "The image is too large. The limit is {} MB.",
            IMAGE_BYTES_MAX / 1024 / 1024
        ))
    };
    if data.len() > IMAGE_BYTES_MAX.div_ceil(3) * 4 {
        return Err(too_large());
    }
    let bytes = base64::decode(data)
        .ok_or_else(|| RpcError::invalid_params("The data of the image is not base64."))?;
    if bytes.len() > IMAGE_BYTES_MAX {
        return Err(too_large());
    }
    let mime = image_type(&bytes).ok_or_else(|| {
        RpcError::invalid_params("AgentSI cannot read this image. Use PNG, JPEG, GIF or WebP.")
    })?;
    let name: String = name
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .take(120)
        .collect();
    let name = if name.trim().is_empty() {
        format!("image.{}", mime.trim_start_matches("image/"))
    } else {
        name.trim().to_string()
    };
    let image = rows::Image {
        id: super::new_id()?,
        name: name.clone(),
        mime: mime.into(),
        bytes,
    };
    let attachment = Attachment::Image {
        id: image.id.clone(),
        name,
    };
    let (thread, at) = (id.to_string(), crate::clock::iso_now());
    store
        .write(move |tx| rows::add_image(tx, &thread, &image, &at))
        .map_err(rpc_store)?;
    Ok(attachment)
}

/// The bytes of an image for a client.
pub fn image(core: &Core, thread: &str, id: &str) -> Result<ThreadsImageResult, RpcError> {
    let image = super::open_store(core)?
        .read(|c| rows::image(c, thread, id))
        .map_err(rpc_store)?
        .ok_or_else(|| missing("The image"))?;
    Ok(ThreadsImageResult {
        name: image.name,
        mime: image.mime,
        data: base64::encode(&image.bytes),
    })
}

// ---- The lists ------------------------------------------------------------------------------

/// After this time, a list of files still answers, and a new one is read behind it.
const FRESH: Duration = Duration::from_secs(5);
/// After this time, a list of files does not answer any more.
const OLD: Duration = Duration::from_secs(10 * 60);
/// The projects whose files stay in memory.
const LISTS_MAX: usize = 4;

struct Listed {
    root: Root,
    at: Instant,
    list: Arc<FileList>,
    /// Someone reads a new one now.
    reading: bool,
}

/// The files of the projects that the owner writes in. Each project has its own lock, so the
/// first keys wait for one walk and not for one each.
#[derive(Default)]
pub struct Lists(Mutex<HashMap<String, Arc<Mutex<Option<Listed>>>>>);

fn read_files(root: Root) -> Listed {
    let list = Arc::new(FileList::read(&root));
    Listed {
        root,
        at: Instant::now(),
        list,
        reading: false,
    }
}

fn files_of(core: &Arc<Core>, product: &str) -> Result<Arc<FileList>, RpcError> {
    let root = root_of(core, product)?;
    let place = {
        let mut all = lock(&core.threads.lists.0);
        if !all.contains_key(product) && all.len() >= LISTS_MAX {
            all.clear();
        }
        all.entry(product.to_string()).or_default().clone()
    };
    let mut held = lock(&place);
    if let Some(l) = held
        .as_mut()
        .filter(|l| l.root == root && l.at.elapsed() < OLD)
    {
        if l.at.elapsed() >= FRESH && !l.reading {
            l.reading = true;
            let place = place.clone();
            drop(crate::blocking::spawn(move || {
                let new = read_files(root);
                *lock(&place) = Some(new);
            }));
        }
        return Ok(l.list.clone());
    }
    let new = read_files(root);
    let list = new.list.clone();
    *held = Some(new);
    Ok(list)
}

/// The agents that a message of a project can name.
pub(super) fn agents_of(c: &Connection, product: &str) -> rusqlite::Result<Vec<Agent>> {
    let mut all = agents::of(c, product)?;
    let shared = agents::of(c, agents::ALL)?;
    all.retain(|a| a.archived_at.is_none());
    for agent in shared {
        if agent.archived_at.is_none() && !all.iter().any(|a| a.id == agent.id) {
            all.push(agent);
        }
    }
    Ok(all)
}

/// How well one of `texts` fits what the owner typed. `None`: not at all.
fn fits(query: &str, texts: &[&str]) -> Option<u8> {
    texts
        .iter()
        .filter_map(|t| {
            let t = t.to_lowercase();
            if t.starts_with(query) {
                Some(0)
            } else if t
                .split(|c: char| !c.is_alphanumeric())
                .any(|w| w.starts_with(query))
            {
                Some(1)
            } else if t.contains(query) {
                Some(2)
            } else {
                None
            }
        })
        .min()
}

/// The entries that fit, best first. Entries that fit as well keep their order.
fn best<T>(query: &str, all: Vec<T>, limit: usize, texts: impl Fn(&T) -> Vec<&str>) -> Vec<T> {
    let mut ranked: Vec<(u8, T)> = all
        .into_iter()
        .filter_map(|t| fits(query, &texts(&t)).map(|rank| (rank, t)))
        .collect();
    ranked.sort_by_key(|(rank, _)| *rank);
    ranked.into_iter().take(limit).map(|(_, t)| t).collect()
}

pub fn suggest(core: &Arc<Core>, p: &ThreadsSuggestParams) -> Result<Vec<Suggestion>, RpcError> {
    super::known_product(core, &p.product)?;
    let limit = p.limit.unwrap_or(20).clamp(1, 100) as usize;
    let query = p.query.trim().to_lowercase();
    if p.kind == SuggestKind::File {
        let found = files_of(core, &p.product)?.find(&query, limit);
        return Ok(found
            .into_iter()
            .map(|path| Suggestion::File { path })
            .collect());
    }
    if p.kind == SuggestKind::Skill {
        let root = root_of(core, &p.product)?;
        let all = skills::list(&root, &skills::owner_folders());
        let found = best(&query, all, limit, |s| vec![&s.name, &s.description]);
        return Ok(found
            .into_iter()
            .map(|s| Suggestion::Skill {
                name: s.name,
                description: s.description,
                from: s.from,
            })
            .collect());
    }
    let Some(store) = core.store().map_err(rpc_store)? else {
        return Ok(Vec::new());
    };
    if p.kind == SuggestKind::Agent {
        let all = store
            .read(|c| Ok(agents_of(c, &p.product)?))
            .map_err(rpc_store)?;
        let found = best(&query, all, limit, |a| vec![&a.id, &a.content.name]);
        return Ok(found
            .into_iter()
            .map(|a| Suggestion::Agent {
                id: a.id,
                name: a.content.name,
                purpose: a.content.purpose,
                provider: a.content.provider.into(),
            })
            .collect());
    }
    let all = store
        .read(|c| Ok(tickets::every(c, &p.product)))
        .map_err(rpc_store)?
        .map_err(|e| RpcError::internal(e.to_string()))?;
    let found = best(&query, all, limit, |t| vec![&t.id, &t.title]);
    Ok(found
        .into_iter()
        .map(|t| Suggestion::Ticket {
            id: t.id,
            title: t.title,
            state: t.state,
        })
        .collect())
}

/// Checks a model and an effort for the agent of a conversation.
pub(super) fn check_choice(
    agent: &Agent,
    model: Option<&str>,
    effort: Option<&str>,
) -> Result<(), RpcError> {
    let mut content = agent.content.clone();
    if let Some(model) = model {
        content.model = Some(model.into());
    }
    if let Some(effort) = effort {
        content.effort = Some(effort.into());
    }
    agents::check::content(&content)
        .map(drop)
        .map_err(|e| RpcError::invalid_params(e.to_string()))
}
