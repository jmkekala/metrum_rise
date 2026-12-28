"""The test files of the Rust packages lend nothing to each other, and the check that says so."""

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

    def test_no_test_file_of_the_game_lends(self):
        self.assertEqual(check.main([]), 0)


if __name__ == "__main__":
    unittest.main()
