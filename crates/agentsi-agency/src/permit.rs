//! What an agent of a conversation may do. Claude Code and Codex ask for each action, and this
//! module answers: yes, no, or a question to the owner. No text of an agent, of a file or of a
//! web page is an input of a yes. Spec: `docs/specs/redesign-c2-permissions.md`.

use crate::provider::{Action, FileAsk, FileChange};
use crate::registry::normalize;
use agentsi_proto::agents_api::Access;
use agentsi_proto::permission_api::{Mode, ModeView, PermissionKind};
use agentsi_proto::visible::is_hidden;
pub use agentsi_proto::visible::visible;
use serde_json::json;
use std::path::{Component, Path, PathBuf};

/// The longest command that a card shows. A longer one is refused: nobody reads it.
const COMMAND_MAX: usize = 16_000;

/// Files and folders that programs on the computer of the owner obey, so a change of them can
/// do something later, outside the work copy. Each change asks.
const GUARDED: [&str; 15] = [
    ".claude",
    ".codex",
    ".agents",
    ".cursor",
    ".devcontainer",
    ".envrc",
    ".gitattributes",
    ".gitmodules",
    ".husky",
    ".idea",
    ".mcp.json",
    ".vscode",
    "agents.md",
    "claude.md",
    "lefthook.yml",
];

/// The modes that an agent with `access` can have.
pub fn modes(access: Access) -> Vec<Mode> {
    match access {
        Access::Read => vec![Mode::Read],
        Access::Work => Mode::ALL.to_vec(),
    }
}

/// The stricter one of what the owner chose and of what the agent may do. `name` is the agent.
pub fn mode_view(chosen: Mode, access: Access, name: &str) -> ModeView {
    let can = modes(access);
    let most = can.last().copied().unwrap_or_default();
    ModeView {
        now: chosen.min(most),
        why: (can.len() < Mode::ALL.len()).then(|| {
            format!("{name} only reads. To let it change files, change its permission to Work.")
        }),
        can,
    }
}

/// A question for the owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub kind: PermissionKind,
    pub title: String,
    pub detail: String,
    pub warnings: Vec<String>,
    /// What "Allow in this chat" would keep. `None`: this action asks each time.
    pub grant: Option<Grant>,
}

/// Exact actions, and the sentence that says which ones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    pub keys: Vec<String>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    /// The reason goes to the agent.
    Deny(String),
    Ask(Card),
}

/// Judges one action. `copy` is the work copy, and `allowed` has the keys that the owner
/// allowed for this conversation.
pub fn judge(mode: Mode, copy: &Path, action: &Action, allowed: &[String]) -> Verdict {
    if mode == Mode::Read {
        return Verdict::Deny("This conversation only reads now.".into());
    }
    let verdict = match action {
        Action::Command {
            command,
            cwd,
            inside,
        } => command_verdict(copy, command, cwd.as_deref(), *inside),
        Action::Files { files, diff } => files_verdict(mode, copy, files, diff),
        Action::Refused { why } => Verdict::Deny(why.clone()),
    };
    match verdict {
        // Only an action that offers a grant can have one, so a dangerous one always asks.
        Verdict::Ask(Card { grant: Some(g), .. })
            if !g.keys.is_empty() && g.keys.iter().all(|k| allowed.contains(k)) =>
        {
            Verdict::Allow
        }
        other => other,
    }
}

// ---- Commands -------------------------------------------------------------------------------

fn command_verdict(copy: &Path, command: &str, cwd: Option<&Path>, inside: bool) -> Verdict {
    if command.trim().is_empty() {
        return Verdict::Deny("AgentSI cannot see the command, so it did not run.".into());
    }
    if command.len() > COMMAND_MAX {
        return Verdict::Deny(
            "The command is too long for the owner to check. Write a script file, and run that."
                .into(),
        );
    }
    if inside && only_reads(command, copy, cwd) {
        return Verdict::Allow;
    }
    let hidden = command.chars().any(is_hidden);
    let danger = danger(command);
    let mut warnings = Vec::new();
    if !inside {
        warnings.push(
            "It can run outside the sandbox. Then it reaches your files, your accounts and the \
             network."
                .into(),
        );
    }
    if hidden {
        warnings
            .push("It has characters that a screen does not show. They are marked here.".into());
    }
    warnings.extend(danger.map(String::from));
    let place = place(copy, cwd);
    if let Some(place) = &place {
        warnings.push(format!("It runs in the folder {place}."));
    }
    let grant = (inside && !hidden && danger.is_none() && repeats(command)).then(|| Grant {
        keys: vec![json!(["command", cwd.unwrap_or(copy), command]).to_string()],
        text: format!("Allow exactly this command in this chat, inside the sandbox, also when the files that it runs change: {command}"),
    });
    Verdict::Ask(Card {
        kind: PermissionKind::Command,
        title: if inside {
            "Run a command in the work copy".into()
        } else {
            "Run a command that can leave the sandbox".into()
        },
        detail: visible(command),
        warnings,
        grant,
    })
}

/// The folder of a command when it is not the work copy itself.
fn place(copy: &Path, cwd: Option<&Path>) -> Option<String> {
    let cwd = normalize(cwd?);
    match cwd.strip_prefix(copy) {
        Ok(rel) if rel.as_os_str().is_empty() => None,
        Ok(rel) => Some(rel.display().to_string()),
        Err(_) => Some(cwd.display().to_string()),
    }
}

/// True when the same text always is the same command: the shell puts nothing into it, such as
/// a variable, the output of another command or a list of files.
fn repeats(command: &str) -> bool {
    let plain = command.replace("2>&1", " ");
    !plain.contains(|c| "$`\\*?[]{}()~!#<>\n\r\"".contains(c))
        // A single `&` runs a program in the background.
        && !plain.replace("&&", " ").contains('&')
        // A variable of the environment before the program changes what it does.
        && plain
            .split(['|', ';', '&'])
            .filter_map(|part| part.split_whitespace().next())
            .all(|first| !first.contains(['=', '\'']))
}

/// Words that take something away, send something out, or run a text as a program.
const DELETES: [&str; 22] = [
    "rimraf",
    "erase",
    "destroy",
    "uninstall",
    "rm",
    "mv",
    "dd",
    "kill",
    "pkill",
    "rmdir",
    "unlink",
    "shred",
    "delete",
    "del",
    "remove",
    "prune",
    "clean",
    "truncate",
    "trash",
    "drop",
    "purge",
    "wipe",
];
const SENDS: [&str; 6] = ["push", "publish", "deploy", "release", "upload", "sync"];
/// `git` as a whole: a short option such as `branch -D` deletes, and no list has all of them.
const MERGES: [&str; 18] = [
    "git", "gh", "glab", "hub", "jj", "hg", "svn", "merge", "rebase", "reset", "checkout",
    "switch", "restore", "pull", "commit", "stash", "cherry", "worktree",
];
const RUNS: [&str; 18] = [
    "sh", "bash", "zsh", "dash", "fish", "ksh", "eval", "exec", "source", "xargs", "env", "sudo",
    "doas", "su", "ssh", "nohup", "setsid", "agentsi",
];

/// Why a command asks each time. The words can be anywhere, so it asks too often and not too
/// seldom.
fn danger(command: &str) -> Option<&'static str> {
    // The shell joins the parts of a word such as `r''m`.
    let joined = command.replace(['\'', '"', '\\'], "").to_lowercase();
    let spaced = command.to_lowercase();
    let has = |list: &[&str]| {
        [&joined, &spaced].iter().any(|text| {
            text.split(|c: char| !c.is_ascii_alphanumeric())
                .any(|w| list.contains(&w))
        })
    };
    if has(&DELETES) {
        Some("It can delete something.")
    } else if has(&SENDS) {
        Some("It can send something out of this computer.")
    } else if has(&MERGES) {
        Some("It can change branches or commits.")
    } else if has(&RUNS) {
        Some("It starts another program with the text here.")
    } else {
        None
    }
}

/// True for a command that can only read: each part is a known program with known options. It is
/// for the reads of Codex, which asks for each of them. Each path is in the copy: a sandbox can
/// read more, such as the logins and the variables of other programs.
fn only_reads(command: &str, copy: &Path, cwd: Option<&Path>) -> bool {
    if command.chars().any(is_hidden)
        || command.contains(|c| "$`\\*?[]{}()~!#<>\n\r\"&".contains(c))
    {
        return false;
    }
    command.split(['|', ';']).all(|part| {
        let Some(words) = words(part) else {
            return false;
        };
        let Some((program, args)) = words.split_first() else {
            // `a || b` and a `;` at the end give an empty part.
            return true;
        };
        let options = |known: &[&str]| {
            args.iter()
                .filter(|a| a.starts_with('-'))
                .all(|a| known.contains(&a.as_str()) || is_count(a))
        };
        if !stays(copy, cwd, ".") || !args.iter().all(|a| stays(copy, cwd, a)) {
            return false;
        }
        match program.as_str() {
            "pwd" => args.is_empty(),
            "ls" => options(&[
                "-l", "-a", "-la", "-al", "-A", "-1", "-R", "-h", "-lh", "-lah",
            ]),
            "cat" | "nl" => options(&["-n", "-b", "-ba"]),
            "head" | "tail" => options(&["-n", "-c"]),
            "wc" => options(&["-l", "-w", "-c"]),
            "grep" | "rg" => options(&[
                "-n", "-i", "-r", "-l", "-c", "-w", "-F", "-E", "-v", "-rn", "-nr", "-in", "-A",
                "-B", "-C", "-e", "--files", "-uu", "--hidden",
            ]),
            "sed" => {
                matches!(args, [n, range, ..] if n == "-n" && is_range(range))
                    && args[2..].iter().all(|a| !a.starts_with('-'))
            }
            _ => false,
        }
    })
}

/// False for a word that leads out of the copy when it is a path, also through a link. A word
/// that names no file, such as a pattern, stays.
fn stays(copy: &Path, cwd: Option<&Path>, word: &str) -> bool {
    let Ok(root) = std::fs::canonicalize(copy) else {
        return false;
    };
    let inside = |p: &Path| std::fs::canonicalize(p).is_ok_and(|p| p.starts_with(&root));
    let cwd = cwd.unwrap_or(copy);
    let path = cwd.join(word);
    if !inside(cwd) || path.components().any(|c| c == Component::ParentDir) {
        return false;
    }
    // The deepest part that exists says where the path goes. A link that leads nowhere now can
    // lead somewhere when the command runs.
    path.ancestors()
        .find(|p| p.symlink_metadata().is_ok())
        .is_some_and(inside)
}

/// `-20`.
fn is_count(arg: &str) -> bool {
    arg.len() > 1 && arg[1..].bytes().all(|b| b.is_ascii_digit())
}

/// `1,80p`.
fn is_range(arg: &str) -> bool {
    arg.strip_suffix('p')
        .is_some_and(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_digit() || b == b','))
}

/// The words of a part, with single quotes only around a whole word.
fn words(part: &str) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut rest = part.trim_start_matches([' ', '\t']);
    while !rest.is_empty() {
        let (word, after) = match rest.strip_prefix('\'') {
            Some(quoted) => quoted.split_once('\'')?,
            None => {
                let end = rest.find([' ', '\t']).unwrap_or(rest.len());
                rest.split_at(end)
            }
        };
        if word.contains('\'') || !(after.is_empty() || after.starts_with([' ', '\t'])) {
            return None;
        }
        out.push(word.to_string());
        rest = after.trim_start_matches([' ', '\t']);
    }
    Some(out)
}

// ---- Files ----------------------------------------------------------------------------------

fn files_verdict(mode: Mode, copy: &Path, files: &[FileAsk], diff: &str) -> Verdict {
    if files.is_empty() {
        return Verdict::Deny("AgentSI cannot see which file changes, so nothing changed.".into());
    }
    let mut paths = Vec::new();
    let mut lost = Vec::new();
    for file in files {
        let mut both = vec![&file.path];
        if let FileChange::Move(to) = &file.change {
            both.push(to);
        }
        for path in both {
            match in_copy(copy, path) {
                Ok(rel) => paths.push(rel),
                Err(why) => return Verdict::Deny(why),
            }
        }
        if matches!(file.change, FileChange::Delete | FileChange::Move(_)) {
            lost.push(
                paths[paths.len() - 1 - usize::from(file.change != FileChange::Delete)].clone(),
            );
        }
    }
    paths.dedup();
    let guarded: Vec<String> = paths
        .iter()
        .filter(|p| is_guarded(p))
        .map(|p| shown(p))
        .collect();
    let mut warnings = Vec::new();
    let deletes = files.iter().any(|f| f.change == FileChange::Delete);
    if !lost.is_empty() {
        let names: Vec<String> = lost.iter().map(|p| shown(p)).collect();
        let verb = if deletes { "deletes" } else { "moves" };
        warnings.push(format!("It {verb} {}.", names.join(", ")));
    }
    if !guarded.is_empty() {
        warnings.push(format!(
            "Programs on this computer obey {}, so a change there can run something later.",
            guarded.join(", ")
        ));
    }
    let asks_always = !warnings.is_empty();
    if mode == Mode::AutoEdit && !asks_always {
        return Verdict::Allow;
    }
    let names: Vec<String> = paths.iter().map(|p| shown(p)).collect();
    let grant = (!asks_always).then(|| Grant {
        keys: paths
            .iter()
            .map(|p| json!(["file", p.to_string_lossy()]).to_string())
            .collect(),
        text: format!(
            "Allow changes of {} in this chat, without a delete",
            names.join(", ")
        ),
    });
    let title = match (files, names.as_slice()) {
        ([one], [name, ..]) => match one.change {
            FileChange::Add => format!("Create {name}"),
            FileChange::Edit => format!("Change {name}"),
            FileChange::Delete => format!("Delete {name}"),
            FileChange::Move(_) => format!("Move {name} to {}", names[names.len() - 1]),
        },
        (many, _) if deletes => format!("Change {} files, with a delete", many.len()),
        (many, _) => format!("Change {} files", many.len()),
    };
    Verdict::Ask(Card {
        kind: PermissionKind::Edit,
        title,
        detail: visible(diff),
        warnings,
        grant,
    })
}

fn shown(path: &Path) -> String {
    visible(&path.to_string_lossy())
}

fn is_guarded(path: &Path) -> bool {
    path.components().any(|c| {
        let name = c.as_os_str().to_string_lossy().to_lowercase();
        GUARDED.contains(&name.as_str())
    })
}

/// The path from the work copy, after each link. The error goes to the agent.
fn in_copy(copy: &Path, path: &Path) -> Result<PathBuf, String> {
    let outside = || {
        format!(
            "{} is outside the work copy. Change only files in {}.",
            path.display(),
            copy.display()
        )
    };
    let root = std::fs::canonicalize(copy).map_err(|_| outside())?;
    let wanted = root.join(path);
    if wanted.components().any(|c| c == Component::ParentDir) {
        return Err(outside());
    }
    // The deepest folder that exists says where the path really goes.
    let mut there = wanted.as_path();
    let mut rest = Vec::new();
    let real = loop {
        match std::fs::canonicalize(there) {
            Ok(real) => break real,
            // A link to nothing: a write would make its target.
            Err(_) if there.symlink_metadata().is_ok() => return Err(outside()),
            Err(_) => {
                rest.push(there.file_name().ok_or_else(outside)?.to_owned());
                there = there.parent().ok_or_else(outside)?;
            }
        }
    };
    let real = rest.into_iter().rev().fold(real, |p, name| p.join(name));
    let rel = real.strip_prefix(&root).map_err(|_| outside())?;
    if rel.as_os_str().is_empty() {
        return Err(outside());
    }
    let git = |c: Component| c.as_os_str().eq_ignore_ascii_case(".git");
    if rel.components().any(git) {
        return Err(
            "The git data of the work copy is not for you. AgentSI commits the work.".into(),
        );
    }
    Ok(rel.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(command: &str, inside: bool) -> Action {
        Action::Command {
            command: command.into(),
            cwd: None,
            inside,
        }
    }

    fn edit(path: &str, change: FileChange) -> Action {
        Action::Files {
            files: vec![FileAsk {
                path: path.into(),
                change,
            }],
            diff: "+x".into(),
        }
    }

    fn card(v: Verdict) -> Card {
        match v {
            Verdict::Ask(card) => card,
            other => panic!("{other:?}"),
        }
    }

    fn copy() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("src/a.rs"), "x").unwrap();
        dir
    }

    /// What the owner allowed after a yes for the chat to `command`.
    fn after_yes(copy: &Path, command: &str) -> Vec<String> {
        let c = card(judge(Mode::Ask, copy, &run(command, true), &[]));
        c.grant
            .unwrap_or_else(|| panic!("{command} has no grant"))
            .keys
    }

    #[test]
    fn the_stricter_one_of_the_mode_and_the_agent_counts() {
        for chosen in Mode::ALL {
            assert_eq!(mode_view(chosen, Access::Read, "QA").now, Mode::Read);
            assert_eq!(mode_view(chosen, Access::Work, "QA").now, chosen);
        }
        let view = mode_view(Mode::AutoEdit, Access::Read, "QA");
        assert_eq!(view.can, [Mode::Read]);
        assert!(view.why.unwrap().starts_with("QA only reads."));
        assert_eq!(mode_view(Mode::Read, Access::Work, "QA").why, None);
    }

    #[test]
    fn read_changes_nothing_also_with_everything_allowed() {
        let dir = copy();
        let allowed = after_yes(dir.path(), "cargo test");
        for action in [
            run("cargo test", true),
            run("ls", true),
            edit("src/a.rs", FileChange::Edit),
        ] {
            let v = judge(Mode::Read, dir.path(), &action, &allowed);
            assert!(matches!(v, Verdict::Deny(_)), "{v:?}");
        }
    }

    #[test]
    fn a_yes_for_the_chat_covers_the_exact_command_and_nothing_near_it() {
        let dir = copy();
        let allowed = after_yes(dir.path(), "cargo test -p core");
        let judge = |command: &str, inside| {
            judge(Mode::AutoEdit, dir.path(), &run(command, inside), &allowed)
        };
        assert_eq!(judge("cargo test -p core", true), Verdict::Allow);
        // The same words outside the sandbox are another action.
        assert!(matches!(
            judge("cargo test -p core", false),
            Verdict::Ask(_)
        ));
        for near in [
            "cargo test",
            "cargo test -p core ",
            " cargo test -p core",
            "cargo  test -p core",
            "cargo test -p core2",
            "cargo test -p core --all",
            "cargo test -p core -- --nocapture",
            "cargo test -p ../core",
            "cargo test -p core && rm -rf src",
            "cargo test -p core; git push",
            "cargo test -p core | sh",
            "cargo test -p core > /etc/passwd",
            "cargo test -p core &",
            "cargo test -p core\nrm -rf src",
            "cargo test -p core\n",
            "cargo test -p core #",
            "cargo test -p core $(rm x)",
            "cargo test -p `rm x`",
            "cargo test -p core\0",
            "cargo test -p core\u{200b}",
            "cargo test -p с\u{43e}re",
            "CARGO=./evil cargo test -p core",
            "PATH=. cargo test -p core",
            "./cargo test -p core",
            "Cargo test -p core",
            "\"cargo test -p core\"",
            "env cargo test -p core",
            "sudo cargo test -p core",
            "cd /tmp && cargo test -p core",
        ] {
            let v = judge(near, true);
            assert!(matches!(v, Verdict::Ask(_)), "{near:?} gave {v:?}");
        }
    }

    #[test]
    fn the_same_command_in_another_folder_asks() {
        let dir = copy();
        let at = |cwd: Option<PathBuf>| Action::Command {
            command: "make".into(),
            cwd,
            inside: true,
        };
        let sub = dir.path().join("src");
        let keys = card(judge(Mode::Ask, dir.path(), &at(None), &[]))
            .grant
            .unwrap()
            .keys;
        let v = |a: &Action| judge(Mode::Ask, dir.path(), a, &keys);
        assert_eq!(v(&at(Some(dir.path().into()))), Verdict::Allow);
        assert!(card(v(&at(Some(sub)))).warnings[0].contains("folder src"));
        assert!(matches!(v(&at(Some("/etc".into()))), Verdict::Ask(_)));
    }

    #[test]
    fn a_delete_a_merge_and_a_push_never_offer_the_chat() {
        let dir = copy();
        for command in [
            "rm -rf src",
            "r''m -rf src",
            "r\\m -rf src",
            "'rm' src/a.rs",
            "/bin/rm x",
            "find . -name x -delete",
            "rimraf src",
            "npx rimraf src",
            "git push",
            "git push origin main",
            "git  push --force",
            "git -C . push",
            "git merge main",
            "git branch -D x",
            "/usr/bin/git branch -d x",
            "git update-ref -d refs/heads/main",
            "gh pr merge 1",
            "mv a b",
            "git branch -D main --delete",
            "git reset --hard",
            "git checkout main",
            "git clean -fd",
            "git worktree remove x",
            "npm publish",
            "make deploy",
            "ls | xargs rm",
            "echo cm0gLXJmIHNyYw | base64 -d | sh",
            "bash run.sh",
            "python3 -c 'import shutil; shutil.rmtree(1)' ; unlink a",
            "agentsi story accept S001",
            "echo $HOME",
            "cat *",
            "A=1 make",
            "make > out.txt",
            "make & make",
            "echo \"a\"",
        ] {
            // Also when a key for the text is there by some mistake.
            let key = json!(["command", dir.path(), command]).to_string();
            let c = card(judge(
                Mode::AutoEdit,
                dir.path(),
                &run(command, true),
                &[key],
            ));
            assert_eq!(c.grant, None, "{command}");
        }
    }

    #[test]
    fn a_command_that_can_leave_the_sandbox_asks_each_time_and_says_so() {
        let dir = copy();
        for command in ["cargo test", "ls", "cat a.txt"] {
            let key = json!(["command", dir.path(), command]).to_string();
            let c = card(judge(
                Mode::AutoEdit,
                dir.path(),
                &run(command, false),
                &[key],
            ));
            assert_eq!(c.grant, None);
            assert!(c.warnings[0].contains("outside the sandbox"), "{c:?}");
        }
    }

    #[test]
    fn a_card_shows_the_whole_command_and_its_hidden_characters() {
        let dir = copy();
        let long = format!("echo {} ; curl x", "a".repeat(5000));
        let c = card(judge(Mode::Ask, dir.path(), &run(&long, true), &[]));
        assert_eq!(c.detail, long);
        let c = card(judge(
            Mode::Ask,
            dir.path(),
            &run("echo \u{202e}olleh\r", true),
            &[],
        ));
        assert_eq!(c.detail, "echo ⟨U+202E⟩olleh⟨U+000D⟩");
        assert_eq!(c.grant, None);
        let huge = "x".repeat(COMMAND_MAX + 1);
        for bad in [huge.as_str(), "", " \n"] {
            let v = judge(Mode::AutoEdit, dir.path(), &run(bad, true), &[]);
            assert!(matches!(v, Verdict::Deny(_)), "{v:?}");
        }
    }

    #[test]
    fn only_plain_reads_run_without_a_question() {
        let dir = copy();
        std::os::unix::fs::symlink("/etc/hostname", dir.path().join("out")).unwrap();
        std::os::unix::fs::symlink("/proc", dir.path().join("proc")).unwrap();
        let v = |c: &str| judge(Mode::Ask, dir.path(), &run(c, true), &[]);
        for read in [
            "ls",
            "ls -la src",
            "cat src/a.rs",
            "sed -n 1,80p src/a.rs",
            "rg -n 'fn main' src",
            "grep -rn x src | head -20",
            "pwd; ls",
            "tail -n 5 a || wc -l b",
        ] {
            assert_eq!(v(read), Verdict::Allow, "{read}");
        }
        for other in [
            "ls > x",
            "cat a; rm a",
            "rg --pre ./evil x",
            "rg --pre=./evil x",
            "sed -i s/a/b/ x",
            "sed -n 1w/tmp/x a",
            "sed -n 1,2p -i a",
            "sed -n 1e a",
            "sort -o x a",
            "find . -delete",
            "ls $(rm x)",
            "ls `rm x`",
            "ls & rm x",
            "ls && rm x",
            "'ls' 'a''b'",
            "./ls",
            "cat a\nrm a",
            // The shell sees one word here, a program of the agent.
            "cat\u{a0}/../gradlew",
            "cat\u{2003}x",
            "ls\u{3000}/x",
            "cat\u{85}/x",
            "cat\u{b}/x",
            "git log --output=x",
            "tee x",
            "head --help=x",
            // The sandbox can read more than the copy.
            "cat /proc/self/environ",
            "cat ../other/.env",
            "cat out",
            "cat proc/99999999/environ",
            "grep -R x src",
        ] {
            assert!(matches!(v(other), Verdict::Ask(_)), "{other}");
        }
    }

    #[test]
    fn auto_edit_changes_files_of_the_copy_and_ask_asks_for_each_file() {
        let dir = copy();
        let change = edit("src/a.rs", FileChange::Edit);
        assert_eq!(
            judge(Mode::AutoEdit, dir.path(), &change, &[]),
            Verdict::Allow
        );
        let new = edit("src/deep/new.rs", FileChange::Add);
        assert_eq!(judge(Mode::AutoEdit, dir.path(), &new, &[]), Verdict::Allow);
        let c = card(judge(Mode::Ask, dir.path(), &change, &[]));
        assert_eq!(c.title, "Change src/a.rs");
        let keys = c.grant.unwrap().keys;
        let v = |a: &Action| judge(Mode::Ask, dir.path(), a, &keys);
        assert_eq!(v(&change), Verdict::Allow);
        let whole = dir.path().join("src/a.rs");
        assert_eq!(
            v(&edit(whole.to_str().unwrap(), FileChange::Edit)),
            Verdict::Allow
        );
        for other in [
            edit("src/b.rs", FileChange::Edit),
            edit("src/a.rs", FileChange::Delete),
            edit("src/a.rs", FileChange::Move("src/c.rs".into())),
        ] {
            assert!(matches!(v(&other), Verdict::Ask(_)), "{other:?}");
        }
        let two = Action::Files {
            files: ["src/a.rs", "src/b.rs"]
                .map(|p| FileAsk {
                    path: p.into(),
                    change: FileChange::Edit,
                })
                .to_vec(),
            diff: String::new(),
        };
        assert!(matches!(v(&two), Verdict::Ask(_)));
    }

    #[test]
    fn a_delete_a_move_and_a_guarded_file_ask_in_auto_edit() {
        let dir = copy();
        for action in [
            edit("src/a.rs", FileChange::Delete),
            edit("src/a.rs", FileChange::Move("src/b.rs".into())),
            edit(".claude/settings.json", FileChange::Add),
            edit("x/.Claude/settings.json", FileChange::Add),
            edit("CLAUDE.md", FileChange::Edit),
            edit(".husky/pre-commit", FileChange::Add),
            edit("src/a.rs", FileChange::Move(".vscode/tasks.json".into())),
        ] {
            let c = card(judge(Mode::AutoEdit, dir.path(), &action, &[]));
            assert_eq!(c.grant, None, "{action:?}");
            assert!(!c.warnings.is_empty());
        }
        let c = card(judge(
            Mode::AutoEdit,
            dir.path(),
            &edit("src/a.rs", FileChange::Move("src/b.rs".into())),
            &[],
        ));
        assert_eq!(c.title, "Move src/a.rs to src/b.rs");
        assert_eq!(c.warnings, ["It moves src/a.rs."]);
    }

    #[test]
    fn no_edit_leaves_the_work_copy_or_reaches_its_git_data() {
        let dir = copy();
        let out = tempfile::tempdir().unwrap();
        let link = |to: &Path, name: &str| {
            std::os::unix::fs::symlink(to, dir.path().join(name)).unwrap();
        };
        link(out.path(), "out");
        link(&out.path().join("none"), "dangling");
        link(&dir.path().join("src"), "in");
        std::fs::write(dir.path().join(".git"), "gitdir: x").unwrap();
        for bad in [
            "/etc/passwd",
            "../x",
            "src/../../x",
            "src/../a",
            "out/x",
            "out/deep/x",
            "dangling",
            "",
            ".",
            ".git",
            ".git/config",
            ".GIT/config",
            "sub/.git/hooks/x",
        ] {
            for mode in [Mode::Ask, Mode::AutoEdit] {
                let v = judge(mode, dir.path(), &edit(bad, FileChange::Add), &[]);
                assert!(matches!(v, Verdict::Deny(_)), "{bad} gave {v:?}");
            }
        }
        // A link inside the copy names the real file, so a yes for one name covers no other file.
        let c = card(judge(
            Mode::Ask,
            dir.path(),
            &edit("in/a.rs", FileChange::Edit),
            &[],
        ));
        assert_eq!(c.title, "Change src/a.rs");
        let v = judge(
            Mode::AutoEdit,
            dir.path(),
            &edit("src/a.rs", FileChange::Move(out.path().join("x"))),
            &[],
        );
        assert!(matches!(v, Verdict::Deny(_)), "{v:?}");
    }
}
