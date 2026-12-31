#!/usr/bin/env python3
"""Two checks of the Rust packages' tests, from their source alone (docs/simulation.md, "Crates").

A module that holds `#[test]` functions is read by nobody outside it: what several tests share
stands in a fixture module of its own, without tests. Test files that borrow from each other tie
modules together that the game's code keeps apart, and no crate can then be cut between them.

The tests that run a town are listed in `tools/town_tests.txt` under a ceiling: the gate is as long
as its towns. A town test is a `#[test]` function, not an ignored one, that reaches one of
`TOWN_ROOTS` itself or through the functions, methods and tables of the test and fixture modules.

Usage: tools/rust_test_modules.py [SRC...]   (default: every package with unit tests, and the towns)
       tools/rust_test_modules.py --towns    prints the town tests with their files and the way to the root
Prints each fault and exits 1 when there is one. O(source size), under 10 s.
"""

import bisect
from collections import defaultdict, namedtuple
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[1]
PACKAGES = ("rust/sim/src", "rust/economy/src", "rust/game/src")
# The packages above the simulation, which alone can run a town.
TOWN_PACKAGES = ("rust/game/src", "rust/checks/tests")
TOWN_LIST = "tools/town_tests.txt"
# What makes a test a town test, by a function's or method's name: the fixtures that build or grow a
# town, and the helpers that run a city for hours or days.
TOWN_ROOTS = re.compile(r"""(?x)
    (?:starter_town|producer_town|busy_town|zoned_city)\w* | PopulatedCity::build
  | build_town | run_days | run_diagnosed_days | run_hours | run_to_hour | run_alike | continue_alike
  | advance_hour(?:_through_actions)?""")
# A scene whose steps run the city: `{"op": "run"}`, read from the text, as it stands in a string.
TOWN_SCENE = re.compile(r'"op"\s*:\s*"run"')
# A load goes into the empty land of a town never run: what calls this has no town by it.
NO_TOWN = {"save_and_load"}
# A loop of its own over the game's frames until a day or an hour is over, or to a time of the clock.
TOWN_LOOP = re.compile(r"""(?x)
    \bstep_frame(?:_observed)?\s*\([^;{}]*\)\s*\.\s*(?:daily|hourly)_ticks\b
  | \bwhile\b[^{};]*\btime\s*\.\s*(?:day_index|minute_of_day)\b[^{};]*\{[^{}]*\bstep_frame""")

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

ITEM = re.compile(r"(?<![\w'])(?:(?P<kind>fn|const|static)\s+(?:mut\s+)?(?P<name>[A-Za-z_]\w*)|(?P<impl>impl|trait)\b)")
NAMED = re.compile(r"(?P<dot>\.\s*)?\b(?P<path>(?:[A-Za-z_]\w*\s*::\s*)*[A-Za-z_]\w*)\b(?P<call>\s*(?:::\s*<[^()]*?>\s*)?\()?")

# `start` and `end`: the module's text in `file`; `inline`: written in its parent's file.
Module = namedtuple("Module", "path file start end test inline")
# A function, constant or static; `owner`: the type whose `impl` holds it; the text from its name on.
Item = namedtuple("Item", "module owner name file start end test ignored")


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
        if (root := Path(src) / "lib.rs").is_file():
            self._file((), root, False)
        else:
            # A folder of integration tests: each file is a crate of its own.
            for file in sorted(Path(src).glob("*.rs")):
                self._file((file.stem,), file, True)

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

    def items(self, wanted=lambda module: True):
        """The functions, constants and statics of the wanted modules, as `Item`s."""
        for path, module in self.modules.items():
            if wanted(module):
                yield from self._items(module, module.start, module.end, None)

    def _items(self, module, at, end, owner):
        masked, text = self.masked[module.file], self.text[module.file]
        inner = sorted(span for span in self.spans[module.file] if module.start < span[0] and span[1] < module.end)
        while found := ITEM.search(masked, at, end):
            at = found.end()
            if skip := next((b for a, b, _ in inner if a <= found.start() < b), None):
                at = skip
                continue
            stop = item_end(masked, at, end)
            if found["impl"]:
                # `impl Trait for Type {`, or a trait's own default methods.
                body = masked.find("{", at, stop)
                if body >= 0:
                    head = re.sub(r"<[^<>]*>", "", re.sub(r"<[^<>]*>", "", masked[at:body]))
                    names = re.findall(r"\w+", re.split(r"\bwhere\b", re.split(r"\bfor\b", head)[-1])[0])
                    yield from self._items(module, body + 1, stop - 1, names[-1] if names else None)
            else:
                before = masked[:found.start()].rstrip()
                attributes = text[max(before.rfind(mark) for mark in ("}", ";")) + 1:found.start()]
                attributes = mask(attributes)
                yield Item(module.path, owner, found["name"], module.file, at, stop,
                           "#[test]" in attributes, "#[ignore" in attributes)
            at = max(stop, at)


class Towns:
    """Which tests of the packages run a town."""

    def __init__(self, crates):
        # What a name can mean, by package and module: its items, and what its `use` lines bring in.
        self.crates, self.items = crates, []
        self.free, self.methods, self.brought = {}, defaultdict(list), defaultdict(dict)
        self.open = defaultdict(list)
        for index, crate in enumerate(crates):
            for item in crate.items(lambda module: module.test):
                self.items.append((index, item))
                if item.owner:
                    self.methods[item.name].append((index, item))
                else:
                    self.free[index, item.module, item.name] = (index, item)
            for file in crate.masked:
                self._uses(index, file)
        self.found, self.read, self.words = {}, {}, {}

    def _uses(self, index, file):
        crate = self.crates[index]
        for found in re.finditer(r"\buse\s+(?=[\w:{])", crate.masked[file]):
            end = crate.masked[file].index(";", found.end())
            module = crate._module_at(file, found.start())
            for segments, name in use_names(crate.masked[file][found.end():end]):
                if name == "*":
                    self.open[index, module].append(segments)
                else:
                    self.brought[index, module][name] = segments

    def _look_up(self, index, module, segments, depth=0):
        """The free item a path names, followed through `use` lines, or None."""
        if depth > 8:
            return None
        crate = self.crates[index]
        base = module if len(segments) == 1 else crate._resolve(segments, module)
        if base is None:
            named = self.brought[index, module].get(segments[0])
            return named and named != segments and self._look_up(index, module, [*named, *segments[1:]], depth + 1)
        if len(segments) > 1 and base + (segments[-1],) in crate.modules:
            return None
        name = segments[-1]
        if item := self.free.get((index, base, name)):
            return item
        if named := self.brought[index, base].get(name):
            if named != [name] and (item := self._look_up(index, base, named, depth + 1)):
                return item
        for opened in self.open[index, base]:
            target = crate._resolve(opened, base)
            if target is not None and target != base and (item := self._look_up(index, target, [name], depth + 1)):
                return item
        return None

    def _reads(self, index, item):
        """The items named in an item's body, each name once, and the roots among the names."""
        crate = self.crates[index]
        if item.name in NO_TOWN:
            return
        masked = crate.masked[item.file]
        body = masked[item.start:item.end]
        seen = set()
        for found in NAMED.finditer(body):
            segments = re.findall(r"\w+", found["path"])
            name = segments[-1]
            called = bool(found["call"]) or len(segments) > 1
            if (reading := (*segments, bool(found["dot"]), called)) in seen:
                continue
            seen.add(reading)
            if called and (TOWN_ROOTS.fullmatch(name) or TOWN_ROOTS.fullmatch("::".join(segments[-2:]))):
                yield name, None
            elif found["dot"] or len(segments) > 1 and segments[-2][0].isupper():
                if not called:
                    continue
                # A method: of the type written, or of a type this file names.
                owner = item.owner if segments[-2:-1] == ["Self"] else segments[-2] if len(segments) > 1 else None
                for at, method in self.methods.get(name, ()):
                    if owner == method.owner if owner else method.owner in self._words(crate, item.file):
                        yield name, (at, method)
            elif target := self._look_up(index, item.module, segments):
                # A name without a call may be a variable's of the same name.
                if called or not re.search(rf"\blet\s+(?:mut\s+)?{name}\b|\b{name}\s*:(?!:)|\|[^|]*\b{name}\b[^|]*\|", body):
                    yield name, target
        if TOWN_LOOP.search(body):
            yield "a loop over the frames of a day or an hour", None
        if TOWN_SCENE.search(crate.text[item.file], item.start, item.end):
            yield "a scene that runs", None

    def _words(self, crate, file):
        if file not in self.words:
            self.words[file] = frozenset(re.findall(r"\w+", crate.masked[file]))
        return self.words[file]

    def way(self, key):
        """The names from an item to a town's root, or None."""
        if key in self.found:
            return self.found[key]
        # Breadth first over what the item reaches.
        seen, queue = {key: ()}, [key]
        for at in queue:
            if at not in self.read:
                self.read[at] = list(self._reads(*at))
            for name, target in self.read[at]:
                if target is None:
                    self.found[key] = (*seen[at], name)
                    return self.found[key]
                if target not in seen:
                    seen[target] = (*seen[at], name)
                    queue.append(target)
        self.found[key] = None
        return None

    def tests(self):
        """The town tests: name -> (file, the way to its root)."""
        return {"::".join((*item.module, item.name)): (item.file, way)
                for index, item in self.items
                if item.test and not item.ignored and (way := self.way((index, item)))}


def item_end(masked, at, end):
    """The end of the item whose name ends at `at`: its `;`, or past its braces."""
    depth = 0
    for mark in re.compile(r"[()\[\]{};]").finditer(masked, at, end):
        if mark[0] == ";" and depth == 0:
            return mark.end()
        if mark[0] == "{" and depth == 0:
            stop = closing(masked, mark.start())
            # A constant's braces are part of its value.
            if masked[stop:end].lstrip()[:1] not in (";", ".", ","):
                return stop
        depth += (mark[0] in "([{") - (mark[0] in ")]}")
    return end


def use_names(tree):
    """The names a `use` tree brings in, each with its full path; `*` for all of a module's."""
    tree = re.sub(r"\s+", " ", tree)
    # `use_leaves` drops an alias, so read them apart: `a::b as c`.
    marked = re.sub(r"(\w+) as (\w+)", r"\1::__as__\2", tree).replace("*", "__all__")
    for segments in use_leaves(marked):
        last = segments[-1]
        if last == "__all__":
            yield segments[:-1], "*"
        elif last.startswith("__as__"):
            yield segments[:-1], last[len("__as__"):]
        elif last == "self":
            yield segments[:-1], segments[-2]
        else:
            yield segments, last


def town_faults(towns, listed, name=TOWN_LIST):
    """What is wrong between the town tests of the source and the list's text."""
    first, *names = listed.split("\n")
    names = [line for line in names if line.strip()]
    ceiling = re.fullmatch(r"ceiling: (\d+)", first)
    if not ceiling:
        return [f"{name}: the first line is not `ceiling: N`"]
    ceiling = int(ceiling[1])
    faults = [f"{test} ({file}) runs a town ({' > '.join(way)}): put the check into a town that runs already; a new town "
              f"needs its line and a higher ceiling in {name}, with the reason in the commit"
              for test, (file, way) in sorted(towns.items()) if test not in names]
    faults += [f"{test} is no town test any more: take its line out of {name} and lower the ceiling"
               for test in names if test not in towns]
    if names != sorted(set(names)):
        faults.append(f"{name}: the names are not sorted, or one stands twice")
    if len(names) > ceiling:
        faults.append(f"{name}: {len(names)} towns over the ceiling of {ceiling}")
    if ceiling > len(names):
        faults.append(f"{name}: the ceiling of {ceiling} is above the {len(names)} towns listed: lower it")
    return faults


def find_towns(sources):
    return Towns([Crate(src) for src in sources]).tests()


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
    if arguments == ["--towns"]:
        for test, (file, way) in sorted(find_towns(ROOT / src for src in TOWN_PACKAGES).items()):
            print(test, Path(file).relative_to(ROOT), " > ".join(way), sep="\t")
        return 0
    if not arguments:
        for fault in town_faults(find_towns(ROOT / src for src in TOWN_PACKAGES), (ROOT / TOWN_LIST).read_text()):
            failed = True
            print(fault.replace(f"{ROOT}/", ""))
    for src in arguments or [ROOT / package for package in PACKAGES]:
        for lender, borrowers in sorted(Crate(src).lenders().items()):
            failed = True
            print(f"{'::'.join(lender)} holds tests and is read by {', '.join(sorted(map('::'.join, borrowers)))}: "
                  "move what they share to a fixture module without tests")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
