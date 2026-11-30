#!/usr/bin/env bash
# The e2e suite of the `agentsi` CLI. Run it with `devflow e2e run -- bash e2e/flows.sh`.
# verification/flows.json names the flows and the steps. Each flow has its own work folder
# in /tmp, its own data root and its own core. The owner's core and data are never touched.
set -uo pipefail
devflow() { python3 ~/dev/personal/productos/claudeconfig/scripts/devflow "$@"; }

REPO=$(git rev-parse --show-toplevel)
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$HOME/.cache/agentsi-target}
AGENTSI_ZIG=$("$REPO/scripts/zig.sh") || exit 1
export AGENTSI_ZIG
# Each run builds the current sources, so the break test runs the broken program.
(cd "$REPO" && cargo build -q -p agentsi-cli -p agentsi-core --bins) || exit 1
# Other worktrees build into the same target folder: copy the two programs at once, and
# every flow of this run uses the copies.
BUILT=$(mktemp -d /tmp/agentsi-e2e-bin.XXXXXX) || exit 1
trap 'rm -rf "$BUILT"' EXIT
cp "$CARGO_TARGET_DIR/debug/agentsi" "$CARGO_TARGET_DIR/debug/agentsi-core" "$BUILT/" || exit 1

# step FLOW STEP CHECK -- CMD...: run CMD, keep its output as evidence, then run CHECK.
# CHECK gets the evidence file as $1, so it can read the file more than one time.
step() {
  local flow=$1 name=$2 check=$3
  shift 4
  local out="$E2E_EVIDENCE/$flow-$name.txt" t0 t1 code
  t0=$(date +%s%3N)
  "$@" >"$out" 2>&1
  code=$?
  t1=$(date +%s%3N)
  echo "exit $code" >>"$out"
  if [ "$code" -eq 0 ] && bash -c "$check" _ "$out"; then
    devflow e2e step --flow "$flow" --step "$name" --status pass --duration-ms $((t1 - t0)) --evidence "$flow-$name.txt"
  else
    local why="exit $code"
    [ "$code" -eq 0 ] && why="check failed"
    devflow e2e step --flow "$flow" --step "$name" --status fail --duration-ms $((t1 - t0)) \
      --evidence "$flow-$name.txt" --error "$why: $(tail -3 "$out" | tr '\n' ' ')"
    return 1
  fi
}

# The work folder of one flow: the two programs, a PATH with only git, a data root with an
# owner-only registry (not a git repo, as CONTEXT.md defines it), a stage with a brief and
# a roster, and a product repo with a README, one doc and two commits. The socket path must stay under 108 bytes, so the folder is in /tmp.
work() {
  W=$(mktemp -d /tmp/agentsi-e2e.XXXXXX) || return
  export W
  mkdir -p "$W/bin" "$W/home" "$W/root" "$W/stage" "$W/repo/docs"
  cp "$BUILT/agentsi" "$BUILT/agentsi-core" "$W/bin/"
  ln -s "$(command -v git)" "$W/bin/git"
  echo '{"owner": {"name": "E2E Owner", "language": "English"}, "products": []}' >"$W/root/agentsi.config.json"
  echo '["pm", "dev", "qa"]' >"$W/stage/roster.json"
  cat >"$W/stage/brief.json" <<'EOF'
{"version": 1,
 "product": {"what": "A reading app", "audience": "Readers", "stage": "idea"},
 "objectives": [{"id": "o1", "text": "Ship the beta", "signal": "Ten readers", "due": "2099-12-31"}],
 "north_stars": [], "sources_of_truth": [], "out_of_scope": [],
 "roles": {"pm": "Keeps the plan.", "dev": "Builds it.", "qa": "Tests it."},
 "updated_at": "2026-11-01T10:00:00.000Z"}
EOF
  echo "# Lumen" >"$W/repo/README.md"
  echo "# Launch plan" >"$W/repo/docs/plan.md"
  wgit "$W/repo" init -q -b main && wgit "$W/repo" add README.md && wgit "$W/repo" commit -q -m "feat: start" &&
    wgit "$W/repo" add docs && wgit "$W/repo" commit -q -m "docs: the launch plan"
}

# The environment of the programs: no variable of the owner, only the work folder.
isolated() {
  env -i PATH="$W/bin" HOME="$W/home" TZ=UTC \
    XDG_CONFIG_HOME="$W/config" XDG_DATA_HOME="$W/data" XDG_RUNTIME_DIR="$W/run" \
    AGENTSI_HOME="$W/root" AGENTSI_CORE_SOCKET="$W/core.sock" AGENTSI_NO_SHELL_PATH=1 \
    GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 \
    GIT_AUTHOR_NAME=e2e GIT_AUTHOR_EMAIL=e2e@example.invalid \
    GIT_COMMITTER_NAME=e2e GIT_COMMITTER_EMAIL=e2e@example.invalid "$@"
}

wgit() {
  local dir=$1
  shift
  (cd "$dir" && isolated git "$@")
}

# `agentsi` in the product repo. The first call starts the core of the work folder.
ag() { (cd "$W/repo" && isolated "$W/bin/agentsi" "$@"); }

# Stops the core of the work folder, keeps its log as evidence, and deletes the folder.
# It runs in the EXIT trap, so a core that does not stop fails the flow with `exit 1`.
finish() {
  local flow=$1 pid stuck=0
  [ -n "${W:-}" ] || return 0
  if [ -s "$W/core.lock" ]; then
    pid=$(cat "$W/core.lock")
    if kill -TERM "$pid" 2>/dev/null && ! devflow e2e wait --timeout 10 -- "! kill -0 $pid"; then
      echo "$flow: the core $pid did not stop on SIGTERM, so the suite killed it" >&2
      kill -KILL "$pid"
      stuck=1
    fi
  fi
  [ -f "$W/core.log" ] && cp "$W/core.log" "$E2E_EVIDENCE/$flow-core.log"
  rm -rf "$W"
  [ "$stuck" -eq 0 ] || exit 1
}

register() {
  ag roles apply "$W/stage" --register --product lumen --name Lumen --path "$W/repo" --yes
}

flow_decision() {
  trap 'finish decision' EXIT
  work || { echo "decision: the work folder could not be made" >&2; return 1; }
  step decision register 'grep -qxF "Aplicado, sin commit nuevo." "$1"' -- register || return
  step decision whoami 'grep -qF "\"product\": \"lumen\"" "$1" && grep -qxF "$W/root  (AGENTSI_HOME)" "$1"' \
    -- eval 'ag whoami && ag whoami --home' || return
  step decision add 'grep -qxF "Decision 1 pending in lumen." "$1"' \
    -- ag decision add --text "Rename the CLI" --why "The name is taken" --action "Run the rename script" || return
  step decision pending 'grep -qxF -e "- Pending decisions: 1" "$1" && grep -qxF -e "- [1] Rename the CLI" "$1"' \
    -- ag status || return
  step decision approve 'grep -qxF "Decision 1 approved." "$1" && grep -qxF "Action: Run the rename script" "$1"' \
    -- ag decide 1 approve || return
  step decision cleared 'grep -qxF -e "- Pending decisions: 0" "$1" && grep -qxF "Nothing pending." "$1" && grep -qxF "stored: approved" "$1"' \
    -- eval 'ag status && ag mark --pending && sqlite3 -readonly "$W/root/agentsi.db" "select '\''stored: '\'' || status from decisions where id = 1"' || return
}

DESK_CHECK='head -n -1 "$1" | python3 -c "
import json, sys
d = json.load(sys.stdin)
assert d[\"product\"] == \"lumen\", d[\"product\"]
assert d[\"owner\"][\"language\"] == \"English\", d[\"owner\"]
assert d[\"index\"][\"ok\"] and d[\"index\"][\"summary\"].startswith(\"lumen: 1 repos (1 unchanged), 0 docs, 0 commits,\"), d[\"index\"]
assert d[\"status\"][\"ok\"] and \"\n- Index: 2 docs, 2 commits,\" in d[\"status\"][\"markdown\"], d[\"status\"]
assert d[\"pending_decisions\"] == [], d[\"pending_decisions\"]
assert \"decisions_error\" not in d, d[\"decisions_error\"]
"'

flow_desk() {
  trap 'finish desk' EXIT
  work || { echo "desk: the work folder could not be made" >&2; return 1; }
  step desk register 'grep -qxF "Aplicado, sin commit nuevo." "$1"' -- register || return
  step desk index 'grep -qE "^lumen: 1 repos \(0 unchanged\), 2 docs, 2 commits, 0 issues, 0 minutes, 0 memory, [0-9.]+s$" "$1"' \
    -- ag index || return
  step desk desk "$DESK_CHECK" -- ag desk || return
}

rc=0
(flow_decision) || rc=1
(flow_desk) || rc=1
exit $rc
