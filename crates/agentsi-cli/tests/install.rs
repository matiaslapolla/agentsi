//! `packaging/install.sh`, in a throwaway home. `systemctl`, `pgrep`, `claude` and `git` are fakes
//! that keep their state in the home, so no test reaches the machine. The four programs are copies
//! of the `agentsi` of this build.

use serde_json::{Value, json};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use tempfile::TempDir;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const PROGRAMS: [&str; 4] = ["agentsi", "agentsi-core", "agentsi-app", "agentsi-pill"];

const SYSTEMCTL: &str = r#"#!/bin/sh
echo "$*" >> "$HOME/.fake/systemctl"
unit=${*##* }
case "$*" in
  *show-environment*) [ ! -e "$HOME/.fake/no-systemd" ] ;;
  *is-active*) [ -e "$HOME/.fake/active-$unit" ] ;;
  *is-enabled*) [ -e "$HOME/.fake/enabled-$unit" ] ;;
  *"enable --now"*) touch "$HOME/.fake/active-$unit" "$HOME/.fake/enabled-$unit" ;;
  *" enable "*) touch "$HOME/.fake/enabled-$unit" ;;
  *disable*) rm -f "$HOME/.fake/enabled-$unit" ;;
  *) exit 0 ;;
esac
"#;

const PGREP: &str = r#"#!/bin/sh
cat "$HOME/.fake/pids-${*##* }" 2>/dev/null
"#;

const GIT: &str = r#"#!/bin/sh
echo "$*" >> "$HOME/.fake/git"
for a in "$@"; do [ -n "$a" ] || exit 2; done
[ ! -e "$HOME/.fake/offline" ]
"#;

/// Keeps one marketplace and one plugin, and refuses a second source as Claude Code does.
const CLAUDE: &str = r##"#!/usr/bin/env python3
import json, os, sys
home = os.environ["HOME"]
state = os.path.join(home, ".fake", "claude.json")
data = json.load(open(state)) if os.path.exists(state) else {}
args = sys.argv[2:]
with open(os.path.join(home, ".fake", "claude"), "a") as log:
    log.write(" ".join(args) + "\n")

def save():
    json.dump(data, open(state, "w"))
    known = os.path.join(home, ".claude", "plugins", "known_marketplaces.json")
    os.makedirs(os.path.dirname(known), exist_ok=True)
    open(known, "w").write("{}")

if args[:3] == ["marketplace", "list", "--json"]:
    print(json.dumps([data["market"]] if "market" in data else [], indent=2))
elif args[:2] == ["marketplace", "add"]:
    spec = args[2]
    if spec.startswith("/"):
        new = {"name": "agentsi", "source": "directory", "path": spec}
    else:
        repo, _, ref = spec.partition("#")
        new = {"name": "agentsi", "source": "github", "repo": repo}
        if ref:
            new["ref"] = ref
        if os.path.exists(os.path.join(home, ".fake", "add-fails")):
            sys.exit("no answer")
    if "market" in data and data["market"] != new:
        sys.exit("its source doesn't match")
    data["market"] = new
    save()
elif args[:2] == ["marketplace", "remove"]:
    data = {}
    save()
elif args[:2] == ["marketplace", "update"]:
    pass
elif args[0] == "list":
    print(json.dumps([data["plugin"]] if "plugin" in data else [], indent=2))
elif args[0] in ("install", "update"):
    version = os.environ.get("FAKE_PLUGIN_VERSION")
    old = data.get("plugin", {})
    data["plugin"] = {"id": "agentsi@agentsi", "version": version, "scope": "user",
                      "enabled": old.get("enabled", True), "mcpServers": {"agentsi": {}}}
    save()
elif args[0] == "disable":
    data["plugin"]["enabled"] = False
    save()
"##;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn write(path: &Path, text: impl AsRef<[u8]>) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn program(path: &Path, text: &str) {
    write(path, text);
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

struct Machine {
    dir: TempDir,
}

impl Machine {
    /// An empty home, the fake tools, and an unpacked release package.
    fn new() -> Machine {
        let m = Machine {
            dir: tempfile::tempdir().unwrap(),
        };
        std::fs::create_dir_all(m.home().join(".fake")).unwrap();
        for (name, text) in [
            ("systemctl", SYSTEMCTL),
            ("pgrep", PGREP),
            ("git", GIT),
            ("claude", CLAUDE),
        ] {
            program(&m.path("fakes").join(name), text);
        }
        let pkg = m.path("pkg");
        for name in PROGRAMS {
            let to = pkg.join("bin").join(name);
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::copy(env!("CARGO_BIN_EXE_agentsi"), to).unwrap();
        }
        for file in [
            "install.sh",
            "systemd/agentsi-core.service",
            "systemd/agentsi-pill.service",
            "applications/agentsi.desktop",
            "icons/agentsi.svg",
        ] {
            write(
                &pkg.join(file),
                std::fs::read(repo().join("packaging").join(file)).unwrap(),
            );
        }
        write(
            &pkg.join("VERSION"),
            format!("version {VERSION}\ntag v{VERSION}\n"),
        );
        m
    }

    fn path(&self, p: &str) -> PathBuf {
        self.dir.path().join(p)
    }

    fn home(&self) -> PathBuf {
        self.path("home")
    }

    fn at(&self, p: &str) -> PathBuf {
        self.home().join(p)
    }

    fn read(&self, p: &str) -> String {
        std::fs::read_to_string(self.at(p)).unwrap_or_else(|e| panic!("{p}: {e}"))
    }

    fn log(&self, tool: &str) -> String {
        std::fs::read_to_string(self.at(".fake").join(tool)).unwrap_or_default()
    }

    fn command(&self, program: &str) -> Command {
        let mut c = Command::new(program);
        c.env_clear()
            .env("HOME", self.home())
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.path("fakes").display()),
            )
            .env("FAKE_PLUGIN_VERSION", VERSION)
            .env("WAYLAND_DISPLAY", "wayland-0")
            .current_dir(self.dir.path());
        c
    }

    /// Exit success, and stdout with stderr. The script has no terminal.
    fn run(&self, script: &Path, args: &[&str]) -> (bool, String) {
        output(
            self.command("setsid")
                .args(["-w", "sh"])
                .arg(script)
                .args(args),
        )
    }

    fn install(&self, args: &[&str]) -> (bool, String) {
        self.run(&self.path("pkg/install.sh"), args)
    }

    fn installed(&self) -> String {
        let (ok, out) = self.install(&["--yes"]);
        assert!(ok, "{out}");
        out
    }

    /// Runs the installer on a terminal, and types the answer.
    fn answer(&self, answer: &str) -> String {
        let script = format!(
            "printf '{answer}\\n' | script -qec 'sh {}' /dev/null",
            self.path("pkg/install.sh").display()
        );
        output(self.command("sh").args(["-c", &script])).1
    }

    /// Each file of the home that is not a fake state, with its bytes.
    fn files(&self) -> Vec<(String, Vec<u8>)> {
        fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                let rel = path.strip_prefix(root).unwrap().display().to_string();
                // mimeinfo.cache is the index of update-desktop-database.
                if rel == ".fake" || rel == ".claude" || rel.ends_with("mimeinfo.cache") {
                    continue;
                }
                if path.is_dir() && !path.is_symlink() {
                    walk(root, &path, out);
                } else {
                    out.push((rel, std::fs::read(&path).unwrap_or_default()));
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.home(), &self.home(), &mut out);
        out.sort();
        out
    }

    fn market(&self) -> Value {
        let data: Value = serde_json::from_str(&self.log("claude.json")).unwrap();
        data["market"].clone()
    }

    fn plugin(&self) -> Value {
        let data: Value = serde_json::from_str(&self.log("claude.json")).unwrap();
        data["plugin"].clone()
    }

    /// The home of an install of 0.2.0: units with absolute paths, the plugin from a local
    /// folder and disabled, and data.
    fn with_0_2_0(&self) {
        let bin = self.at(".local/bin").display().to_string();
        let old = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/install-0.2.0");
        for (file, to) in [
            (
                "agentsi-core.service",
                ".config/systemd/user/agentsi-core.service",
            ),
            (
                "agentsi-pill.service",
                ".config/systemd/user/agentsi-pill.service",
            ),
            (
                "agentsi.desktop",
                ".local/share/applications/agentsi.desktop",
            ),
        ] {
            let text = std::fs::read_to_string(old.join(file)).unwrap();
            write(&self.at(to), text.replace("@BINDIR@", &bin));
        }
        for name in PROGRAMS {
            let to = self.at(".local/bin").join(name);
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            let mut bytes = std::fs::read(env!("CARGO_BIN_EXE_agentsi")).unwrap();
            bytes.extend_from_slice(b"0.2.0");
            std::fs::write(&to, bytes).unwrap();
        }
        write(&self.at(".config/agentsi/home"), "/data/of/the/owner\n");
        let folder = self.at("agentsi-0.2.0");
        write(
            &folder.join(".claude-plugin/marketplace.json"),
            "{\n  \"name\": \"agentsi\"\n}\n",
        );
        write(
            &self.at(".fake/claude.json"),
            json!({
                "market": {"name": "agentsi", "source": "directory", "path": folder},
                "plugin": {"id": "agentsi@agentsi", "version": "0.2.0", "scope": "user", "enabled": false},
            })
            .to_string(),
        );
        write(&self.at(".claude/plugins/known_marketplaces.json"), "{}");
    }
}

fn output(c: &mut Command) -> (bool, String) {
    let out = c.output().unwrap();
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    (out.status.success(), text)
}

#[test]
fn a_first_install_leaves_no_path_of_the_user_in_a_file() {
    let m = Machine::new();
    let out = m.installed();
    let home = m.home().display().to_string();
    for (file, bytes) in m.files() {
        assert!(
            !String::from_utf8_lossy(&bytes).contains(&home)
                || file.starts_with(".local/bin/agentsi"),
            "{file} holds the path of the home"
        );
    }
    // The programs are excluded above only because a debug build may name the build folder.
    assert!(!m.read(".local/bin/agentsi-uninstall").contains(&home));
    assert!(
        m.read(".config/systemd/user/agentsi-core.service")
            .contains("ExecStart=\"%h/.local/bin/agentsi-core\" serve\n")
    );
    assert!(
        m.read(".config/systemd/user/agentsi-pill.service")
            .contains("ExecStart=\"%h/.local/bin/agentsi-pill\"\n")
    );
    assert!(
        m.read(".local/share/applications/agentsi.desktop")
            .contains("\nExec=agentsi-app\n")
    );
    // The core makes its data itself, in the one place.
    assert!(!m.at(".config/agentsi/home").exists());
    assert!(!m.at(".local/share/agentsi").exists());
    assert_eq!(m.market()["repo"], "matiaslapolla/agentsi");
    assert_eq!(m.market()["ref"], format!("v{VERSION}"));
    assert_eq!(m.plugin()["version"], VERSION);
    assert!(m.at(".fake/active-agentsi-core.service").exists(), "{out}");
    assert!(m.at(".fake/active-agentsi-pill.service").exists(), "{out}");
}

#[test]
fn another_bin_folder_is_named_under_the_home_of_the_unit() {
    let m = Machine::new();
    let bin = m.at("my bin").display().to_string();
    let (ok, out) = m.install(&["--yes", "--bin-dir", &bin]);
    assert!(ok, "{out}");
    let unit = m.read(".config/systemd/user/agentsi-core.service");
    assert!(
        unit.contains("ExecStart=\"%h/my bin/agentsi-core\" serve\n"),
        "{unit}"
    );
    assert!(unit.contains("PATH=%h/my bin:%h/.local/bin:"), "{unit}");
    assert!(
        m.read(".config/systemd/user/agentsi-pill.service")
            .contains("ExecStart=\"%h/my bin/agentsi-pill\"\n")
    );
}

#[test]
fn it_lists_the_changes_and_changes_nothing_without_a_yes() {
    let m = Machine::new();
    for args in [&[][..], &["--dry-run"]] {
        let (ok, out) = m.install(args);
        assert_eq!(ok, args == ["--dry-run"], "{out}");
        assert!(out.contains("agentsi-core.service"), "{out}");
        assert!(out.contains("Claude Code plugin"), "{out}");
        assert!(m.files().is_empty(), "{out}");
    }
    let out = m.answer("n");
    assert!(
        out.contains("Go on?") && out.contains("Nothing changed."),
        "{out}"
    );
    assert!(m.files().is_empty());
    assert!(!m.log("claude").contains("add"));
    let out = m.answer("y");
    assert!(m.at(".local/bin/agentsi-core").exists(), "{out}");
}

#[test]
fn a_second_run_is_an_update_and_keeps_data_and_edited_files() {
    let m = Machine::new();
    m.installed();
    let out = m.installed();
    assert!(out.contains("Nothing to change"), "{out}");

    let data = ".local/share/agentsi/data/agentsi.db";
    write(&m.at(data), "mine");
    let unit = ".config/systemd/user/agentsi-core.service";
    let edited = m.read(unit) + "# mine\n";
    write(&m.at(unit), &edited);
    let newer = m.path("pkg/bin/agentsi-pill");
    let mut bytes = std::fs::read(&newer).unwrap();
    bytes.push(0);
    std::fs::write(&newer, &bytes).unwrap();
    std::fs::write(m.at(".fake/systemctl"), "").unwrap();

    let out = m.installed();
    assert!(out.contains("updated "), "{out}");
    assert!(out.contains("agentsi-core.service stays as it is"), "{out}");
    assert_eq!(m.read(data), "mine");
    assert_eq!(m.read(unit), edited);
    assert_eq!(
        std::fs::read(m.at(".local/bin/agentsi-pill")).unwrap(),
        bytes
    );
    assert!(
        m.log("systemctl")
            .contains("--user restart agentsi-pill.service")
    );
}

#[test]
fn a_file_of_the_user_is_never_replaced() {
    // A script of the user with the name of a program stops the install before any change.
    let m = Machine::new();
    program(
        &m.at(".local/bin/agentsi"),
        "#!/bin/sh\nAGENTSI_CORE_SOCKET=x\n",
    );
    let before = m.files();
    let (ok, out) = m.install(&["--yes"]);
    assert!(
        !ok && out.contains("not a file that AgentSI wrote"),
        "{out}"
    );
    assert_eq!(m.files(), before);

    // A link of the user and a desktop entry of the user stay, and the rest is installed.
    let m = Machine::new();
    let unit = m.at(".config/systemd/user/agentsi-core.service");
    std::fs::create_dir_all(unit.parent().unwrap()).unwrap();
    symlink("/dev/null", &unit).unwrap();
    let entry = ".local/share/applications/agentsi.desktop";
    write(&m.at(entry), "[Desktop Entry]\nExec=/opt/other\n");
    write(
        &m.at(".fake/claude.json"),
        json!({"market": {"name": "agentsi", "source": "github", "repo": "someone/else"}})
            .to_string(),
    );
    write(&m.at(".claude/plugins/known_marketplaces.json"), "{}");
    let out = m.installed();
    assert!(unit.is_symlink(), "{out}");
    assert_eq!(m.read(entry), "[Desktop Entry]\nExec=/opt/other\n");
    assert_eq!(m.market()["repo"], "someone/else");
    assert!(
        !m.log("systemctl").contains("enable --now agentsi-core"),
        "{out}"
    );
}

#[test]
fn a_link_at_the_name_of_the_new_file_sends_nothing_elsewhere() {
    let m = Machine::new();
    let other = m.at("other.txt");
    write(&other, "mine");
    std::fs::create_dir_all(m.at(".local/bin")).unwrap();
    std::os::unix::fs::symlink(&other, m.at(".local/bin/.agentsi.new")).unwrap();
    let (ok, out) = m.install(&["--yes"]);
    assert!(ok, "{out}");
    assert_eq!(m.read("other.txt"), "mine");
    let program = m.at(".local/bin/agentsi").symlink_metadata().unwrap();
    assert!(program.is_file());
}

#[test]
fn an_install_of_0_2_0_updates_in_place_and_ends_no_terminal() {
    let m = Machine::new();
    m.with_0_2_0();
    for unit in ["agentsi-core.service", "agentsi-pill.service"] {
        write(&m.at(&format!(".fake/active-{unit}")), "");
        write(&m.at(&format!(".fake/enabled-{unit}")), "");
    }
    write(&m.at(".fake/pids-agentsi-app"), "4242\n");

    let out = m.installed();
    assert!(
        out.contains("replaces the file that holds an absolute path"),
        "{out}"
    );
    assert!(
        out.contains("old Claude Code plugin from the local folder"),
        "{out}"
    );
    assert!(out.contains("Restart core"), "{out}");
    assert!(out.contains("Close it and open it again"), "{out}");
    let calls = m.log("systemctl");
    assert!(!calls.contains("restart agentsi-core"), "{calls}");
    assert!(!calls.contains("stop"), "{calls}");
    assert!(calls.contains("restart agentsi-pill"), "{calls}");

    for (file, bytes) in m.files() {
        if !file.starts_with(".local/bin/") {
            let text = String::from_utf8_lossy(&bytes).into_owned();
            assert!(!text.contains(&m.home().display().to_string()), "{file}");
        }
    }
    assert_eq!(m.read(".config/agentsi/home"), "/data/of/the/owner\n");
    assert_eq!(m.market()["repo"], "matiaslapolla/agentsi");
    assert_eq!(m.plugin()["version"], VERSION);
    assert_eq!(m.plugin()["enabled"], false, "it was disabled before");
}

#[test]
fn the_old_plugin_stays_when_the_new_one_cannot_be_had() {
    for failure in ["offline", "add-fails"] {
        let m = Machine::new();
        m.with_0_2_0();
        write(&m.at(&format!(".fake/{failure}")), "");
        let (ok, out) = m.install(&["--yes"]);
        assert!(!ok, "{out}");
        assert_eq!(m.market()["source"], "directory", "{failure}: {out}");
        assert_eq!(m.plugin()["id"], "agentsi@agentsi", "{failure}: {out}");
    }
}

#[test]
fn a_build_from_a_checkout_replaces_the_old_plugin() {
    let m = Machine::new();
    m.with_0_2_0();
    std::fs::remove_file(m.path("pkg/VERSION")).unwrap();
    let out = m.installed();
    assert_eq!(m.market()["source"], "github", "{out}");
    assert_eq!(m.market()["ref"], Value::Null, "{out}");
}

#[test]
fn an_update_stays_in_the_bin_folder_of_the_install() {
    let m = Machine::new();
    let bin = m.at("bin").display().to_string();
    let (ok, out) = m.install(&["--yes", "--bin-dir", &bin]);
    assert!(ok, "{out}");
    let out = m.installed();
    assert!(out.contains("Nothing to change"), "{out}");
    assert!(!m.at(".local/bin/agentsi").exists());
}

#[test]
fn a_machine_with_no_systemd_session_or_no_claude_says_so() {
    let m = Machine::new();
    write(&m.at(".fake/no-systemd"), "");
    let (ok, out) = m.install(&["--yes"]);
    assert!(!ok && out.contains("installed but not started"), "{out}");
    assert!(m.at(".local/bin/agentsi-core").exists());

    let m = Machine::new();
    std::fs::remove_file(m.path("fakes/claude")).unwrap();
    let out = m.installed();
    assert!(out.contains("Claude Code is not installed"), "{out}");
}

#[test]
fn with_no_wayland_session_the_pill_is_enabled_and_not_started() {
    let m = Machine::new();
    let (ok, out) = output(
        m.command("setsid")
            .env_remove("WAYLAND_DISPLAY")
            .args(["-w", "sh"])
            .arg(m.path("pkg/install.sh"))
            .arg("--yes"),
    );
    assert!(ok, "{out}");
    assert!(m.at(".fake/enabled-agentsi-pill.service").exists(), "{out}");
    assert!(!m.at(".fake/active-agentsi-pill.service").exists(), "{out}");
    assert!(m.at(".fake/active-agentsi-core.service").exists(), "{out}");
}

#[test]
fn the_uninstall_removes_what_it_wrote_and_keeps_the_data() {
    let m = Machine::new();
    m.installed();
    let data = ".local/share/agentsi/data/agentsi.db";
    write(&m.at(data), "mine");
    let pill = ".config/systemd/user/agentsi-pill.service";
    let edited = m.read(pill) + "# mine\n";
    write(&m.at(pill), &edited);
    write(&m.at(".fake/pids-agentsi-core"), "7\n");
    std::fs::write(m.at(".fake/systemctl"), "").unwrap();
    let uninstall = m.at(".local/bin/agentsi-uninstall");

    let before = m.files();
    let (ok, out) = m.run(&uninstall, &[]);
    assert!(!ok, "no terminal to ask on: {out}");
    assert_eq!(m.files(), before);

    let (ok, out) = m.run(&uninstall, &["--yes"]);
    assert!(ok, "{out}");
    let root = m.at(".local/share/agentsi/data").display().to_string();
    assert!(out.contains(&format!("Your data stays in {root}")), "{out}");
    let left: Vec<String> = m.files().into_iter().map(|(file, _)| file).collect();
    assert_eq!(left, [pill, data], "{out}");
    assert_eq!(m.read(pill), edited);
    assert_eq!(m.read(data), "mine");
    assert!(m.log("claude").contains("marketplace remove agentsi"));
    let calls = m.log("systemctl");
    assert!(
        calls.contains("--user disable agentsi-core.service"),
        "{calls}"
    );
    assert!(
        !calls.contains("stop") && !calls.contains("disable --now agentsi-core"),
        "{calls}"
    );
}

/// The package of `scripts/dist.sh`, through the script that the one command downloads.
#[test]
fn the_one_command_installs_the_release_package() {
    let m = Machine::new();
    let target = m.path("target/release");
    std::fs::create_dir_all(&target).unwrap();
    for name in PROGRAMS {
        std::fs::copy(env!("CARGO_BIN_EXE_agentsi"), target.join(name)).unwrap();
    }
    let out = m.path("release");
    let (ok, text) = output(
        Command::new("sh")
            .arg(repo().join("scripts/dist.sh"))
            .args(["--tag", &format!("v{VERSION}"), "--out"])
            .arg(&out)
            .env("CARGO_TARGET_DIR", m.path("target")),
    );
    assert!(ok, "{text}");
    let get = m.path("get-agentsi.sh");
    let script = std::fs::read_to_string(repo().join("packaging/get-agentsi.sh")).unwrap();
    write(
        &get,
        script.replace("version=@VERSION@\n", &format!("version={VERSION}\n")),
    );
    let run = || {
        output(
            m.command("setsid")
                .args(["-w", "sh"])
                .arg(&get)
                .arg("--yes")
                .env("AGENTSI_RELEASE_URL", format!("file://{}", out.display()))
                .env(
                    "PATH",
                    format!(
                        "{}:{}",
                        m.path("fakes").display(),
                        std::env::var("PATH").unwrap()
                    ),
                ),
        )
    };
    let tarball = out.join(format!("agentsi-v{VERSION}-linux-x86_64.tar.gz"));
    if cfg!(target_arch = "x86_64") {
        let good = std::fs::read(&tarball).unwrap();
        std::fs::write(&tarball, b"changed").unwrap();
        let (ok, text) = run();
        assert!(!ok && text.contains("SHA-256"), "{text}");
        assert!(m.files().is_empty());
        std::fs::write(&tarball, good).unwrap();
        let (ok, text) = run();
        assert!(ok, "{text}");
        assert_eq!(m.market()["ref"], format!("v{VERSION}"));
        assert!(m.at(".local/bin/agentsi-uninstall").exists());
    }
}
