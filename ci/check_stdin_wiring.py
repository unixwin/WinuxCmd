#!/usr/bin/env python3
"""S1: a rust2 command whose library code reads io.stdin must be wired, in its
C++ shim, to a stdin-bearing bridge entry; otherwise it silently reads EOF.
Text-level heuristic. Limits: a stdin read hidden behind a helper that takes
only `&mut dyn Read` is not seen (false negative); `io.stdin` inside test
modules is a false positive (add the command to ci/stdin-exempt.txt)."""
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[1]
SHIMS = ROOT / "src" / "commands"
RUST = ROOT / "rust2" / "crates" / "winux-cmds" / "src"
BRIDGE = ROOT / "src" / "bridge" / "rust2_bridge.cppm"
EXEMPT = ROOT / "ci" / "stdin-exempt.txt"

NO_STDIN = {"run_command", "run_command_no_stdin"}
CALL = re.compile(r'rust2::(run_command\w*)\(\s*"([^"]+)"')
READS = [re.compile(r"\bio\s*\.\s*stdin\b"),
         re.compile(r"\bIo\s*\{[^}]*\bstdin\b")]


def exempt_names():
    names = set()
    if EXEMPT.exists():
        for line in EXEMPT.read_text(encoding="utf-8").splitlines():
            line = line.split("#", 1)[0].strip()
            if line:
                names.add(line)
    return names


def rust_reads_stdin(name):
    files = []
    single = RUST / f"{name}.rs"
    if single.is_file():
        files.append(single)
    folder = RUST / name
    if folder.is_dir():
        files += sorted(folder.rglob("*.rs"))
    if not files:
        return None
    text = "\n".join(f.read_text(encoding="utf-8", errors="replace") for f in files)
    return any(p.search(text) for p in READS)


def main():
    wiring = {}
    for shim in sorted(SHIMS.glob("*.cpp")):
        src = shim.read_text(encoding="utf-8", errors="replace")
        for entry, name in CALL.findall(src):
            wiring.setdefault(name, (shim, set()))[1].add(entry)
    errors, warnings, ok = [], [], exempt_names()
    for name, (shim, used) in sorted(wiring.items()):
        reads = rust_reads_stdin(name)
        has_stdin_entry = any(e not in NO_STDIN for e in used)
        if reads is None:
            warnings.append(f"{name}: no Rust source found (shim {shim.name})")
        elif reads and not has_stdin_entry and name not in ok:
            errors.append(f"{name}: Rust reads io.stdin but {shim.name} only "
                          f"uses {sorted(used)} -> command will see EOF")
        elif has_stdin_entry and not reads:
            warnings.append(f"{name}: shim has a stdin entry but Rust never "
                            f"reads io.stdin (needless slurp/block risk)")
    bridge = BRIDGE.read_text(encoding="utf-8", errors="replace")
    if re.search(r'kRust2StdinCommands\s*\{\s*"', bridge):
        errors.append("bridge: kRust2StdinCommands allowlist was re-populated (S2)")
    for w in warnings:
        print("warning:", w)
    for e in errors:
        print("ERROR:", e)
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
