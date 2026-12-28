#!/bin/sh
# Installs, updates or removes AgentSI for the current user. It changes nothing outside $HOME.
# It lists what it will change and asks before it changes anything. It never deletes data, and it
# never replaces or removes a file that AgentSI did not write.
#
#   install.sh [--yes] [--dry-run] [--from <dir>] [--bin-dir <dir>] [--data-root <dir>]
#              [--no-enable] [--no-plugin]
#   install.sh --uninstall [--yes] [--dry-run] [--bin-dir <dir>]
#   agentsi-uninstall [--yes] [--dry-run]     (this script, as installed next to the programs)
#
#   --yes            Do not ask.
#   --dry-run        Only list the changes.
#   --from <dir>     Folder with the built programs. Default: bin/ next to this script (a release
#                    package), else target/release of this checkout.
#   --bin-dir <dir>  Where the programs go. Default: ~/.local/bin. It must be inside $HOME.
#   --data-root <dir> The data root for a first install. Default:
#                    ${XDG_DATA_HOME:-~/.local/share}/agentsi/data. The script names it in
#                    ~/.config/agentsi/home and makes an empty registry there. It never changes an
#                    existing data root, home file or registry.
#   --no-enable      Install the services, but do not enable or start them.
#   --no-plugin      Leave the Claude Code plugin as it is.
#   --enable         The default. Kept for older instructions.
#   --uninstall      Remove the programs, the services, the desktop entry and the plugin. Keep the data.
#
# Installs: agentsi and agentsi-core (required), agentsi-app and agentsi-pill (a headless machine
# has no use for them: the script warns and goes on when they are missing), agentsi-uninstall, the
# systemd user units (macOS: a launchd agent), with the app its desktop entry and icon, and the
# Claude Code plugin from GitHub. A second run is an update. It never restarts a core that runs,
# because that ends the open terminals.
set -eu

self=$(basename "$0")
here=$(cd "$(dirname "$0")" && pwd)
from="$here/../target/release"
[ -d "$here/bin" ] && from="$here/bin"
: "${HOME:?HOME is not set}"
# With a trailing /, the pattern "$HOME"/* of guard_home_path matches no path.
[ "$HOME" = / ] || HOME=${HOME%/}
bin_dir=""
data_root=""
enable=1
plugin=1
dry=0
yes=0
mode=install
if [ "$self" = agentsi-uninstall ]; then mode=uninstall; bin_dir=$here; fi

die() { echo "install.sh: $*" >&2; exit 1; }
say() { echo "$*"; }

while [ $# -gt 0 ]; do
  case "$1" in
    --from) from=${2:?--from needs a folder}; shift 2 ;;
    --bin-dir) bin_dir=${2:?--bin-dir needs a folder}; shift 2 ;;
    --data-root) data_root=${2:?--data-root needs a folder}; shift 2 ;;
    --enable) enable=1; shift ;;
    --no-enable) enable=0; shift ;;
    --no-plugin) plugin=0; shift ;;
    --dry-run) dry=1; shift ;;
    --yes) yes=1; shift ;;
    --uninstall) mode=uninstall; shift ;;
    -h|--help) awk 'NR == 1 { next } /^set -eu$/ { exit } { sub(/^# ?/, ""); print }' "$0"; exit 0 ;;
    *) echo "install.sh: unknown option $1" >&2; exit 2 ;;
  esac
done

config_home="${XDG_CONFIG_HOME:-$HOME/.config}"
data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
home_file="$config_home/agentsi/home"
# What this script wrote: one "<sha256>  <path under $HOME>" line for each file.
manifest="$config_home/agentsi/installed"
unit_dir="$config_home/systemd/user"
entry="$data_home/applications/agentsi.desktop"
icon="$data_home/icons/hicolor/scalable/apps/agentsi.svg"
plist="$HOME/Library/LaunchAgents/dev.agentsi.core.plist"
# Without --bin-dir, an update and an uninstall use the folder of the install.
if [ -z "$bin_dir" ] && [ -f "$manifest" ]; then
  found=$(sed -n 's|^[0-9a-f]*  \(.*\)/agentsi-uninstall$|\1|p' "$manifest" | head -n 1)
  case "$found" in "") ;; /*) bin_dir=$found ;; *) bin_dir="$HOME/$found" ;; esac
fi
[ -n "$bin_dir" ] || bin_dir="$HOME/.local/bin"
claude_dir="${CLAUDE_CONFIG_DIR:-$HOME/.claude}"
repo=matiaslapolla/agentsi
repo_url="https://github.com/$repo.git"
programs="agentsi agentsi-core agentsi-app agentsi-pill"
os=$(uname -s)
case "$os" in Linux|Darwin) ;; *) die "unsupported system $os" ;; esac

# Stops unless the path is absolute, inside $HOME and free of "..": guard_home_path <name> <path>.
guard_home_path() {
  case "$2" in /*) ;; *) die "$1 must be an absolute path" ;; esac
  case "$2/" in "$HOME"/*) ;; *) die "$1 $2 is outside $HOME. This script changes nothing outside your home." ;; esac
  case "$2" in *..*) die "$1 must not hold .." ;; esac
}
# All checks come before the first change, so a bad path changes nothing.
guard_home_path --bin-dir "$bin_dir"
guard_home_path XDG_CONFIG_HOME "$config_home"
case "$data_root" in ""|/*) ;; *) die "--data-root must be an absolute path" ;; esac
bin_rel=${bin_dir#"$HOME"}
case "$bin_rel" in /*|"") ;; *) bin_rel="/$bin_rel" ;; esac
# The units and the agent hold this part of the path, inside double quotes and sed commands.
# shellcheck disable=SC1003 # a backslash
case "$bin_rel" in
  *'|'*|*'&'*|*'\'*|*'"'*|*"'"*|*'`'*|*'$'*|*'%'*|*'<'*) die "the bin folder holds |, &, <, a backslash, a quote, \`, \$ or %" ;;
esac

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
tab=$(printf '\t')
: > "$tmp/files"
: > "$tmp/plan"
: > "$tmp/notes"
change() { printf '  %-8s %s\n' "$1" "$2" >> "$tmp/plan"; }
note() { printf '  %s\n' "$*" >> "$tmp/notes"; }

sum() { if command -v sha256sum >/dev/null 2>&1; then sha256sum < "$1"; else shasum -a 256 < "$1"; fi | cut -d' ' -f1; }
under_home() { printf '%s' "${1#"$HOME"/}"; }

# The files of AgentSI 0.1.0 and 0.2.0, before the manifest, with their folders as placeholders.
released() {
  case "$1" in
    e5dd680170f49000da4719559aca88561800f9b65b1137e34699eff2b2ade826) ;; # core unit 0.1.0
    84b0cb0dc9ab7967b6d6f6f551448d78865286ffc8f3fbbc8386b1bb4ccc0511) ;; # core unit 0.2.0
    ec54dc4f69e4ece830ae3715bb5dce0b94a499b7f8013981428847b890db1325) ;; # pill unit 0.1.0
    1c32bd02fac92fd57f904e1e72aba00b0efd6e173590165946cc494465340223) ;; # pill unit 0.2.0
    e2cf0bc6156f6bb752078ed65378ad7e83ba526ab2db135acc5f3d17173bf1d4) ;; # desktop entry 0.2.0
    97e20813b657fdecf6bb3a41fe64c83fad5481e3351ddb75e80d0b068fb003eb) ;; # icon 0.2.0
    7922bf32205de20f117502ead80bd51afa704d73d176d523b3b4c8cfefc0685b) ;; # launchd agent 0.2.0
    *) return 1 ;;
  esac
}
# Puts the placeholders back into an installed file of 0.2.0: from_release <path> <kind>.
from_release() {
  case "$2" in
    core-unit) old_bin=$(sed -n 's|^ExecStart="\(.*\)/agentsi-core" serve$|\1|p' "$1"); old_home="" ;;
    pill-unit) old_bin=$(sed -n 's|^ExecStart="\(.*\)/agentsi-pill"$|\1|p' "$1"); old_home="" ;;
    desktop) old_bin=$(sed -n 's|^Exec="\(.*\)/agentsi-app"$|\1|p' "$1"); old_home="" ;;
    plist) old_bin=$(sed -n 's|^ *<string>\(.*\)/agentsi-core</string>$|\1|p' "$1"); old_home=$HOME ;;
    icon) released "$(sum "$1")"; return ;;
    *) return 1 ;;
  esac
  [ -n "$old_bin" ] || return 1
  OLD_BIN=$old_bin OLD_HOME=$old_home awk '
    function swap(s, a, b,   out, i) {
      if (a == "") return s
      while ((i = index(s, a))) { out = out substr(s, 1, i - 1) b; s = substr(s, i + length(a)) }
      return out s
    }
    { print swap(swap($0, ENVIRON["OLD_BIN"], "@BINDIR@"), ENVIRON["OLD_HOME"], "@HOME@") }' "$1" > "$tmp/old"
  released "$(sum "$tmp/old")"
}
# Whether AgentSI wrote the file, and nobody changed it since: ours <path> <kind>.
ours() {
  [ -f "$1" ] && [ ! -L "$1" ] || return 1
  if [ -f "$manifest" ] && grep -qxF "$(sum "$1")  $(under_home "$1")" "$manifest"; then return 0; fi
  case "$2" in
    # A program of an install before the manifest, or of `make install`.
    program) [ "$(head -c 4 "$1" | tail -c 3)" = ELF ] && grep -qa AGENTSI_CORE_SOCKET "$1" ;;
    *) from_release "$1" "$2" ;;
  esac
}

# Whether a user can talk to systemd. It is false in a container and in some ssh sessions.
sd=0
if [ "$os" = Linux ] && command -v systemctl >/dev/null 2>&1 && systemctl --user show-environment >/dev/null 2>&1; then sd=1; fi
# unit_is <active|enabled> <unit>
unit_is() { [ "$sd" = 1 ] && systemctl --user "is-$1" --quiet "$2" 2>/dev/null; }
# The pids of this user's processes with that name. Empty without pgrep.
pids_of() { if command -v pgrep >/dev/null 2>&1; then pgrep -u "$(id -u)" -x "$1" | tr '\n' ' ' | sed 's/ $//' || true; fi; }

claude=$(command -v claude || true)
if [ -z "$claude" ] && [ -x "$HOME/.local/bin/claude" ]; then claude="$HOME/.local/bin/claude"; fi
# The marketplace named agentsi: mk_kind is none, github (ours), folder (ours) or foreign.
mk_kind=none
mk_ref=""
mk_from=""
read_marketplace() {
  [ -n "$claude" ] || return 0
  # `claude` writes into a fresh home even to list, so ask it only when it knows a marketplace.
  [ -e "$claude_dir/plugins/known_marketplaces.json" ] || grep -qs '"agentsi"' "$claude_dir/settings.json" || return 0
  found=$("$claude" plugin marketplace list --json </dev/null 2>/dev/null | tr -d '\n' | tr '}' '\n' | grep '"name": *"agentsi"' | head -n 1) || return 0
  field() { printf '%s' "$found" | sed -n "s/.*\"$1\": *\"\([^\"]*\)\".*/\1/p"; }
  mk_ref=$(field ref)
  case "$(field source)" in
    github) mk_from=$(field repo); if [ "$mk_from" = "$repo" ]; then mk_kind=github; else mk_kind=foreign; fi ;;
    git)
      mk_from=$(field url)
      case "$mk_from" in *github.com[:/]"$repo"|*github.com[:/]"$repo".git) mk_kind=github ;; *) mk_kind=foreign ;; esac ;;
    directory|file)
      mk_from=$(field path)
      # 0.2.0 added the folder of its package or checkout. The folder can be gone by now.
      if [ ! -e "$mk_from" ] || grep -qs '"name": *"agentsi"' "$mk_from/.claude-plugin/marketplace.json"; then mk_kind=folder; else mk_kind=foreign; fi ;;
    *) mk_from="an unknown source"; mk_kind=foreign ;;
  esac
}
# The installed plugin of the user scope: "" (none), enabled or disabled; and its version.
plugin_state=""
plugin_version=""
read_plugin() {
  [ "$mk_kind" != none ] || return 0
  found=$("$claude" plugin list --json </dev/null 2>/dev/null | tr -d '\n' | tr '{' '\n' | grep '"id": *"agentsi@agentsi"' | grep '"scope": *"user"' | head -n 1) || return 0
  plugin_version=$(printf '%s' "$found" | sed -n 's/.*"version": *"\([^"]*\)".*/\1/p')
  case "$found" in *'"enabled": false'*|*'"enabled":false'*) plugin_state=disabled ;; ?*) plugin_state=enabled ;; esac
}

# Asks before the first change. With `curl | sh`, stdin is the script, so the answer comes from the terminal.
confirm() {
  [ "$yes" = 0 ] || return 0
  ( : </dev/tty ) 2>/dev/null || die "there is no terminal to ask on. Nothing changed. Run again with --yes."
  printf 'Go on? [y/N] '
  answer=""
  read -r answer </dev/tty || true
  case "$answer" in y|Y|yes|Yes) ;; *) say "Nothing changed."; exit 1 ;; esac
}
show_plan() {
  say "$1"
  cat "$tmp/plan"
  if [ -s "$tmp/notes" ]; then say "Notes:"; cat "$tmp/notes"; fi
}

# Where the data is, by the rules of the programs.
data_place() {
  place=${AGENTSI_HOME:-}
  if [ -z "$place" ] && [ -s "$home_file" ]; then place=$(head -n 1 "$home_file"); fi
  [ -n "$place" ] || place="$data_home/agentsi/data"
  # shellcheck disable=SC2088 # the file holds a literal ~
  case "$place" in
    "~") place=$HOME ;;
    "~/"*) place="$HOME/${place#??}" ;;
    /*) ;;
    *) place="$HOME/$place" ;;
  esac
  printf '%s' "$place"
}

uninstall() {
  : > "$tmp/remove"
  # remove <path> <kind>
  remove() {
    [ -e "$1" ] || [ -L "$1" ] || return 0
    if ours "$1" "$2"; then
      printf '%s\n' "$1" >> "$tmp/remove"
      change remove "$1"
    else
      change keep "$1 (AgentSI did not write it, or you changed it)"
    fi
  }
  for p in $programs; do remove "$bin_dir/$p" program; done
  remove "$bin_dir/agentsi-uninstall" script
  if [ "$os" = Linux ]; then
    remove "$unit_dir/agentsi-core.service" core-unit
    remove "$unit_dir/agentsi-pill.service" pill-unit
    remove "$entry" desktop
    remove "$icon" icon
    for unit in agentsi-core agentsi-pill; do
      grep -qxF "$unit_dir/$unit.service" "$tmp/remove" || continue
      if [ "$sd" = 1 ]; then change service "disable $unit$([ "$unit" = agentsi-pill ] && echo ' and stop it')"; fi
    done
  else
    remove "$plist" plist
  fi
  if [ "$plugin" = 1 ]; then
    read_marketplace
    case "$mk_kind" in
      github|folder) change plugin "remove the Claude Code plugin and its marketplace" ;;
      foreign) note "The Claude Code marketplace agentsi comes from $mk_from, so it stays." ;;
      none) [ -n "$claude" ] || note "Claude Code is not installed, so its plugin stays as it is." ;;
    esac
  fi
  core_running=""
  if unit_is active agentsi-core.service || [ -n "$(pids_of agentsi-core)" ]; then
    core_running=1
    note "The core runs. It keeps running, with your open terminals, until you log out or stop it."
  fi
  if [ ! -s "$tmp/plan" ]; then
    say "Nothing to remove. Your data is in $(data_place)."
    return 0
  fi
  note "Your data stays in $(data_place), and your settings in $config_home/agentsi."
  show_plan "AgentSI will be removed. This is what changes:"
  if [ "$dry" = 1 ]; then say "Nothing changed (--dry-run)."; return 0; fi
  confirm
  if [ "$plugin" = 1 ]; then
    case "$mk_kind" in
      github|folder) "$claude" plugin marketplace remove agentsi </dev/null || die "Claude Code did not remove the plugin, so nothing else was removed. Run this again, or with --no-plugin." ;;
    esac
  fi
  if [ "$sd" = 1 ]; then
    # The core is not stopped: its terminals would end.
    if grep -qxF "$unit_dir/agentsi-core.service" "$tmp/remove"; then systemctl --user disable agentsi-core.service >/dev/null 2>&1 || true; fi
    if grep -qxF "$unit_dir/agentsi-pill.service" "$tmp/remove"; then systemctl --user disable --now agentsi-pill.service >/dev/null 2>&1 || true; fi
  fi
  while IFS= read -r f; do rm -f "$f"; say "removed $f"; done < "$tmp/remove"
  rm -f "$manifest"
  if [ "$sd" = 1 ]; then systemctl --user daemon-reload || true; fi
  say "Removed. Your data stays in $(data_place). Your settings stay in $config_home/agentsi, and the voice models in $data_home/agentsi."
  [ -z "$core_running" ] || say "To stop the core now (this ends its open terminals), log out or end the process agentsi-core."
}

if [ "$mode" = uninstall ]; then uninstall; exit; fi

[ -d "$from" ] || die "no folder $from. Build first (cargo build --release) or pass --from."
from=$(cd "$from" && pwd)
for p in agentsi agentsi-core; do
  [ -x "$from/$p" ] || die "$from/$p is missing or not executable."
done
# A program built on a newer system stops at once with a glibc error. Find it before the copy.
"$from/agentsi-core" --version >/dev/null 2>&1 || die "$from/agentsi-core does not run here. $("$from/agentsi-core" --version 2>&1 | head -1)"
version=$("$from/agentsi" --version | awk '{ print $2; exit }')
# A release package names its tag. The plugin then comes from the same version as the programs.
tag=""
if [ -f "$here/VERSION" ]; then tag=$(sed -n 's/^tag //p' "$here/VERSION"); fi

have_app=0
have_pill=0
[ -x "$from/agentsi-app" ] && have_app=1
[ -x "$from/agentsi-pill" ] && have_pill=1
for p in agentsi-app agentsi-pill; do
  [ -x "$from/$p" ] || note "warning: $from/$p not found. Skipped."
done
# The script writes under XDG_DATA_HOME only for the desktop entry and for the default data root.
first_root=0
if [ -z "${AGENTSI_HOME:-}" ] && [ ! -s "$home_file" ]; then first_root=1; fi
if { [ "$have_app" = 1 ] && [ "$os" = Linux ]; } || { [ "$first_root" = 1 ] && [ -z "$data_root" ]; }; then
  guard_home_path XDG_DATA_HOME "$data_home"
fi

# Plans one file: plan_file <new content> <target> <kind> <mode>.
plan_file() {
  old=""
  if [ ! -e "$2" ] && [ ! -L "$2" ]; then
    what=install
  elif [ -f "$2" ] && [ ! -L "$2" ] && cmp -s "$1" "$2"; then
    what=same
  elif ours "$2" "$3"; then
    what=update
    case "$3" in
      core-unit|pill-unit) if grep -q '^ExecStart="/' "$2"; then old=" (replaces the file that holds an absolute path)"; fi ;;
      desktop) if grep -q '^Exec="/' "$2"; then old=" (replaces the file that holds an absolute path)"; fi ;;
    esac
  else
    case "$3" in program|script) die "$2 is not a file that AgentSI wrote. Move it away, then run this again. Nothing changed." ;; esac
    what=keep
  fi
  printf '%s\t%s\t%s\t%s\n' "$what" "$1" "$2" "$4" >> "$tmp/files"
  case "$what" in
    same) ;;
    keep) note "$2 stays as it is: AgentSI did not write it, or you changed it." ;;
    *) change "$what" "$2$old" ;;
  esac
}
# Whether the plan installs or updates the target, or keeps it as it is.
planned() { TARGET=$1 awk -F '\t' -v what="$2" '$3 == ENVIRON["TARGET"] && $1 ~ what { found = 1 } END { exit !found }' "$tmp/files"; }
changes() { planned "$1" '^(install|update)$'; }
kept() { planned "$1" '^keep$'; }

# The templates name the default bin folder. Another one inside $HOME takes its place.
render() {
  out="$tmp/$(basename "$1")"
  sed -e "s|\"%h/.local/bin/|\"%h$bin_rel/|g" -e "s|\$HOME/.local/bin/agentsi|\$HOME$bin_rel/agentsi|g" "$1" > "$out"
  if [ "$bin_rel" != /.local/bin ]; then
    sed -e "s|PATH=%h/.local/bin:|PATH=%h$bin_rel:%h/.local/bin:|" -e "s|PATH=\"\$HOME/.local/bin:|PATH=\"\$HOME$bin_rel:\$HOME/.local/bin:|" "$out" > "$out.2"
    mv "$out.2" "$out"
  fi
  printf '%s' "$out"
}

for p in $programs; do
  [ -x "$from/$p" ] || continue
  plan_file "$from/$p" "$bin_dir/$p" program 755
done
plan_file "$here/$self" "$bin_dir/agentsi-uninstall" script 755
if [ "$os" = Linux ]; then
  plan_file "$(render "$here/systemd/agentsi-core.service")" "$unit_dir/agentsi-core.service" core-unit 644
  [ "$have_pill" = 0 ] || plan_file "$(render "$here/systemd/agentsi-pill.service")" "$unit_dir/agentsi-pill.service" pill-unit 644
  if [ "$have_app" = 1 ]; then
    plan_file "$here/applications/agentsi.desktop" "$entry" desktop 644
    plan_file "$here/icons/agentsi.svg" "$icon" icon 644
  fi
else
  plan_file "$(render "$here/launchd/dev.agentsi.core.plist")" "$plist" plist 644
fi

# The data root of a first install: the home file names it, and it holds an empty registry.
new_root=""
if [ -n "${AGENTSI_HOME:-}" ]; then
  note "AGENTSI_HOME is set ($AGENTSI_HOME). The data root stays as it is."
elif [ "$first_root" = 1 ]; then
  new_root=${data_root:-$data_home/agentsi/data}
  change create "$home_file (data root $new_root)"
  [ -e "$new_root/agentsi.config.json" ] || change create "$new_root/agentsi.config.json (empty registry)"
fi

app_pids=$(pids_of agentsi-app)
core_pids=$(pids_of agentsi-core)
core_runs=0
if unit_is active agentsi-core.service || [ -n "$core_pids" ]; then core_runs=1; fi
core_new=0
if changes "$bin_dir/agentsi-core" || changes "$unit_dir/agentsi-core.service"; then core_new=1; fi
# What to do with each service: "", enable, start (enable and start) or restart.
core_do=""
pill_do=""
if [ "$sd" = 1 ]; then
  if [ "$enable" = 1 ] && ! kept "$unit_dir/agentsi-core.service"; then
    if [ "$core_runs" = 1 ]; then
      unit_is enabled agentsi-core.service || core_do=enable
    elif ! unit_is enabled agentsi-core.service || ! unit_is active agentsi-core.service; then
      core_do=start
    fi
  fi
  if [ "$have_pill" = 1 ]; then
    if unit_is active agentsi-pill.service; then
      if changes "$bin_dir/agentsi-pill" || changes "$unit_dir/agentsi-pill.service"; then pill_do=restart; fi
      if [ "$enable" = 1 ] && ! unit_is enabled agentsi-pill.service && ! kept "$unit_dir/agentsi-pill.service"; then change service "enable agentsi-pill"; fi
    elif [ "$enable" = 1 ] && ! kept "$unit_dir/agentsi-pill.service"; then
      # Started outside a Wayland session, the pill stops at once and systemd starts it again and again.
      if [ -z "$(pids_of agentsi-pill)" ] && [ -n "${WAYLAND_DISPLAY:-}" ]; then
        pill_do=start
      elif ! unit_is enabled agentsi-pill.service; then
        pill_do=enable
        note "The pill starts with your next Wayland desktop session."
      fi
    fi
  fi
  case "$core_do" in start) change service "enable and start agentsi-core" ;; enable) change service "enable agentsi-core" ;; esac
  case "$pill_do" in start) change service "enable and start agentsi-pill" ;; enable) change service "enable agentsi-pill" ;; restart) change service "restart agentsi-pill" ;; esac
elif [ "$os" = Linux ] && [ "$enable" = 1 ]; then
  note "warning: there is no systemd user session here, so the services cannot be enabled or started."
fi

# add, update, replace or "" (leave the plugin).
plugin_do=""
plugin_source="$repo${tag:+#$tag}"
if [ "$plugin" = 1 ]; then
  if [ -z "$claude" ]; then
    note "warning: Claude Code is not installed, so its plugin is skipped. Install Claude Code, then run this again."
  elif ! command -v git >/dev/null 2>&1; then
    note "warning: git is not installed, so the Claude Code plugin is skipped. Install it (Ubuntu: sudo apt-get install git), then run this again."
  else
    read_marketplace
    read_plugin
    case "$mk_kind" in
      none) plugin_do=add; change plugin "add the Claude Code plugin from GitHub, $plugin_source" ;;
      github)
        if [ "$mk_ref" != "$tag" ]; then
          plugin_do=replace
          change plugin "replace the Claude Code plugin of $repo${mk_ref:+#$mk_ref} with $plugin_source (Claude Code removes the old one first)"
        elif [ -z "$tag" ] || [ -z "$plugin_state" ] || [ "$plugin_version" != "$version" ]; then
          plugin_do=update
          change plugin "update the Claude Code plugin from $plugin_source"
        fi ;;
      folder)
        plugin_do=replace
        change plugin "replace the old Claude Code plugin from the local folder $mk_from with $plugin_source (Claude Code removes the old one first)" ;;
      foreign) note "The Claude Code marketplace agentsi comes from $mk_from. AgentSI did not add it, so it stays." ;;
    esac
    if [ -z "$tag" ] && [ -n "$plugin_do" ]; then note "This is not a release package, so the plugin comes from the main branch of $repo."; fi
  fi
fi

# What the programs need to run, and what some features need.
if [ "$os" = Linux ] && command -v ldd >/dev/null 2>&1; then
  missing=$(for p in $programs; do [ -x "$from/$p" ] && ldd "$from/$p" 2>/dev/null; done | awk '/not found/ { print $1 }' | sort -u | tr '\n' ' ')
  [ -z "$missing" ] || note "warning: these libraries are missing: $missing. Ubuntu: sudo apt-get install libasound2t64 libxkbcommon0 libxkbcommon-x11-0 libxcb1 libfontconfig1 libfreetype6 libvulkan1 mesa-vulkan-drivers"
fi
if [ "$os" = Linux ]; then
  command -v bwrap >/dev/null 2>&1 || note "Story sessions need bwrap (Ubuntu: sudo apt-get install bubblewrap)."
fi
case ":$PATH:" in
  *":$bin_dir:"*) ;;
  *) note "warning: $bin_dir is not on your PATH. Log out and in again, or add it to your shell profile. The launcher and Claude Code need it." ;;
esac

if [ ! -s "$tmp/plan" ]; then
  say "AgentSI $version is up to date. Nothing to change."
  [ ! -s "$tmp/notes" ] || { say "Notes:"; cat "$tmp/notes"; }
  exit 0
fi
show_plan "AgentSI $version. This is what changes:"
if [ "$dry" = 1 ]; then say "Nothing changed (--dry-run)."; exit 0; fi
say "Nothing else changes. No data is deleted."
confirm

failed=0
fail() { say "warning: $*"; failed=1; }

# The manifest keeps the lines of files that this run does not install. Each file is recorded as
# soon as it is in place, so a run that stops half way can be run again.
mkdir -p "$config_home/agentsi"
[ -f "$manifest" ] || : > "$manifest"
while IFS="$tab" read -r what src dst file_mode; do
  [ "$what" != keep ] || continue
  if [ "$what" != same ]; then
    mkdir -p "$(dirname "$dst")"
    # Copy to a new name, then rename: a running program keeps working.
    new="$(dirname "$dst")/.$(basename "$dst").new"
    cp "$src" "$new"
    chmod "$file_mode" "$new"
    mv -f "$new" "$dst"
    case "$what" in install) say "installed $dst" ;; *) say "updated $dst" ;; esac
  fi
  rel=$(under_home "$dst")
  REL=$rel awk 'substr($0, 67) != ENVIRON["REL"]' "$manifest" > "$tmp/manifest"
  printf '%s  %s\n' "$(sum "$dst")" "$rel" >> "$tmp/manifest"
  cp "$tmp/manifest" "$manifest"
done < "$tmp/files"

if [ -n "$new_root" ]; then
  mkdir -p "$new_root"
  # A path under $HOME is written relative to it, so the file holds no user name.
  case "$new_root/" in "$HOME"/*) under_home "$new_root" ;; *) printf '%s' "$new_root" ;; esac > "$home_file"
  echo >> "$home_file"
  say "created $home_file (data root $new_root)"
  if [ ! -e "$new_root/agentsi.config.json" ]; then
    printf '%s\n' '{ "owner": { "name": "the owner", "language": "English" }, "products": [] }' > "$new_root/agentsi.config.json"
    say "created $new_root/agentsi.config.json (empty registry)"
  fi
fi

if [ "$os" = Linux ]; then
  if [ "$have_app" = 1 ] && command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q "$(dirname "$entry")" || true
  fi
  if [ "$sd" = 1 ]; then
    systemctl --user daemon-reload || fail "systemd did not reload its units."
    # service <unit> <what>
    service() {
      case "$2" in
        start) systemctl --user enable --now "$1" || { fail "$1 did not start. See: systemctl --user status $1"; return 0; } ;;
        enable) systemctl --user enable "$1" || { fail "$1 was not enabled."; return 0; } ;;
        restart)
          systemctl --user restart "$1" || true
          sleep 1
          unit_is active "$1" || { fail "$1 is not active after the restart. See: systemctl --user status $1"; return 0; } ;;
        *) return 0 ;;
      esac
      case "$2" in start) say "started $1" ;; enable) say "enabled $1" ;; restart) say "restarted $1" ;; esac
    }
    service agentsi-core.service "$core_do"
    if [ "$have_pill" = 1 ] && [ "$enable" = 1 ] && [ "$pill_do" = restart ] && ! unit_is enabled agentsi-pill.service && ! kept "$unit_dir/agentsi-pill.service"; then
      service agentsi-pill.service enable
    fi
    service agentsi-pill.service "$pill_do"
    if [ "$enable" = 0 ]; then
      unit_is enabled agentsi-core.service || say "The core service is not enabled. To enable it: systemctl --user enable --now agentsi-core"
      if [ "$have_pill" = 1 ] && ! unit_is enabled agentsi-pill.service; then say "The pill service is not enabled. It starts with the graphical session. To enable it: systemctl --user enable --now agentsi-pill"; fi
    fi
  elif [ "$enable" = 1 ]; then
    fail "the services are installed but not started. In a desktop session, run this again."
  fi
elif [ "$enable" = 1 ]; then
  if launchctl bootstrap "gui/$(id -u)" "$plist" 2>/dev/null; then say "loaded $plist"; else say "The core agent is loaded already, or did not load: $plist"; fi
fi

cl() { "$claude" plugin "$@" </dev/null; }
add_plugin() { cl marketplace add "$1" && cl install agentsi@agentsi; }
case "$plugin_do" in
  add) add_plugin "$plugin_source" || fail "the Claude Code plugin was not installed. Run this again to try again." ;;
  update)
    if ! cl marketplace update agentsi; then
      fail "the Claude Code plugin was not updated."
    elif [ -n "$plugin_state" ]; then
      cl update agentsi@agentsi || fail "the Claude Code plugin was not updated."
    else
      cl install agentsi@agentsi || fail "the Claude Code plugin was not installed."
    fi ;;
  replace)
    # Claude Code takes a new source only after the old one is gone. Check the new one first.
    if ! git ls-remote --exit-code "$repo_url" ${tag:+"refs/tags/$tag"} >/dev/null 2>&1; then
      fail "GitHub does not answer for $plugin_source, so the old plugin stays. Run this again later."
    elif ! cl marketplace remove agentsi; then
      fail "Claude Code did not remove the old plugin, so it stays."
    else
      if add_plugin "$plugin_source"; then
        say "replaced the old Claude Code plugin with $plugin_source"
      else
        case "$mk_kind" in folder) old_source=$mk_from ;; *) old_source="$repo${mk_ref:+#$mk_ref}" ;; esac
        add_plugin "$old_source" || true
        fail "the new Claude Code plugin was not installed. The script tried to put the old one back."
      fi
      [ "$plugin_state" != disabled ] || cl disable agentsi@agentsi || fail "the plugin was disabled before, and is enabled now."
    fi ;;
esac

if [ "$core_runs" = 1 ] && [ "$core_new" = 1 ]; then
  say "The core that runs is still the old version, and your open terminals stay open."
  say "When you are ready: close AgentSI, open it again and choose \"Restart core…\". This ends the terminals."
  [ "$have_app" = 1 ] || say "With no app: systemctl --user restart agentsi-core"
fi
if [ -n "$app_pids" ] && { changes "$bin_dir/agentsi-app" || [ "$core_new" = 1 ]; }; then
  say "The app that is open is still the old version. Close it and open it again."
fi
if [ "$failed" = 0 ]; then
  say "Done. To remove AgentSI and keep your data: $bin_dir/agentsi-uninstall"
else
  say "Not everything worked. Read the warnings above."
  exit 1
fi
