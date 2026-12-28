#!/bin/sh
# Installs or updates AgentSI from a GitHub release:
#
#   wget -nv -O- https://github.com/matiaslapolla/agentsi/releases/latest/download/get-agentsi.sh | sh
#
# It downloads the package of its release, checks the SHA-256 and runs install.sh of the package,
# which lists what it will change and asks. Options go to install.sh: `... | sh -s -- --yes`.
# .github/workflows/release.yml writes the version into the released copy of this file.
set -eu

die() { echo "get-agentsi.sh: $*" >&2; exit 1; }
fetch() {
  if command -v curl >/dev/null 2>&1; then curl -fsSL --retry 3 -o "$2" "$1"; else wget -nv -O "$2" "$1"; fi ||
    die "the download of $1 failed. Nothing changed."
}

# All of it in a function, so half a download runs nothing.
main() {
  version=@VERSION@
  case "$version" in @*) die "this copy names no release. Use the get-agentsi.sh of a release, or packaging/install.sh of a checkout." ;; esac
  [ "$(uname -s)" = Linux ] || die "the releases are for Linux only."
  [ "$(uname -m)" = x86_64 ] || die "the releases have no package for $(uname -m). Build from source: see the README."
  command -v curl >/dev/null 2>&1 || command -v wget >/dev/null 2>&1 || die "curl or wget is needed."
  base=${AGENTSI_RELEASE_URL:-https://github.com/matiaslapolla/agentsi/releases/download/v$version}
  name="agentsi-v$version-linux-x86_64"

  dir=$(mktemp -d)
  trap 'rm -rf "$dir"' EXIT
  fetch "$base/$name.tar.gz" "$dir/$name.tar.gz"
  fetch "$base/$name.tar.gz.sha256" "$dir/$name.tar.gz.sha256"
  (cd "$dir" && sha256sum -c --quiet "$name.tar.gz.sha256") || die "the SHA-256 does not match. Nothing changed."
  tar -C "$dir" -xzf "$dir/$name.tar.gz"
  sh "$dir/$name/install.sh" "$@"
}

main "$@"
