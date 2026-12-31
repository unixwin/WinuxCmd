"""Per-PRODUCT reductions in addition to the short cross-case witnesses in triage.tsv."""

from dataclasses import replace
import json
import os
from pathlib import Path
import sys

from cases import corpus
from run import diff, execute, observe, oracles
from triage import classify


def candidates(c):
    """Delete surplus setup, data and selected flags, keeping the operation safe."""
    for i, (name, kind, mode, data) in enumerate(c.nodes):
        others = c.nodes[:i] + c.nodes[i + 1:]
        # A dangling link exercises a different canonicalization path.
        target = any(k == "l" and os.fsdecode(t) == name for _, k, _, t in others)
        if not target and not any(n.startswith(name + "/") for n, *_ in others):
            yield replace(c, nodes=others)
        if kind == "f":
            for shorter in (b"", data[:1]):
                if len(shorter) < len(data):
                    node = (name, kind, mode, shorter)
                    yield replace(c, nodes=c.nodes[:i] + (node,) + c.nodes[i + 1:])
        if kind == "l" and c.app == "readlink" and c.name.startswith(("raw-", "zero-", "no-lf-")):
            if data.startswith(b"C:"):
                shorter = b"C:\\"
            elif b"\\" in data:
                shorter = b"\\"
            else:
                shorter = bytes([next(x for x in data if x >= 128)])
            if len(shorter) < len(data):
                node = (name, kind, mode, shorter)
                yield replace(c, nodes=c.nodes[:i] + (node,) + c.nodes[i + 1:])

    for shorter in (b"", b"\xff", c.stdin[-1:], c.stdin[:1]):
        if len(shorter) < len(c.stdin) and shorter in c.stdin:
            yield replace(c, stdin=shorter)

    # Retain -n0/-zx on shred and status=none on dd. Never use random passes,
    # timed statistics, arbitrary new operands, or external helpers.
    flags = {
        "cp": {"-v", "-R", "-p", "-n", "--update=none", "--parents"},
        "mv": {"-v", "-n", "--update=none"},
        "install": {"-p", "-D"},
        "mkdir": {"-p", "-v"},
        "rmdir": {"-p", "-v"},
        "rm": {"-i", "-v", "-f", "-d", "-r", "--"},
        "touch": {"-a", "-m", "-c", "-h"},
        "readlink": {"-z", "-n"},
        "dd": {"bs=9", "cbs=7", "cbs=1", "cbs=2", "conv=ascii"},
    }
    for i, arg in enumerate(c.args):
        if arg in flags.get(c.app, set()):
            yield replace(c, args=c.args[:i] + c.args[i + 1:])
        if c.app == "dd" and arg in ("cbs=7", "cbs=2"):
            yield replace(c, args=c.args[:i] + ("cbs=1",) + c.args[i + 1:])
    if c.app == "ln" and c.name == "symbolic-high" and len(c.args[1]) > 1:
        yield replace(c, args=("-s", os.fsdecode(b"\xff"), "l"))
    if c.app in ("cp", "mv") and c.name == "two" and len(c.args) == 4:
        yield replace(c, args=c.args[:-1])


def signature(g, w):
    # Keep the exact diagnostic bytes, the two statuses, which stdout streams
    # are nonempty, and the precise set of observably different fields.
    return (g["exit"], w["exit"], g["stderr"], w["stderr"],
            bool(g["stdout"]), bool(w["stdout"]), diff(g, w))


def minimize(c, row, root, driver, refs):
    goal = signature(row["gnu"], row["wx"])
    seen = {c}
    while True:
        for smaller in candidates(c):
            if smaller in seen:
                continue
            seen.add(smaller)
            g = execute(root, smaller, [refs[c.app][0]])
            w = execute(root, smaller, [driver, c.app])
            if signature(g, w) == goal:
                c = smaller
                break
        else:
            break
    final = observe(root, driver, refs, c)
    assert signature(final["gnu"], final["wx"]) == goal
    return c, final


def fixture(c):
    return dict(argv=[os.fsencode(arg).hex() for arg in c.args], stdin=c.stdin.hex(),
                nodes=[[os.fsencode(name).hex(), kind, f"{mode:04o}", data.hex()]
                       for name, kind, mode, data in c.nodes],
                mask=f"{c.mask:04o}", times=c.times)


def main():
    driver, legacy, root, raw, output = (Path(p).resolve() for p in sys.argv[1:])
    refs = oracles(legacy)
    with raw.open() as f:
        rows = list(map(json.loads, f))
    results = classify(rows)
    total = reduced = 0
    with output.open("w", encoding="ascii") as out:
        for c, row in zip(corpus(), rows, strict=True):
            if results[c.id][0] != "PRODUCT":
                continue
            small, result = minimize(c, row, root, driver, refs)
            reduced += int(small != c)
            total += 1
            if c == small:
                assert row == result
            entry = dict(id=c.id, input=fixture(small), observed=result if c != small else "original")
            print(json.dumps(entry, separators=(",", ":")), file=out, flush=True)
    print("PRODUCT", total, "further reduced", reduced)


if __name__ == "__main__":
    main()
