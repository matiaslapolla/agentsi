#!/bin/sh
# The changelog fragments of changelog.d/. Their format is in changelog.d/README.md.
#
#   scripts/changelog.sh release <version> [<date>]
#       Folds the fragments into a new version entry of CHANGELOG.md and deletes them.
#   scripts/changelog.sh notes <version>
#       Prints the entry of the version, without its heading.
#   scripts/changelog.sh tag <tag>
#       Fails unless the tag is v<version> and Cargo.toml, plugin.json and the newest entry of
#       CHANGELOG.md have that version. Prints the version.
#   scripts/changelog.sh check <base>
#       Fails when a fragment has a wrong format, or when the commits since <base> change
#       crates/, plugin/ or packaging/ and add or change no fragment.
set -eu
cd "$(dirname "$0")/.."

sections="Added Changed Removed Fixed Security"
die() { echo "changelog.sh: $*" >&2; exit 1; }

fragments() {
  for f in changelog.d/*.md; do
    [ -f "$f" ] && [ "$f" != changelog.d/README.md ] && echo "$f"
  done
  return 0
}

section_of() { head -n 1 "$1" | tr -d '\r'; }

# The entry of a fragment as list items, with no blank line at its start or end.
entry_of() {
  awk '
    { sub(/\r$/, "") }
    NR == 1 { next }
    !/[^ \t]/ { if (started) blank++; next }
    {
      if (!started) { started = 1; plain = !/^- / ; if (plain) $0 = "- " $0 }
      else { for (; blank; blank--) print ""; if (plain) $0 = "  " $0 }
      blank = 0
      print
    }' "$1"
}

validate() {
  for f in changelog.d/*/; do
    [ ! -d "$f" ] || die "$f: a fragment is a file of changelog.d/ itself. Write each / of a branch name as -"
  done
  # A branch name holds no space, so neither does the name of its fragment.
  for f in $(fragments); do
    case " $sections " in
      *" $(section_of "$f") "*) ;;
      *) die "$f: the first line must be one of: $sections" ;;
    esac
    [ -n "$(entry_of "$f")" ] || die "$f: there is no entry below the first line"
  done
}

release() {
  version=$1
  date=${2:-$(date -u +%F)}
  echo "$version" | grep -Eqx '[0-9]+\.[0-9]+\.[0-9]+' || die "$version is not a version such as 0.3.0"
  grep -qx '## \[Unreleased\]' CHANGELOG.md || die "CHANGELOG.md has no line '## [Unreleased]'"
  grep -qF "## [$version]" CHANGELOG.md && die "CHANGELOG.md has $version already"
  awk '/^## \[Unreleased\]$/ { on = 1; next } /^## \[|^\[/ { on = 0 } on && /[^ \t\r]/ { exit 1 }' CHANGELOG.md ||
    die "CHANGELOG.md has text under [Unreleased]. Move it to a fragment."
  found=$(fragments)
  [ -n "$found" ] || die "changelog.d/ has no fragment"
  validate

  entry=$(mktemp)
  new=$(mktemp)
  trap 'rm -f "$entry" "$new"' EXIT
  printf '## [%s] - %s\n' "$version" "$date" > "$entry"
  for s in $sections; do
    first=1
    for f in $found; do
      [ "$(section_of "$f")" = "$s" ] || continue
      [ "$first" = 0 ] || printf '\n### %s\n\n' "$s" >> "$entry"
      first=0
      entry_of "$f" >> "$entry"
    done
  done

  awk -v entry="$entry" -v v="$version" '
    /^## \[Unreleased\]$/ {
      print; print ""
      while ((getline line < entry) > 0) print line
      next
    }
    /^\[Unreleased\]: .*\/compare\/v[0-9.]+\.\.\.HEAD$/ {
      url = $2; sub(/\/compare\/.*/, "", url)
      last = $2; sub(/.*\/compare\//, "", last); sub(/\.\.\.HEAD$/, "", last)
      print "[Unreleased]: " url "/compare/v" v "...HEAD"
      print "[" v "]: " url "/compare/" last "...v" v
      next
    }
    { print }' CHANGELOG.md > "$new"
  cat "$new" > CHANGELOG.md
  # shellcheck disable=SC2086
  rm -- $found
  echo "changelog.sh: CHANGELOG.md has $version. Set the same version in Cargo.toml and plugin/.claude-plugin/plugin.json."
}

notes() {
  found=$(V="## [$1]" awk 'index($0, ENVIRON["V"]) == 1 { on = 1; next } /^## \[|^\[[^]]*\]: / { on = 0 } on' CHANGELOG.md)
  printf '%s\n' "$found" | grep -q '[^ \t]' || die "CHANGELOG.md has no entry for $1"
  printf '%s\n' "$found" | sed '/./,$!d'
}

tag() {
  version=${1#v}
  echo "$1" | grep -Eqx 'v[0-9]+\.[0-9]+\.[0-9]+' || die "$1 is not a tag such as v0.3.0"
  cargo=$(sed -n '/^\[workspace.package\]/,/^\[workspace.dependencies\]/s/^version = "\(.*\)"$/\1/p' Cargo.toml)
  [ "$cargo" = "$version" ] || die "Cargo.toml has $cargo, and the tag is $1"
  plugin=$(sed -n 's/^ *"version": *"\([^"]*\)".*/\1/p' plugin/.claude-plugin/plugin.json)
  [ "$plugin" = "$version" ] || die "plugin.json has $plugin, and the tag is $1"
  newest=$(sed -n 's/^## \[\([0-9][^]]*\)\].*/\1/p' CHANGELOG.md | head -n 1)
  [ "$newest" = "$version" ] || die "the newest entry of CHANGELOG.md is $newest, and the tag is $1"
  notes "$version" >/dev/null
  echo "$version"
}

check() {
  validate
  code=$(git diff --no-renames --name-only "$1...HEAD" -- crates plugin packaging)
  [ -n "$code" ] || return 0
  # With `glob`, `*` stays in changelog.d/ itself, as in `fragments`.
  set -- "$1...HEAD" -- ':(glob)changelog.d/*.md' ':!changelog.d/README.md'
  [ -z "$(git diff --no-renames --name-only --diff-filter=AM "$@")" ] || return 0
  # A release deletes the fragments that it folds into CHANGELOG.md.
  if [ -n "$(git diff --no-renames --name-only --diff-filter=D "$@")" ] &&
    [ -n "$(git diff --name-only "$1" -- CHANGELOG.md)" ]; then
    return 0
  fi
  die "this branch changes crates/, plugin/ or packaging/ with no fragment. Add changelog.d/<branch>.md (see changelog.d/README.md), or give the pull request the label no-changelog."
}

case "${1:-}" in
  release) [ $# -ge 2 ] || die "usage: changelog.sh release <version> [<date>]"; release "$2" "${3:-}" ;;
  notes) [ $# -eq 2 ] || die "usage: changelog.sh notes <version>"; notes "$2" ;;
  tag) [ $# -eq 2 ] || die "usage: changelog.sh tag <tag>"; tag "$2" ;;
  check) [ $# -eq 2 ] || die "usage: changelog.sh check <base>"; check "$2" ;;
  *) die "usage: changelog.sh release <version> [<date>] | notes <version> | tag <tag> | check <base>" ;;
esac
