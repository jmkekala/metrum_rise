#!/usr/bin/env bash
# Writes the release notes for <version> to stdout (docs/release.md): the source commit, and
# whether saves from the previous release still load. The line is derived from `SAVE_VERSION` in
# `rust/economy/src/simulation/save/schema.rs` at both commits (`rust/sim/src/…`, and before that
# `rust/src/…`, in older ones): a save records the format it was written with, and the game loads
# only the current format (`SAVE-14`), so saves still load exactly when the format is unchanged.
# Not in the notes, because no release can meet them:
#   - Saves and worlds from before the aligned grid are refused whatever their format number
#     (`WorldConfig::validate_stored`); the grid landed before the first release.
#   - A world definition of any older format still loads (`WORLD_DEFINITION_FORMAT_VERSION` is
#     a maximum, every format from 1 up loads), so worlds need no line.
# Usage: release_notes.sh <version>   (needs the full history and tags)
set -euo pipefail

version=$1
sha=${GITHUB_SHA:-$(git rev-parse HEAD)}
repo=${GITHUB_REPOSITORY:-jmkekala/metrum_rise}
previous=$(git tag --list 'v*' --sort=-v:refname | grep -vx "v$version" | head -1 || true)

schema() {
  git show "$1:rust/economy/src/simulation/save/schema.rs" 2>/dev/null ||
    git show "$1:rust/economy/src/simulation/save/schema.rs" 2>/dev/null ||
    git show "$1:rust/src/simulation/save/schema.rs"
}
save_format() {
  schema "$1" | sed -nE 's/^pub const SAVE_VERSION: i64 = ([0-9]+);/\1/p'
}

echo "Built from commit [\`${sha:0:7}\`](https://github.com/$repo/commit/$sha); source code: https://github.com/$repo/tree/$sha"
echo
if [ -z "$previous" ]; then
  echo "First release."
else
  before=$(save_format "$previous")
  after=$(save_format "$sha")
  if [ "$before" = "$after" ]; then
    echo "- Saves still load (format $after, as in ${previous#v})."
  else
    echo "- **Saves from earlier versions will not load** (format $before in ${previous#v}, $after now)."
  fi
fi
echo
# The content packs attached beside the packages (tools/ci/content_packs.txt, TOOLS-59).
while read -r id pack_version _; do
  case $id in '' | '#'*) continue ;; esac
  echo "- Building pack \`$id\` $pack_version: download \`$id-$pack_version.metrum.zip\` below and install it in the game with Options → Mods → Import pack…, then enable it in the pack list"
done < "$(dirname "$0")/content_packs.txt"
echo
echo "The builds are not signed. Windows shows a SmartScreen warning (More info → Run anyway); on macOS, choose Open Anyway under System Settings → Privacy & Security."
