#!/usr/bin/env bash
# Downloads pinned content packs into <out-dir> and checks them (docs/release.md, TOOLS-59):
#   - the archive's SHA-256 equals the pin, so a changed file on the server fails the build;
#   - the archive holds one root folder named after the pack (the TOOLS-09 share format), with a
#     pack.toml that names the pinned pack id and version;
#   - every file in the pack's checksums.sha256 matches it.
# The packs the game offers to download (tools/ci/content_packs.txt, TOOLS-85): the archive's size
# must be the listed one too, and every asset must pass the editor's Validate & export checks
# (`metrum-asset check`); a pack without assets must be a music pack (a music.toml). Writes
# <id>-<version>.metrum.zip and its .sha256 sidecar for each pack; nothing publishes them.
# With --shipped, the packs that go inside the packages (tools/ci/shipped_packs.txt, VEG-54): there
# must be a vegetation pack. Writes each pack unpacked, as <out-dir>/<id>/; the smoke test proves
# that the game reads it.
# Usage: fetch_packs.sh <out-dir> <metrum-asset binary>
#        fetch_packs.sh --shipped <out-dir>
set -euo pipefail

here=$(dirname "$0")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

fail() {
  echo "::error::$*" >&2
  exit 1
}

toml_string() {
  sed -nE "s/^$1 *= *\"([^\"]*)\".*/\1/p" "$2" | head -1
}

# Downloads one pin into <dir> with its sidecar and unpacks it; sets $name and $pack. The size in
# bytes is checked where the list gives one.
fetch() {
  local dir=$1 id=$2 version=$3 url=$4 sha=$5 bytes=${6:-} size roots
  [ -n "$sha" ] || fail "the pin of '$id' needs a version, url and sha256"
  name="$id-$version.metrum.zip"
  echo "== $name"
  curl --fail --silent --show-error --location --proto '=https' --proto-redir '=https' \
    --retry 3 --retry-all-errors --output "$dir/$name" "$url"
  echo "$sha  $name" > "$dir/$name.sha256"
  (cd "$dir" && sha256sum --check --strict "$name.sha256") \
    || fail "$name: the download's SHA-256 is not the pinned one"
  size=$(stat -c %s "$dir/$name")
  [ -z "$bytes" ] || [ "$size" = "$bytes" ] || fail "$name: $size bytes, the list says $bytes"

  roots=$(unzip -Z1 "$dir/$name" | cut -d/ -f1 | sort -u)
  [ "$roots" = "$id" ] || fail "$name: the archive must hold one root folder '$id', has: $roots"
  unzip -q "$dir/$name" -d "$work/$id"
  pack="$work/$id/$id"
  [ "$(toml_string pack_id "$pack/pack.toml")" = "$id" ] || fail "$name: pack.toml names another pack_id"
  [ "$(toml_string version "$pack/pack.toml")" = "$version" ] || fail "$name: pack.toml names another version"
  if [ -f "$pack/checksums.sha256" ]; then
    (cd "$pack" && sha256sum --check --strict --quiet checksums.sha256) \
      || fail "$name: a file does not match the pack's checksums.sha256"
  fi
}

if [ "$1" = --shipped ]; then
  out=$2
  mkdir -p "$out"
  vegetation=0
  while read -r id version url sha; do
    case $id in '' | '#'*) continue ;; esac
    fetch "$work" "$id" "$version" "$url" "$sha"
    [ ! -f "$pack/vegetation.toml" ] || vegetation=1
    mv "$pack" "$out/$id"
    echo "$name: SHA-256 as pinned, unpacked to ship in the packages"
  done < "$here/shipped_packs.txt"
  [ "$vegetation" -eq 1 ] || fail "no vegetation pack pinned (tools/ci/shipped_packs.txt)"
  exit 0
fi

out=$1
checker=$2
mkdir -p "$out"
while read -r id version url sha bytes title; do
  case $id in '' | '#'*) continue ;; esac
  [ -n "$title" ] || fail "the line of '$id' needs a size in bytes and a title"
  fetch "$out" "$id" "$version" "$url" "$sha" "$bytes"
  checked=0
  for asset in "$pack"/assets/*/; do
    [ -d "$asset" ] || continue
    "$checker" check "$asset" > "$work/check.log" 2>&1 || {
      cat "$work/check.log"
      fail "$name: $(basename "$asset") is blocked by metrum-asset check"
    }
    checked=$((checked + 1))
  done
  [ "$checked" -gt 0 ] || [ -f "$pack/music.toml" ] || fail "$name: no assets and no music.toml"
  echo "$name ($title): SHA-256 and size as listed, $checked assets pass metrum-asset check"
done < "$here/content_packs.txt"
