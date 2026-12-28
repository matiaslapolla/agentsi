#!/bin/sh
# Runs inside the container of test-install-container.sh, as an ordinary user.
# Never run this on a real machine: it calls install.sh.
set -eu
pkg=${1:?usage: test-inside.sh <packaging dir>}
fail() { echo "FAIL: $*" >&2; exit 1; }
command -v desktop-file-validate >/dev/null 2>&1 || fail "desktop-file-validate is missing. Use the image of packaging/test-image."

# Each install here skips the question and, with no user manager, the start of the services.
# The plugin has its own tests in crates/agentsi-cli/tests/install.rs.
inst() { sh "$pkg/install.sh" --yes --no-enable --no-plugin "$@"; }

echo "== dry run changes nothing"
sh "$pkg/install.sh" --from /in --dry-run
[ ! -e "$HOME/.local/bin" ] || fail "dry run made ~/.local/bin"
[ ! -e "$HOME/.config/systemd" ] || fail "dry run made the unit folder"
apps="$HOME/.local/share/applications"
icon="$HOME/.local/share/icons/hicolor/scalable/apps/agentsi.svg"
[ ! -e "$apps" ] || fail "dry run made the applications folder"
[ ! -e "$icon" ] || fail "dry run wrote the icon"

echo "== with no terminal and no --yes nothing changes"
if setsid -w sh "$pkg/install.sh" --from /in >/tmp/out 2>&1; then fail "installed without a yes"; fi
grep -q "Nothing changed" /tmp/out || fail "no reason given"
[ ! -e "$HOME/.local" ] || fail "changed without a yes"

echo "== a bin dir outside the home is refused"
if inst --from /in --bin-dir /usr/local/bin 2>/tmp/err; then fail "accepted /usr/local/bin"; fi
cat /tmp/err
grep -q "outside" /tmp/err || fail "no reason given"
if inst --from /in --bin-dir "$HOME/../root/bin" 2>/tmp/err; then fail "accepted .."; fi

# A stand-in for each of the four programs.
mkdir /tmp/four
cp /in/agentsi /in/agentsi-core /tmp/four/
cp /in/agentsi /tmp/four/agentsi-app
cp /in/agentsi /tmp/four/agentsi-pill

echo "== an XDG_DATA_HOME outside the home or relative is refused before any change"
for d in /tmp/outside-data rel/data; do
  if XDG_DATA_HOME="$d" inst --from /tmp/four 2>/tmp/err; then fail "accepted XDG_DATA_HOME=$d"; fi
  cat /tmp/err
  grep -q "XDG_DATA_HOME" /tmp/err || fail "no reason given for XDG_DATA_HOME=$d"
  [ ! -e "$HOME/.local/bin" ] || fail "XDG_DATA_HOME=$d: the bin dir changed before the check"
  [ ! -e "$HOME/.config/systemd" ] || fail "XDG_DATA_HOME=$d: the unit folder changed before the check"
  [ ! -e "$d" ] || fail "XDG_DATA_HOME=$d was written"
done

echo "== --help prints the header and stops before the code"
sh "$pkg/install.sh" --help >/tmp/out
grep -q -- "--dry-run" /tmp/out || fail "--help does not list --dry-run"
if grep -q "set -eu" /tmp/out; then fail "--help prints code"; fi

echo "== --data-root is gone: a clear message before any change"
if inst --from /in --data-root "$HOME/data" 2>/tmp/err; then fail "accepted --data-root"; fi
cat /tmp/err
grep -q "data-root is gone" /tmp/err || fail "no reason given for --data-root"
[ ! -e "$HOME/.local/bin" ] || fail "--data-root: the bin dir changed before the check"

echo "== a path with % or \$ is refused before any change"
for d in "$HOME/b%fin" "$HOME/b\$x"; do
  if inst --from /in --bin-dir "$d" 2>/tmp/err; then fail "accepted --bin-dir $d"; fi
  cat /tmp/err
  [ ! -e "$d" ] || fail "--bin-dir $d was made"
done

echo "== missing required program is refused"
mkdir /tmp/empty
if inst --from /tmp/empty 2>/tmp/err; then fail "accepted an empty folder"; fi
cat /tmp/err

echo "== install (the app and the pill are missing: a warning, not a failure)"
mkdir /tmp/two
cp /in/agentsi /in/agentsi-core /tmp/two/
inst --from /tmp/two
for p in agentsi agentsi-core; do [ -x "$HOME/.local/bin/$p" ] || fail "$p not installed"; done
"$HOME/.local/bin/agentsi-core" --version
"$HOME/.local/bin/agentsi" help | head -3
unit="$HOME/.config/systemd/user/agentsi-core.service"
[ -f "$unit" ] || fail "no unit"
grep -q "^ExecStart=\"%h/.local/bin/agentsi-core\" serve$" "$unit" || fail "ExecStart does not use %h"
if grep -q "@" "$unit"; then fail "a placeholder is left in the unit"; fi
[ ! -e "$HOME/.config/systemd/user/default.target.wants/agentsi-core.service" ] || fail "enabled without --enable"
[ ! -e "$HOME/.config/systemd/user/agentsi-pill.service" ] || fail "a pill unit without the pill program"
[ ! -e "$apps/agentsi.desktop" ] || fail "a desktop entry without the app program"
[ ! -e "$icon" ] || fail "an icon without the app program"

echo "== a headless second install ignores an XDG_DATA_HOME that it does not use"
XDG_DATA_HOME=/tmp/outside-unused inst --from /tmp/two >/tmp/out 2>&1 || { cat /tmp/out; fail "a headless second install stopped on XDG_DATA_HOME"; }
[ ! -e /tmp/outside-unused ] || fail "the unused XDG_DATA_HOME was written"

echo "== all four programs, custom bin dir, second run replaces the first"
inst --from /tmp/four --bin-dir "$HOME/bin2"
ls "$HOME/bin2"
[ "$(ls -A "$HOME/bin2" | wc -l)" = 5 ] || fail "expected 4 programs, agentsi-uninstall and no leftovers"
inst --from /tmp/four --bin-dir "$HOME/bin2"
pill="$HOME/.config/systemd/user/agentsi-pill.service"
[ -f "$pill" ] || fail "no pill unit"
grep -q "^ExecStart=\"%h/bin2/agentsi-pill\"$" "$pill" || fail "pill ExecStart not rendered"
if grep -q "@" "$pill"; then fail "a placeholder is left in the pill unit"; fi
grep -q "^WantedBy=graphical-session.target$" "$pill" || fail "the pill does not start with the graphical session"
[ ! -e "$HOME/.config/systemd/user/graphical-session.target.wants/agentsi-pill.service" ] || fail "pill enabled without --enable"
entry="$apps/agentsi.desktop"
[ -f "$entry" ] || fail "no desktop entry"
grep -q "^Exec=agentsi-app$" "$entry" || fail "Exec is not the program name"
grep -q "^Icon=agentsi$" "$entry" || fail "no Icon line"
grep -q "^StartupWMClass=agentsi-app$" "$entry" || fail "StartupWMClass is not the app id"
if grep -q "@" "$entry"; then fail "a placeholder is left in the desktop entry"; fi
desktop-file-validate "$entry" || fail "the desktop entry is not valid"
echo "desktop-file-validate: ok"
cmp -s "$icon" "$pkg/icons/agentsi.svg" || fail "the icon is not the packaged icon"
echo "== a dry run with the pill writes no unit"
rm "$pill"
rm "$entry" "$icon"
sh "$pkg/install.sh" --from /tmp/four --bin-dir "$HOME/bin2" --dry-run >/tmp/out
grep -q "agentsi-pill.service" /tmp/out || fail "the dry run does not name the pill unit"
grep -q "agentsi.desktop" /tmp/out || fail "the dry run does not name the desktop entry"
grep -q "agentsi.svg" /tmp/out || fail "the dry run does not name the icon"
[ ! -e "$pill" ] || fail "dry run wrote the pill unit"
[ ! -e "$entry" ] || fail "dry run wrote the desktop entry"
[ ! -e "$icon" ] || fail "dry run wrote the icon"
inst --from /tmp/four --bin-dir "$HOME/bin2"

echo "== a bin dir with a space gives one ExecStart argument"
sp="$HOME/my bin"
inst --from /tmp/four --bin-dir "$sp" >/dev/null
grep -q "^ExecStart=\"%h/my bin/agentsi-core\" serve$" "$unit" || fail "core ExecStart with a space not quoted"
grep -q "^ExecStart=\"%h/my bin/agentsi-pill\"$" "$pill" || fail "pill ExecStart with a space not quoted"
grep -q "^Environment=\"PATH=%h/my bin:" "$unit" || fail "PATH with a space not quoted"

echo "== restart: a fake systemctl and a fake pgrep, because the container has no user manager"
fake=/tmp/fake
mkdir -p "$fake/bin"
cat > "$fake/bin/systemctl" <<'EOF'
#!/bin/sh
echo "$*" >> /tmp/fake/calls
unit=${*##* }
case "$*" in
  "--user show-environment") exit 0 ;;
  "--user is-active --quiet "*) [ -e "/tmp/fake/active-$unit" ] ;;
  "--user is-enabled --quiet "*) [ -e "/tmp/fake/enabled-$unit" ] ;;
  "--user restart "*) if [ -e "/tmp/fake/dies-$unit" ]; then rm -f "/tmp/fake/active-$unit"; fi ;;
  *) exit 0 ;;
esac
EOF
cat > "$fake/bin/pgrep" <<'EOF'
#!/bin/sh
name=${*##* }
[ -s "/tmp/fake/pids-$name" ] && cat "/tmp/fake/pids-$name"
EOF
chmod +x "$fake/bin/systemctl" "$fake/bin/pgrep"
# run_fake [option]: a new build of every program, so each run is an update.
run_fake() {
  rm -f "$fake/calls"
  for p in agentsi agentsi-core agentsi-app agentsi-pill; do echo >> "/tmp/four/$p"; done
  PATH="$fake/bin:$PATH" sh "$pkg/install.sh" --yes --no-plugin --from /tmp/four --bin-dir "$HOME/bin2" "$@" >/tmp/out 2>&1 || { cat /tmp/out; fail "install failed"; }
}
fake_state() { rm -f "$fake"/active-* "$fake"/enabled-* "$fake"/dies-* "$fake"/pids-*; for f in "$@"; do echo "${f#*=}" > "$fake/${f%%=*}"; done; }

fake_state active-agentsi-core.service= active-agentsi-pill.service=
run_fake
if grep -q "restart agentsi-core.service" "$fake/calls"; then fail "the core restarted, which ends its terminals"; fi
grep -q "still the old version" /tmp/out || fail "no word about the old core"
grep -q "^restarted agentsi-pill.service$" /tmp/out || fail "no restarted line for the pill"
grep -q "^--user daemon-reload$" "$fake/calls" || fail "no daemon-reload"

fake_state active-agentsi-core.service= pids-agentsi-app=4242
run_fake
grep -q "app that is open" /tmp/out || fail "no word about the open app"
if grep -q "^--user restart" "$fake/calls"; then fail "a restart with no active pill"; fi

fake_state active-agentsi-pill.service= dies-agentsi-pill.service=
rm -f "$fake/calls"
echo >> /tmp/four/agentsi-pill
if PATH="$fake/bin:$PATH" sh "$pkg/install.sh" --yes --no-plugin --from /tmp/four --bin-dir "$HOME/bin2" >/tmp/out 2>&1; then fail "success with a pill that stopped"; fi
grep -q "agentsi-pill.service is not active after the restart" /tmp/out || fail "no warning for a pill that stopped"

fake_state pids-agentsi-core=999
run_fake
grep -q "still the old version" /tmp/out || fail "no word about a core outside systemd"
grep -q "^--user enable agentsi-core.service$" "$fake/calls" || fail "a core was started next to one that runs"

fake_state
run_fake --no-enable
grep -q "The core service is not enabled" /tmp/out || fail "no enable hint for the core"
grep -q "The pill service is not enabled" /tmp/out || fail "no enable hint for the pill"

echo "== services that cannot start fails loudly, not silently"
if inst --from /in --enable >/tmp/out 2>&1; then
  echo "(systemctl --user worked)"
else
  tail -3 /tmp/out
  echo "(expected: a container has no user manager)"
fi
echo "== uninstall keeps the data"
mkdir -p "$HOME/.local/share/agentsi/data"
echo mine > "$HOME/.local/share/agentsi/data/agentsi.db"
"$HOME/.local/bin/agentsi-uninstall" --yes --no-plugin
[ ! -e "$HOME/.local/bin/agentsi-core" ] || fail "the core is still there"
[ -e "$HOME/.local/share/agentsi/data/agentsi.db" ] || fail "the data is gone"
echo "ALL INSIDE CHECKS PASSED"
