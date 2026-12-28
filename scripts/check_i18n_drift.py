#!/usr/bin/env python3
"""Detect drift between the source-extracted English catalog and the
published locale catalogs in unixwin/winuxcmd-i18n (issue #1127 P3).

The drift diff for a locale is the set of message keys the extracted
English catalog has that the locale catalog lacks (missing), the keys
it carries that the source no longer produces (extra), and the shared
keys whose placeholders or option tokens diverge - exactly the errors
i18n_batch.validate reports, computed here in structured form.

A fresh extraction diffed against the published catalogs is NOT empty
today: translations are reviewed artifacts that land in batches, so
master source and the zh-CN catalog carry a standing lag. Failing CI
on any drift at all would make the gate red from birth and keep it
red for reasons unrelated to the change under review. The gate is
therefore a ratchet, in the same shape as the differential baseline:
scripts/i18n-drift-baseline.json records the drift as of its last
maintainer update, and CI fails only when a change makes the drift
GROW beyond that record - the signature of a source string change
whose catalog sync was forgotten, or of a catalog edit that broke
keys. A change that deliberately adds user-visible strings updates
the record in the same PR (python3 scripts/check_i18n_drift.py
--update-baseline), which keeps the growth visible in review; a
translation sync batch shrinks it the same way.

The gate also checks that the extractor and the runtime agree about a
command's keys at all: REGISTER_COMMAND's second argument is the name
cmd_meta.cppm looks up ("command." + name + ...), so every emitted
command.<x>.* key must be spelled with it, not with the macro's first
(C++ symbol) argument. That check fails on its own, independent of the
drift baseline.

The four locale buckets above are structural: they compare key sets,
placeholders and option tokens. A translation written from an older
English sentence passes all four when the source sentence is rewritten
with the same placeholders, so the gate stays green while the product
shows text the code no longer says. The catalog stores only translations
and no source text, so the missing anchor is kept on this side:
scripts/i18n-source-hashes.json records a truncated sha256 of every
extracted source string when the baseline is written. The source_changed
bucket fails the run when a recorded key's current source hashes
differently (and when a key has no record at all), and
--update-baseline re-records the hashes deliberately and visibly in
review. The record is a hash, not the text, so the file stays small and
its diff shows exactly which keys moved.
"""

from __future__ import annotations

import argparse
import ast
import hashlib
import importlib.util
import json
import re
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DEFAULT_BASELINE = Path(__file__).resolve().with_name("i18n-drift-baseline.json")
DEFAULT_SOURCE_HASHES = Path(__file__).resolve().with_name("i18n-source-hashes.json")
BUCKETS = ("missing", "extra", "placeholder_mismatch", "option_token_changed", "other")
HASH_LENGTH = 16
EXCERPT_LENGTH = 160
SOURCE_HASHES_NOTE = (
    "sha256-16 of every extracted English source string, recorded when the "
    "drift baseline was written. The source_changed bucket fails the run when "
    "a recorded key's current source hashes differently, and when a key in the "
    "source has no record here at all; the locale buckets in "
    "i18n-drift-baseline.json are structural and cannot see a rewritten "
    "sentence whose placeholders did not change. Re-running "
    "scripts/check_i18n_drift.py --update-baseline accepts the new hashes "
    "deliberately and makes the change visible in review - growth in this file "
    "is deliberate; do not record it without the catalogs it affects."
)


def _load_batch():
    spec = importlib.util.spec_from_file_location(
        "i18n_batch", Path(__file__).resolve().with_name("i18n_batch.py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def catalog_drift(batch, base: dict, translated: dict) -> dict:
    """Structured form of i18n_batch.validate's verdict for one catalog."""
    drift = {bucket: [] for bucket in BUCKETS}
    for error in batch.validate(base, translated):
        if error.startswith("key mismatch: "):
            payload = error[len("key mismatch: "):]
            missing_part, _, extra_part = payload.partition(" extra=")
            drift["missing"] = ast.literal_eval(missing_part[len("missing="):])
            drift["extra"] = ast.literal_eval(extra_part)
        elif error.startswith("placeholder mismatch: "):
            drift["placeholder_mismatch"].append(error[len("placeholder mismatch: "):])
        elif error.startswith("option token changed: "):
            drift["option_token_changed"].append(error[len("option token changed: "):])
        else:
            drift["other"].append(error)
    return {bucket: sorted(values) for bucket, values in drift.items() if values}


RUNTIME_NAME_KEYS = (
    '"command." + std::string(name) + ".description"',
    '"command." + std::string(name) + ".option."',
)

IDENTIFIER = r"[A-Za-z0-9_]+"
# test_bracket.cpp registers the literal "["; the runtime special-cases it in
# cmd_meta.cppm's synopsis_looks_like_usage and command_context.cppm.
NON_IDENTIFIER_COMMAND_NAMES = frozenset({"["})


def runtime_lookup_shape(meta_source: Path) -> list[str]:
    """Failures when cmd_meta.cppm no longer builds keys from the meta name."""
    if not meta_source.is_file():
        return [f"no runtime help formatter at {meta_source}; the command-name "
                "check cannot verify what keys WinuxCmd looks up"]
    text = meta_source.read_text(encoding="utf-8", errors="replace")
    flattened = " ".join(text.split())
    return [f"{meta_source.name}: missing runtime lookup shape {shape}"
            for shape in RUNTIME_NAME_KEYS if shape not in flattened]


def runtime_meta_path(source: Path) -> Path:
    """cmd_meta.cppm that keys the help text for the command tree in use."""
    return source.parent / "core" / "cmd_meta.cppm"


SYMBOL_KEY = re.compile(r"command\.([A-Za-z0-9_]+_cmd)\.")
SOURCE_SUFFIXES = {".cpp", ".cppm", ".h", ".hpp", ".rs"}
# Build output, vendored dependencies and gate scratch trees hold generated
# sources and symlink fixtures; scanning them is both slow and wrong.
SKIP_DIRS = frozenset({"target", "build", "build-vs", "node_modules", ".git",
                       "scratch", "out", ".wpm"})


def registered_command_names(batch, source: Path) -> set[str]:
    names = set()
    for path in sorted(source.glob("*.cpp")):
        text = path.read_text(encoding="utf-8", errors="replace")
        for body in batch.calls(text, "REGISTER_COMMAND"):
            args = batch.split_args(body)
            if len(args) >= 4:
                try:
                    names.add(registered_name(args, path))
                except ValueError:
                    continue
    return names


def symbol_key_prefixes(batch, source: Path, messages: dict) -> list[str]:
    """No key may be spelled command.<symbol>_cmd.* instead of command.<name>.*.

    The extractor bug had a second life: the printf port copied the
    extractor's symbol-keyed output into its own tr! call sites, so
    command.printf_cmd.error.* became a real runtime lookup nobody reads -
    the runtime asks for command.printf.error.*. Catching the prefix in the
    source is what that leak needs, because the extractor cannot: a literal
    tr! key is extracted exactly as written.
    """
    names = registered_command_names(batch, source)
    failures = []
    for key in sorted(messages):
        match = SYMBOL_KEY.match(key)
        if match and match.group(1) not in names:
            failures.append(f"catalog key {key} uses the C++ symbol "
                            f"{match.group(1)!r} as the command name")
    tree = source.parent
    roots = [tree]
    if (tree.parent / "rust2" / "crates").is_dir():
        roots.append(tree.parent / "rust2" / "crates")
    for root in roots:
        for path in sorted(root.rglob("*")):
            if any(part in SKIP_DIRS for part in path.relative_to(root).parts):
                continue
            if not path.is_file() or path.suffix not in SOURCE_SUFFIXES:
                continue
            try:
                text = path.read_text(encoding="utf-8", errors="replace")
            except OSError:
                continue
            for match in SYMBOL_KEY.finditer(text):
                if match.group(1) in names:
                    continue
                line = text.count("\n", 0, match.start()) + 1
                failures.append(
                    f"{path.relative_to(root.parent)}:{line}: runtime key uses "
                    f"the C++ symbol {match.group(1)!r} as the command name; "
                    f"the runtime looks up "
                    f"{match.group(1)[:-len('_cmd')]}")
    return sorted(set(failures))


def registered_name(args: list[str], path: Path) -> str:
    """REGISTER_COMMAND's cmd_name (second argument) for one call.

    Parsed here rather than through i18n_batch.command_name on purpose: if
    the extractor regresses to the macro symbol, the check must still read the
    runtime's name and fail instead of agreeing with the regression.
    """
    parts = re.findall(r'"(?:\\.|[^"\\])*"',
                       re.sub(r"/\*.*?\*/|//[^\n]*", " ", args[1], flags=re.S))
    if not parts:
        raise ValueError(f"{path.name}: no string literal command name")
    name = "".join(ast.literal_eval(part) for part in parts)
    if re.fullmatch(IDENTIFIER, name) or name in NON_IDENTIFIER_COMMAND_NAMES:
        return name
    raise ValueError(f"{path.name}: unknown command name {name!r}; add it to "
                     "NON_IDENTIFIER_COMMAND_NAMES with the runtime lookup that "
                     "expects it")


def command_name_drift(batch, source: Path, base: dict) -> list[str]:
    """Every REGISTER_COMMAND help key must use the name the runtime looks up.

    REGISTER_COMMAND(symbol, "name", synopsis, description, ...) hands
    cmd_name to CommandMeta, and cmd_meta.cppm builds
    "command." + name + ".description"/".option." from that meta name. The
    extractor used to key those messages by the first argument instead, so
    registrations whose symbol differs from the command name (time_cmd/time,
    bracket/[ and seven more) minted keys that never matched the runtime
    lookup and their help stayed English. Assert the emitted catalog against
    the registration arguments so that regression cannot come back unnoticed.
    """
    failures = runtime_lookup_shape(runtime_meta_path(source))
    failures += symbol_key_prefixes(batch, source, base["messages"])
    registered: dict[str, str] = {}
    for path in sorted(source.glob("*.cpp")):
        text = path.read_text(encoding="utf-8", errors="replace")
        for body in batch.calls(text, "REGISTER_COMMAND"):
            args = batch.split_args(body)
            if len(args) < 4:
                continue
            try:
                name = registered_name(args, path)
            except ValueError as error:
                failures.append(str(error))
                continue
            symbol = batch.strip_comments(args[0]).strip()
            registered[name] = path.name
            description = batch.string_value(args[3])
            synopsis = batch.string_value(args[2])
            for suffix, expected in (("synopsis", synopsis),
                                     ("description", description)):
                key = f"command.{name}.{suffix}"
                if key not in base["messages"]:
                    failures.append(f"{path.name}: {key} is not in the catalog "
                                    f"(REGISTER_COMMAND registers {name!r})")
                elif base["messages"][key] != expected:
                    failures.append(f"{path.name}: {key} does not carry the "
                                    "registration's text")
                stale = f"command.{symbol}.{suffix}"
                if symbol != name and stale in base["messages"]:
                    failures.append(f"{path.name}: {stale} is keyed by the macro "
                                    f"symbol; the runtime looks up {key}")
        try:
            emitted = batch.registration_messages(text, path)
        except ValueError as error:
            failures.append(str(error))
            continue
        for key in sorted(set(emitted) - set(base["messages"])):
            failures.append(f"{path.name}: {key} is not in the catalog")
        for key in sorted({key for key in emitted
                           if key.startswith("command.")
                           and key.split(".")[1] not in registered}):
            failures.append(f"{path.name}: {key} names a command no "
                            "REGISTER_COMMAND in this file registers")
    emitted = {key[len("command."):].split(".")[0]
               for key in base["messages"]
               if key.startswith("command.") and key.endswith(".description")}
    for name in sorted(emitted - set(registered)):
        failures.append(f"command.{name}.description has no REGISTER_COMMAND")
    for name in sorted(set(registered) - emitted):
        failures.append(f"REGISTER_COMMAND {name!r} "
                        f"({registered[name]}) emitted no description key")
    return failures


def measure(batch, base: dict, i18n_repo: Path) -> dict:
    locales = {}
    for catalog_path in sorted(i18n_repo.glob("catalogs/*/catalog.json")):
        translated = json.loads(catalog_path.read_text(encoding="utf-8"))
        locales[catalog_path.parent.name] = catalog_drift(batch, base, translated)
    return locales


def source_hash(value: str) -> str:
    """Truncated sha256 of one extracted source string.

    The catalog holds translations only, so this is the only place the
    English side of a key survives between baseline writes.
    """
    return hashlib.sha256(value.encode("utf-8")).hexdigest()[:HASH_LENGTH]


def source_hash_index(base: dict) -> dict[str, str]:
    return {key: source_hash(str(value))
            for key, value in base["messages"].items()}


def source_excerpt(value: str) -> str:
    """The current text, when short enough to quote next to its hash."""
    flattened = " ".join(str(value).split())
    if not flattened or len(flattened) > EXCERPT_LENGTH:
        return ""
    return f": {json.dumps(flattened, ensure_ascii=False)}"


def source_drift(base: dict, recorded: dict[str, str]) -> tuple[list[str], list[str]]:
    """(changed, unrecorded) source keys against the recorded hash index.

    A recorded key whose source now hashes differently is the drift the
    structural locale buckets cannot see. The recorded side is a hash, so
    the report quotes the current text (the actionable side) rather than a
    character diff; both hashes are named so the change is verifiable.
    """
    current = source_hash_index(base)
    changed: list[str] = []
    unrecorded: list[str] = []
    for key in sorted(current):
        previous = recorded.get(key)
        if previous is None:
            unrecorded.append(key)
            continue
        if previous != current[key]:
            changed.append(f"{key} (recorded {previous}, now {current[key]})"
                           f"{source_excerpt(base['messages'][key])}")
    return changed, unrecorded


def write_source_hashes(path: Path, base: dict) -> int:
    """Record the current source hashes; the deliberate baseline adoption."""
    payload = {
        "format": 1,
        "hash": f"sha256-{HASH_LENGTH}",
        "recorded_at": datetime.now(timezone.utc).isoformat(),
        "note": SOURCE_HASHES_NOTE,
        "keys": source_hash_index(base),
    }
    path.write_text(json.dumps(payload, indent=2, ensure_ascii=False) + "\n",
                    encoding="utf-8")
    return len(payload["keys"])


def keep_out_new_legacy(previous: dict, current: dict) -> list[tuple[str, str, str]]:
    """Drop legacy.<hash> items the previous baseline did not record.

    --update-baseline re-records whatever a run measures, so a branch that
    merges main and refreshes the baseline would otherwise record every
    legacy literal a port absorbed or retired. Those go through a
    winuxcmd-i18n PR instead (captain ruling, 2026-12-08 / 2026-12-23).
    Entries the previous baseline already held are kept, so main's standing
    record is never rewritten. Mutates current; returns what it dropped.
    """
    dropped = []
    for locale, buckets in current.items():
        for bucket, items in buckets.items():
            was = set(previous.get(locale, {}).get(bucket, []))
            keep = []
            for item in items:
                if str(item).startswith("legacy.") and item not in was:
                    dropped.append((locale, bucket, str(item)))
                else:
                    keep.append(item)
            buckets[bucket] = keep
        for bucket in [b for b, items in buckets.items() if not items]:
            del buckets[bucket]
    return sorted(dropped)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--i18n-repo", type=Path, required=True,
                        help="checkout of unixwin/winuxcmd-i18n")
    parser.add_argument("--source", type=Path, default=ROOT / "src" / "commands",
                        help="source tree for i18n_batch.extract (default: src/commands)")
    parser.add_argument("--baseline", type=Path, default=DEFAULT_BASELINE)
    parser.add_argument("--source-hashes", type=Path, default=DEFAULT_SOURCE_HASHES,
                        help="record of extracted source-string hashes "
                             "(the source_changed anchor)")
    parser.add_argument("--update-baseline", action="store_true",
                        help="record the currently measured drift as the baseline")
    parser.add_argument("--allow-legacy", action="store_true",
                        help="with --update-baseline: also record new legacy.<hash> "
                             "entries (only on the captain's explicit ruling; the "
                             "i18n-baseline-growth job still flags them)")
    args = parser.parse_args()
    batch = _load_batch()
    try:
        base = batch.extract(args.source)
    except ValueError as error:
        return report_naming([str(error)])
    current = measure(batch, base, args.i18n_repo)
    naming = command_name_drift(batch, args.source, base)
    if args.update_baseline:
        previous = {}
        if args.baseline.is_file():
            previous = json.loads(args.baseline.read_text(encoding="utf-8")).get("locales", {})
        kept_out = [] if args.allow_legacy else keep_out_new_legacy(previous, current)
        for locale, bucket, item in kept_out:
            print(f"{locale}: not recording legacy entry ({bucket}): {item}")
        if kept_out:
            print(f"left {len(kept_out)} new legacy.<hash> entr"
                  f"{'y' if len(kept_out) == 1 else 'ies'} out of the baseline: legacy "
                  "records are retired through a winuxcmd-i18n PR, never recorded here "
                  "(scripts/check_i18n_baseline_growth.py)")
        payload = {
            "format": 1,
            "recorded_at": datetime.now(timezone.utc).isoformat(),
            "note": ("Pre-existing drift between master source extraction and the "
                     "published locale catalogs, recorded when the drift gate "
                     "landed (issue #1127 P3). May only shrink as translation "
                     "sync batches land; growth in a PR must be deliberate and "
                     "visible here. Source-string drift (a rewritten English "
                     "sentence behind an unchanged key) is recorded separately in "
                     "scripts/i18n-source-hashes.json."),
            "locales": current,
        }
        args.baseline.write_text(json.dumps(payload, indent=2, ensure_ascii=False) + "\n",
                                 encoding="utf-8")
        hash_count = write_source_hashes(args.source_hashes, base)
        total = sum(len(v) for loc in current.values() for v in loc.values())
        print(f"recorded drift baseline: {total} item(s) across {len(current)} "
              f"locale(s); recorded {hash_count} source hash(es)")
        if naming:
            return report_naming(naming)
        return 0
    if naming:
        return report_naming(naming)
    if not args.baseline.is_file():
        print(f"no drift baseline at {args.baseline}; run with --update-baseline to record one")
        return 2
    if not args.source_hashes.is_file():
        print(f"no source hash record at {args.source_hashes}; run with "
              "--update-baseline to record one")
        return 2
    recorded = json.loads(args.baseline.read_text(encoding="utf-8")).get("locales", {})
    recorded_hashes = json.loads(
        args.source_hashes.read_text(encoding="utf-8")).get("keys", {})
    failures = []
    for locale in sorted(set(recorded) | set(current)):
        for bucket in BUCKETS:
            now = set(current.get(locale, {}).get(bucket, []))
            was = set(recorded.get(locale, {}).get(bucket, []))
            for item in sorted(now - was):
                failures.append(f"{locale}: new drift ({bucket}): {item}")
            for item in sorted(was - now):
                print(f"{locale}: drift resolved ({bucket}): {item}")
    changed, unrecorded = source_drift(base, recorded_hashes)
    failures += [f"source drift (source_changed): {item}" for item in changed]
    failures += [f"source drift (source_changed): {key} has no recorded source "
                 "hash; record it with --update-baseline" for key in unrecorded]
    for key in sorted(set(recorded_hashes) - set(base["messages"])):
        print(f"source key no longer extracted (source_changed): {key}")
    if failures:
        print("\n".join(failures))
        print("i18n drift grew beyond scripts/i18n-drift-baseline.json; sync the "
              "catalogs in unixwin/winuxcmd-i18n, or - for deliberate new source "
              "strings - record the growth in the same PR with "
              "scripts/check_i18n_drift.py --update-baseline")
        if changed or unrecorded:
            print("a source_changed item means the English text behind a key moved "
                  "while the catalog still holds the translation written from the "
                  "old text: review the affected catalogs, then record the new "
                  "hashes with --update-baseline (that acceptance is deliberate and "
                  "shows up in the diff of scripts/i18n-source-hashes.json)")
        return 1
    total = sum(len(v) for loc in current.values() for v in loc.values())
    print(f"i18n drift OK ({total} recorded item(s), none new; "
          f"{len(recorded_hashes)} source hash(es) recorded, none changed)")
    return 0


def report_naming(failures: list[str]) -> int:
    print("\n".join(failures))
    print("the extractor and the runtime disagree about a command's help keys: "
          "REGISTER_COMMAND's second argument is the command name cmd_meta.cppm "
          "looks up, so catalog keys must be built from it, never from the "
          "macro's first (C++ symbol) argument")
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
