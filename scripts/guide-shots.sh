#!/bin/sh
# Writes the images of the guide, docs/guide/img/*.png, from the tests that draw the screens with no
# display. Each image shows the invented data of its test. It needs no network after the first build.
#
#   scripts/guide-shots.sh [<name>...]     The names of the images. Default: all of them.
#
# It needs what a build of AgentSI needs, AGENTSI_GHOSTTY_VT_LIB included, and a Vulkan driver.
# With no GPU, install Mesa lavapipe (Ubuntu: mesa-vulkan-drivers).
set -eu
cd "$(dirname "$0")/.."

# <image of the guide> <test that draws it> <image that the test writes>
list='
window      shell::shots::shots_of_the_window                                  one-1280-light
needs-you   shell::shots::shots_of_the_window                                  needs-you-1280-light
search      shell::shots::shots_of_the_window                                  search-1280-light
terminals   shell::shots::shots_of_the_window                                  four-terminals-1280-light
tickets     shell::shots::shots_of_the_window                                  detail-tickets-1280-light
permission  screens::chat::shots::shots_of_the_chat                            chat-permission-880-light
meeting     screens::chat::shots::shots_of_the_chat                            chat-card-880-light
changes     screens::chat::shots::shots_of_the_changes_and_the_decisions       changes-680-light
triggers    screens::agent::shots::shots_of_the_agents                         agent-triggers-880-light
story       screens::story::tests::shots_of_work_story                         story-session-880-light
activity    screens::activity::tests::shots_of_activity                        activity-guide-880-light
elevenlabs  screens::settings::shots::write_the_images                         elevenlabs-light
keys        screens::settings::shots::write_the_images                         keys-light
health      screens::settings::shots::write_the_images                         health-light
'

die() { echo "guide-shots: $*" >&2; exit 1; }

for name in "$@"; do
  echo "$list" | awk -v n="$name" '$1 == n { found = 1 } END { exit !found }' || die "no image named $name"
done

shots=$(mktemp -d)
trap 'rm -rf "$shots"' EXIT
unset DISPLAY WAYLAND_DISPLAY AGENTSI_SHOTS_WIDTH AGENTSI_SHOTS_TEXT
lavapipe=/usr/share/vulkan/icd.d/lvp_icd.json
[ -n "${VK_ICD_FILENAMES:-}" ] || [ ! -f "$lavapipe" ] || export VK_ICD_FILENAMES="$lavapipe"

echo "$list" | while read -r name test file; do
  [ -n "$name" ] || continue
  if [ $# -gt 0 ]; then
    case " $* " in *" $name "*) ;; *) continue ;; esac
  fi
  # The settings test filters by the state, and the others by the file.
  only=$file
  case $test in *write_the_images) only=${file%-light} ;; esac
  # A file of an earlier run must not pass for this one.
  rm -f "$shots/$file.png"
  AGENTSI_SHOTS="$shots" AGENTSI_SHOTS_ONLY="$only" \
    cargo test --quiet --locked -p agentsi-app --bin agentsi-app -- \
    --include-ignored --exact "$test" --test-threads 1 </dev/null >"$shots/log" 2>&1 ||
    { cat "$shots/log" >&2; die "the test $test failed"; }
  [ -f "$shots/$file.png" ] || die "the test $test wrote no $file.png"
  cp "$shots/$file.png" "docs/guide/img/$name.png"
  echo "docs/guide/img/$name.png"
done
