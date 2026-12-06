"""Regression fixtures for REGISTER_COMMAND's catalog key naming.

The extractor used to key help messages by the macro's first argument (the
C++ symbol). The runtime keys them by the command name the user types
(cmd_meta.cppm: "command." + name + ".description"), so registrations whose
symbol differs from the command name minted keys nothing ever looked up.
These fixtures pin the command-name side and the explicit handling of a
command name that is not a plain identifier ("[").
"""

import tempfile
import unittest
from pathlib import Path

from scripts import check_i18n_drift as drift
from scripts import i18n_batch as batch

ROOT = Path(__file__).resolve().parents[2]

# What cmd_meta.cppm's help formatter builds. A source tree handed to the
# drift check must carry this shape or the check reports the runtime side.
RUNTIME_SHAPE = """
auto format_help_text(std::string_view name) -> std::string {
  const auto translated_description = winux::i18n::translate(
      "command." + std::string(name) + ".description", description);
  const auto option_key = "command." + std::string(name) + ".option." + tail;
}
"""

OPTIONS = '''auto constexpr SAMPLE_OPTIONS = std::array{
    OPTION("-n", "--number", "number the lines"),
};
'''

REGISTRATION = '''REGISTER_COMMAND(
    {symbol}, /* name */ "{name}", "synopsis for {name}",
    "description for {name}", "examples", "see also", "author",
    "copyright", SAMPLE_OPTIONS) {{
  return 0;
}}
'''


class CommandNameTests(unittest.TestCase):
    def keys(self, symbol, name):
        source = OPTIONS + REGISTRATION.format(symbol=symbol, name=name)
        return batch.registration_messages(source, Path("sample.cpp"))

    def test_symbol_and_name_that_differ_use_the_command_name(self):
        messages = self.keys("time_cmd", "time")
        self.assertIn("command.time.description", messages)
        self.assertIn("command.time.synopsis", messages)
        self.assertIn("command.time.option.number", messages)
        self.assertNotIn("command.time_cmd.description", messages)
        self.assertNotIn("command.time_cmd.synopsis", messages)

    def test_symbol_equal_to_name_is_unchanged(self):
        self.assertEqual(set(self.keys("ls", "ls")),
                         {"command.ls.synopsis", "command.ls.description",
                          "command.ls.option.number"})

    def test_bracket_registers_the_runtime_name(self):
        # test_bracket.cpp registers the literal "[" - not an identifier, and
        # therefore listed explicitly instead of being skipped.
        messages = self.keys("bracket", "[")
        self.assertIn("command.[.description", messages)
        self.assertNotIn("command.bracket.description", messages)

    def test_unknown_non_identifier_name_fails_closed(self):
        with self.assertRaisesRegex(ValueError, "not a plain identifier"):
            self.keys("odd", "weird name")

    def test_non_literal_name_fails_closed(self):
        source = OPTIONS + REGISTRATION.format(symbol="odd", name="odd").replace(
            '"odd", "synopsis for odd"', 'NAME, "synopsis for odd"')
        with self.assertRaisesRegex(ValueError, "not a string literal"):
            batch.registration_messages(source, Path("odd.cpp"))


class DriftGateTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix="winux-i18n-drift-")
        self.addCleanup(self.temporary.cleanup)
        self.source = Path(self.temporary.name) / "commands"
        self.source.mkdir()
        core = self.source.parent / "core"
        core.mkdir()
        self.meta = core / "cmd_meta.cppm"
        self.meta.write_text(RUNTIME_SHAPE, encoding="utf-8")

    def register(self, file, symbol, name):
        (self.source / file).write_text(
            OPTIONS + REGISTRATION.format(symbol=symbol, name=name),
            encoding="utf-8")

    def catalog(self):
        messages = {}
        for path in sorted(self.source.glob("*.cpp")):
            messages.update(batch.registration_messages(
                path.read_text(encoding="utf-8"), path))
        return {"schema": 1, "locale": "en-US", "messages": messages}

    def check(self, catalog=None):
        return drift.command_name_drift(
            batch, self.source, catalog if catalog is not None else self.catalog())

    def test_extracted_catalog_passes(self):
        self.register("time.cpp", "time_cmd", "time")
        self.register("test_bracket.cpp", "bracket", "[")
        self.assertEqual(self.check(), [])

    def test_catalog_keyed_by_the_macro_symbol_fails(self):
        # The exact regression: extractor and catalog agree on the symbol.
        self.register("time.cpp", "time_cmd", "time")
        catalog = self.catalog()
        messages = catalog["messages"]
        for suffix in ("synopsis", "description", "option.number"):
            messages[f"command.time_cmd.{suffix}"] = messages.pop(
                f"command.time.{suffix}")
        failures = self.check(catalog)
        self.assertTrue(any("command.time_cmd.description" in item
                            and "macro symbol" in item for item in failures),
                        failures)

    def test_missing_runtime_lookup_shape_fails(self):
        self.meta.write_text("auto format_help_text() { return 0; }\n",
                             encoding="utf-8")
        self.register("time.cpp", "time_cmd", "time")
        failures = self.check()
        self.assertTrue(any("runtime lookup shape" in item for item in failures),
                        failures)

    def test_missing_runtime_meta_fails(self):
        self.meta.unlink()
        self.register("time.cpp", "time_cmd", "time")
        failures = self.check()
        self.assertTrue(any("cannot verify" in item for item in failures),
                        failures)

    def test_registration_without_a_key_fails(self):
        self.register("time.cpp", "time_cmd", "time")
        catalog = self.catalog()
        del catalog["messages"]["command.time.synopsis"]
        failures = self.check(catalog)
        self.assertTrue(any("command.time.synopsis" in item for item in failures),
                        failures)

    def test_command_key_without_registration_fails(self):
        self.register("time.cpp", "time_cmd", "time")
        catalog = self.catalog()
        catalog["messages"]["command.ghost.description"] = "ghost"
        failures = self.check(catalog)
        self.assertTrue(any("command.ghost.description has no REGISTER_COMMAND"
                            in item for item in failures), failures)


class SymbolPrefixTests(unittest.TestCase):
    """command.<symbol>_cmd.* must not survive in a key or a runtime lookup.

    The printf port copied the extractor's symbol-keyed output into its tr!
    calls, so command.printf_cmd.error.* became a runtime key nobody reads.
    The extractor cannot see that (a literal tr! key is extracted as written),
    which is why the drift gate scans the source too.
    """

    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix="winux-i18n-sym-")
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        self.source = self.root / "src" / "commands"
        self.source.mkdir(parents=True)
        self.meta = self.root / "src" / "core" / "cmd_meta.cppm"
        self.meta.parent.mkdir(parents=True)
        self.meta.write_text(RUNTIME_SHAPE, encoding="utf-8")
        self.register("printf.cpp", "printf_cmd", "printf")

    def register(self, file, symbol, name):
        (self.source / file).write_text(
            OPTIONS + REGISTRATION.format(symbol=symbol, name=name),
            encoding="utf-8")

    def catalog(self):
        """Only this tree's registrations - batch.extract also walks the whole
        repository (src/ plus every rust2 crate), which is the expensive part
        and irrelevant here."""
        messages = {}
        for path in sorted(self.source.glob("*.cpp")):
            messages.update(batch.registration_messages(
                path.read_text(encoding="utf-8"), path))
        return {"schema": 1, "locale": "en-US", "messages": messages}

    def check(self, catalog=None):
        base = catalog or self.catalog()
        return drift.symbol_key_prefixes(batch, self.source, base["messages"])

    def test_clean_tree_passes(self):
        self.assertEqual(self.check(), [])

    def test_symbol_keyed_catalog_entry_fails(self):
        catalog = self.catalog()
        catalog["messages"]["command.printf_cmd.synopsis"] = (
            catalog["messages"].pop("command.printf.synopsis"))
        failures = self.check(catalog)
        self.assertTrue(any("command.printf_cmd.synopsis" in item
                            for item in failures), failures)

    def test_symbol_keyed_rust_lookup_fails(self):
        rust = self.root / "rust2" / "crates" / "winux-cmds" / "src"
        rust.mkdir(parents=True)
        (rust / "printf.rs").write_text(
            'fn f(ctx: &Ctx) { tr!(ctx, "command.printf_cmd.error.bad", "x"); }\n',
            encoding="utf-8")
        failures = self.check()
        self.assertTrue(any("printf.rs" in item and "printf_cmd" in item
                            for item in failures), failures)

    def test_symbol_keyed_cpp_literal_fails(self):
        (self.source / "printf.cpp").write_text(
            OPTIONS
            + REGISTRATION.format(symbol="printf_cmd", name="printf")
            + '\nconstexpr auto KEY = "command.printf_cmd.error.bad";\n',
            encoding="utf-8")
        failures = self.check()
        self.assertTrue(any("printf.cpp" in item and "printf_cmd" in item
                            for item in failures), failures)

    def test_a_real_command_named_with_cmd_suffix_is_not_flagged(self):
        # A command genuinely called `foo_cmd` registers its own name, so the
        # prefix is legitimate and must not be reported.
        self.register("foo.cpp", "foo_cmd", "foo_cmd")
        failures = self.check()
        self.assertFalse(any("foo_cmd" in item for item in failures), failures)


if __name__ == "__main__":
    unittest.main()
