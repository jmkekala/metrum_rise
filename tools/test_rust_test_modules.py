"""The test files of the Rust packages lend nothing to each other, their towns are listed, and the checks that say so."""

from pathlib import Path
import tempfile
import unittest

import rust_test_modules as check


class RustTestModulesTests(unittest.TestCase):
    def lenders(self, files):
        with tempfile.TemporaryDirectory() as folder:
            for name, text in files.items():
                path = Path(folder) / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(text)
            return {"::".join(lender): sorted(map("::".join, borrowers))
                    for lender, borrowers in check.Crate(folder).lenders().items()}

    def test_a_borrowed_test_file_is_named_with_its_borrower(self):
        files = {
            "lib.rs": "mod a;\nmod b;\n",
            "a.rs": "#[cfg(test)]\nmod tests;\n",
            "a/tests.rs": "pub fn town() {}\n#[test]\nfn one() { town(); }\nmod part;\n",
            # A module inside a test module may read it.
            "a/tests/part.rs": "use super::town;\n#[test]\nfn two() { town() }\n",
            "b.rs": "#[cfg(test)]\nmod tests {\n    use crate::{a::tests::{town as city}};\n    #[test]\n    fn three() { city() }\n}\n",
        }
        self.assertEqual(self.lenders(files), {"a::tests": ["b::tests"]})
        # The same through a path in code; not from a comment or a string.
        files["b.rs"] = "#[cfg(test)]\nmod tests {\n    #[test]\n    fn three() { crate::a::tests::town() }\n}\n"
        self.assertEqual(self.lenders(files), {"a::tests": ["b::tests"]})
        files["b.rs"] = "// crate::a::tests::town()\n/* a::tests::x { */ const S: &str = \"crate::a::tests::town {\";\n"
        self.assertEqual(self.lenders(files), {})

    def test_a_fixture_module_may_lend(self):
        self.assertEqual(self.lenders({
            "lib.rs": '#[cfg(any(test, feature = "test-support"))]\npub mod fixtures;\n#[cfg(test)]\n'
                      '#[path = "odd_tests.rs"]\nmod tests;\n',
            "fixtures.rs": "pub fn town() {}\n",
            "odd_tests.rs": "use crate::fixtures::town;\n#[test]\nfn one() { town() }\n",
        }), {})

    # A crate with one town test, one that only names a town, and an ignored one.
    TOWN = {
        "lib.rs": "#[cfg(test)]\nmod fixtures;\n#[cfg(test)]\nmod tests;\n",
        "fixtures.rs": "pub struct Town;\nimpl Town {\n    pub fn starter_town() -> Self { Town }\n"
                       "    pub fn settle(&mut self) { while self.core.step_frame(DT).daily_ticks == 0 {} }\n}\n"
                       "pub fn street() {}\n",
        "tests.rs": "use crate::fixtures::{Town, street};\n"
                    "#[test]\nfn a_town_grows() { let town = Town::starter_town(); }\n"
                    "// starter_town()\n#[test]\nfn a_street_lies() { street(); let s = \"starter_town()\"; }\n"
                    "#[test]\n#[ignore = \"long\"]\nfn a_town_grows_for_years() { Town::starter_town(); }\n",
    }
    LISTED = "ceiling: 1\ntests::a_town_grows\n"

    def town_faults(self, more="", listed=LISTED, **files):
        """The faults of `TOWN` with `more` tests and other `files`, against the list."""
        files = {**self.TOWN, **{f"{name}.rs": text for name, text in files.items()}}
        files["tests.rs"] += more
        with tempfile.TemporaryDirectory() as folder:
            for name, text in files.items():
                (Path(folder) / name).write_text(text)
            return check.town_faults(check.find_towns([folder]), listed, "towns.txt")

    def assert_new_town(self, name, faults):
        self.assertEqual(len(faults), 1, faults)
        self.assertRegex(faults[0], rf"^tests::{name} \(.*tests\.rs\) runs a town .*: put the check into a town that runs "
                                    r"already; a new town needs its line and a higher ceiling in towns\.txt, with the reason")

    def test_the_listed_towns_pass(self):
        self.assertEqual(self.town_faults(), [])

    def test_a_new_town_test_needs_its_line(self):
        self.assert_new_town("another", self.town_faults("#[test]\nfn another() { Town::starter_town(); }\n"))

    def test_a_town_through_a_new_fixture_is_found(self):
        # A fixture in its own module, loops of its own, a scene's text and a table of functions.
        for body, fixture in (("super::fixtures::my_town();", "pub fn my_town() { inner() }\nfn inner() { Town::starter_town(); }\n"),
                              ("Town.settle();", ""),
                              ("night();", "pub fn night() { while core.time.minute_of_day < 480 { core.step_frame(DT); } }\n"),
                              ("scene();", 'pub fn scene() { build(r#"{"op": "run", "days": 3}"#) }\n'),
                              ("for make in MADE { make() }", "pub const MADE: [fn(); 1] = [mine];\nfn mine() { Town.run_days(2); }\n")):
            with self.subTest(body):
                self.assert_new_town("another", self.town_faults(
                    f"use crate::fixtures::*;\n#[test]\nfn another() {{ {body} }}\n",
                    fixtures=self.TOWN["fixtures.rs"] + fixture))

    def test_a_load_into_an_empty_town_is_none(self):
        self.assertEqual(self.town_faults("#[test]\nfn a_street_loads() { crate::fixtures::save_and_load(); }\n",
                                          fixtures=self.TOWN["fixtures.rs"] + "pub fn save_and_load() { Town::starter_town(); }\n"), [])

    def test_a_town_test_that_is_gone_lowers_the_ceiling(self):
        listed = "ceiling: 2\ntests::a_town_grows\ntests::another\n"
        self.assertEqual(self.town_faults(listed=listed),
                         ["tests::another is no town test any more: take its line out of towns.txt and lower the ceiling"])

    def test_the_ceiling_is_the_length_of_the_list(self):
        self.assertEqual(self.town_faults(listed="ceiling: 2\ntests::a_town_grows\n"),
                         ["towns.txt: the ceiling of 2 is above the 1 towns listed: lower it"])
        self.assertEqual(self.town_faults(listed="ceiling: 0\ntests::a_town_grows\n"),
                         ["towns.txt: 1 towns over the ceiling of 0"])
        self.assertEqual(self.town_faults(listed="tests::a_town_grows\n"), ["towns.txt: the first line is not `ceiling: N`"])

    def test_no_test_file_of_the_game_lends_and_its_towns_are_listed(self):
        self.assertEqual(check.main([]), 0)


if __name__ == "__main__":
    unittest.main()
