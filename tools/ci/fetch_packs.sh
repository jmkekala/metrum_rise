#!/usr/bin/env bash
# Downloads the content packs pinned in tools/ci/content_packs.txt into <out-dir> and checks them
# (docs/release.md, TOOLS-59):
#   - the archive's SHA-256 equals the pin, so a changed file on the server fails the build;
#   - the archive holds one root folder named after the pack (the TOOLS-09 share format), with a
#     pack.toml that names the pinned pack id and version;
#   - every asset passes the editor's Validate & export checks (`metrum-asset check`).
# Writes <id>-<version>.metrum.zip and its .sha256 sidecar for each pack.
# Usage: fetch_packs.sh <out-dir> <metrum-asset binary>
set -euo pipefail

out=$1
checker=$2
pins="$(dirname "$0")/content_packs.txt"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$out"

fail() {
  echo "::error::$*" >&2
  exit 1
}

toml_string() {
  sed -nE "s/^$1 *= *\"([^\"]*)\".*/\1/p" "$2" | head -1
}

while read -r id version url sha; do
  case $id in '' | '#'*) continue ;; esac
  [ -n "$sha" ] || fail "content_packs.txt: line for '$id' needs a version, url and sha256"
  name="$id-$version.metrum.zip"
  echo "== $name"
  curl --fail --silent --show-error --location --proto '=https' --proto-redir '=https' \
    --retry 3 --retry-all-errors --output "$out/$name" "$url"
  echo "$sha  $name" > "$out/$name.sha256"
  (cd "$out" && sha256sum --check --strict "$name.sha256") \
    || fail "$name: the download's SHA-256 is not the pinned one"

  roots=$(unzip -Z1 "$out/$name" | cut -d/ -f1 | sort -u)
  [ "$roots" = "$id" ] || fail "$name: the archive must hold one root folder '$id', has: $roots"
  unzip -q "$out/$name" -d "$work/$id"
  pack="$work/$id/$id"
  [ "$(toml_string pack_id "$pack/pack.toml")" = "$id" ] || fail "$name: pack.toml names another pack_id"
  [ "$(toml_string version "$pack/pack.toml")" = "$version" ] || fail "$name: pack.toml names another version"
  if [ -f "$pack/checksums.sha256" ]; then
    (cd "$pack" && sha256sum --check --strict --quiet checksums.sha256) \
      || fail "$name: a file does not match the pack's checksums.sha256"
  fi

  checked=0
  for asset in "$pack"/assets/*/; do
    "$checker" check "$asset" > "$work/check.log" 2>&1 || {
      cat "$work/check.log"
      fail "$name: $(basename "$asset") is blocked by metrum-asset check"
    }
    checked=$((checked + 1))
  done
  [ "$checked" -gt 0 ] || fail "$name: no assets"
  echo "$name: SHA-256 as pinned, $checked assets pass metrum-asset check"
done < "$pins"
