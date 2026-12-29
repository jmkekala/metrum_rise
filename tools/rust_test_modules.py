#!/usr/bin/env python3
"""Checks that no test file of the Rust packages lends to another module (docs/simulation.md, "Crates").

A module that holds `#[test]` functions is read by nobody outside it: what several tests share
stands in a fixture module of its own, without tests. Test files that borrow from each other tie
modules together that the game's code keeps apart, and no crate can then be cut between them.

Usage: tools/rust_test_modules.py [SRC...]   (default: every package with unit tests)
Prints each lender with its borrowers and exits 1 when there is one. O(source size), under 10 s.
"""

import bisect
from collections import defaultdict, namedtuple
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[1]
PACKAGES = ("rust/sim/src", "rust/economy/src", "rust/game/src")

# Comments, raw strings, strings and character literals: what may hold braces that are not code.
OPAQUE = re.compile(r'''(?x)
    (?P<line>//[^\n]*) | (?P<block>/\*)
  | (?P<raw>\b(?:b|c)?r(?P<hashes>\#*)"(?s:.*?)"(?P=hashes))
  | \b[bc]"(?s:\\.|[^"\\])*" | "(?s:\\.|[^"\\])*"
  | b?'(?:\\(?:x[0-9a-fA-F]{2}|u\{[^}]*\}|.)|[^\\'\n])' ''')
MODULE = re.compile(r"(?P<attrs>(?:#\[[^\n]*\]\s*)*)(?:pub(?:\s*\([^)]*\))?\s+)?\bmod\s+(?P<name>\w+)\s*(?P<end>[;{])")
TEST_ONLY = re.compile(r"cfg\((?:any\(|all\()?\s*test\b")
PATH_ATTRIBUTE = re.compile(r'path\s*=\s*"([^"]+)"')
PATH = re.compile(r"(?<!\w)(?<!::)[A-Za-z_]\w*(?:\s*::\s*[A-Za-z_]\w*)+")

# `start` and `end`: the module's text in `file`; `inline`: written in its parent's file.
Module = namedtuple("Module", "path file start end test inline")


def blank(text):
    return re.sub(r"[^\n]", " ", text)


def mask(text):
    """`text` with its comments and literals as spaces: the same length and lines."""
    out, at = [], 0
    while found := OPAQUE.search(text, at):
        end = found.end()
        if found["block"]:
            depth = 1
            while depth:
                step = re.compile(r"/\*|\*/").search(text, end)
                depth += 1 if step[0] == "/*" else -1
                end = step.end()
        out += [text[at:found.start()], blank(text[found.start():end])]
        at = end
    return "".join(out) + text[at:]


def closing(masked, at):
    """The index past the brace that closes the one at `at`."""
    depth = 0
    for brace in re.compile(r"[{}]").finditer(masked, at):
        depth += 1 if brace[0] == "{" else -1
        if depth == 0:
            return brace.end()
    raise ValueError("unbalanced braces")


class Crate:
    """The modules of one package, by walking `mod` declarations from its `lib.rs`."""

    def __init__(self, src):
        self.masked, self.modules, self.spans = {}, {}, defaultdict(list)
        self.text = {}
        self._file((), Path(src) / "lib.rs", False)

    def _file(self, path, file, test):
        self.text[file] = file.read_text()
        self.masked[file] = mask(self.text[file])
        self._module(Module(path, file, 0, len(self.text[file]), test, False))

    def _module(self, module):
        self.modules[module.path] = module
        self.spans[module.file].append((module.start, module.end, module.path))
        masked, at = self.masked[module.file], module.start
        while found := MODULE.search(masked, at, module.end):
            at = found.end()
            # The masked attributes lost their strings: read them from the text.
            attributes = self.text[module.file][found.start("attrs"):found.end("attrs")]
            path = module.path + (found["name"],)
            test = module.test or bool(TEST_ONLY.search(attributes))
            if found["end"] == "{":
                at = closing(masked, found.end() - 1)
                self._module(Module(path, module.file, found.end(), at - 1, test, True))
            elif named := PATH_ATTRIBUTE.search(attributes):
                self._file(path, module.file.parent / named[1], test)
            else:
                self._file(path, self._child(module, found["name"]), test)

    def _child(self, module, name):
        inside = []
        while module.inline:
            inside.insert(0, module.path[-1])
            module = self.modules[module.path[:-1]]
        own = not module.path or module.file.name == "mod.rs"
        folder = (module.file.parent if own else module.file.with_suffix("")).joinpath(*inside)
        file = folder / f"{name}.rs"
        return file if file.is_file() else folder / name / "mod.rs"

    def holds_tests(self, path):
        """Whether the module itself, not a module in it, has a `#[test]` function."""
        module = self.modules[path]
        inner = [span for span in self.spans[module.file] if module.start < span[0] and span[1] < module.end]
        return any(not any(a <= found.start() < b for a, b, _ in inner)
                   for found in re.compile(r"#\[test\]").finditer(self.masked[module.file], module.start, module.end))

    def _module_at(self, file, at):
        return min((end - start, path) for start, end, path in self.spans[file] if start <= at < end)[1]

    def _paths(self, file):
        """Every path written in `file`, `use` trees flattened, as (module, segments)."""
        masked, uses = self.masked[file], []
        for found in re.finditer(r"\buse\s+(?=[\w:{])", masked):
            end = masked.index(";", found.end())
            uses.append((found.start(), end))
            module = self._module_at(file, found.start())
            for segments in use_leaves(masked[found.end():end]):
                yield module, segments
        starts = [start for start, _ in uses]
        for found in PATH.finditer(masked):
            use = bisect.bisect(starts, found.start()) - 1
            if use < 0 or found.start() >= uses[use][1]:
                yield self._module_at(file, found.start()), re.findall(r"\w+", found[0])

    def _resolve(self, segments, module):
        """The module a path leads into, or None for another crate's or a local name's."""
        if segments[0] == "crate":
            base, rest = (), segments[1:]
        elif segments[0] in ("self", "super"):
            base, rest = module, list(segments)
            while rest and rest[0] in ("self", "super"):
                base = base[:-1] if rest.pop(0) == "super" else base
        elif module + (segments[0],) in self.modules:
            base, rest = module, segments
        else:
            return None
        for name in rest:
            if base + (name,) not in self.modules:
                break
            base += (name,)
        return base

    def lenders(self):
        """Modules with tests that a module outside them names: path -> the borrowers' paths."""
        found = defaultdict(set)
        for file in self.masked:
            for module, segments in self._paths(file):
                lender = self._resolve(segments, module)
                if lender and self.modules[lender].test and module[:len(lender)] != lender and self.holds_tests(lender):
                    found[lender].add(module)
        return found


def use_leaves(tree, head=()):
    """The full paths of a `use` tree's text."""
    tree = tree.strip()
    if "{" not in tree:
        yield [*head, *re.findall(r"\w+", re.sub(r"\bas\s+\w+", "", tree))]
        return
    at = tree.index("{")
    head = (*head, *re.findall(r"\w+", tree[:at]))
    depth, start = 0, at + 1
    for index in range(at + 1, len(tree)):
        if depth == 0 and tree[index] in ",}":
            if tree[start:index].strip():
                yield from use_leaves(tree[start:index], head)
            start = index + 1
            if tree[index] == "}":
                return
        depth += (tree[index] == "{") - (tree[index] == "}")


def main(arguments):
    failed = False
    for src in arguments or [ROOT / package for package in PACKAGES]:
        for lender, borrowers in sorted(Crate(src).lenders().items()):
            failed = True
            print(f"{'::'.join(lender)} holds tests and is read by {', '.join(sorted(map('::'.join, borrowers)))}: "
                  "move what they share to a fixture module without tests")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
