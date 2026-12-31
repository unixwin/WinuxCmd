"""Fresh inputs. All file data and stdin are bytes, paths are literal argv."""
from harness import GNU, UTIL


def case(app, tag, args=(), data=b"", files=None, *, locale="C", mask=0o022,
         modes=None, links=None, dirs=(), tmpdir="."):
    return dict(id=f"{app}/{tag}", argv=[app, *args], stdin=data.hex(),
                files={p: b.hex() for p, b in (files or {}).items()},
                modes=modes or {}, links=links or {}, dirs=list(dirs), tmpdir=tmpdir,
                locale=locale, umask=f"{mask:03o}")


def stream(app, tag, data, *, args=None, right=None, path=None, files=None, **kw):
    opts = list(args if args is not None else {"cut": ["-b1-"], "pr": ["-t"]}.get(app, []))
    fixtures = dict(files or {})
    if path:
        opts.append(path)
        if data is not None:
            fixtures[path] = data
        data = b""
    if app in ("join", "comm"):
        if not path:
            opts.append("-")
        opts.append("r")
        fixtures["r"] = right if right is not None else (data if app == "join" else b"")
    return case(app, tag, opts, data, fixtures, **kw)


def probes():
    for app in GNU + UTIL:
        # In join both one-byte keys are identical. Give tsort a complete
        # edge, and ptx an indexable word with a byte of context.
        for n in range(128, 256):
            b = bytes([n])
            data = {"tsort": b + b" a", "ptx": b"a" + b}.get(app, b)
            yield stream(app, f"byte-{n:02x}", data)

        for loc in ("C", "C.UTF-8"):
            for tag, token in (
                ("range", bytes(range(128, 256))),
                ("stray", b"\x80\xbf\xff"),
                ("broken", b"\xf0(\x8c(\xc3"),
                ("overlong", b"\xc0\xaf"),
                ("utf8", "é水🦊".encode()),
                ("literal", b"d\\item"),
            ):
                data = b"k " + token + b"\n"
                rhs = b"k r\n" if app == "join" else b"k a\n"
                yield stream(app, f"{tag}-{loc}", data, right=rhs, locale=loc)
        for tag, data in [
            ("empty", b""), ("blank", b"\n\n"), ("tabs", b"a\tb\nc\td\n"),
            ("no-eol", b"one two"), ("crlf", b"k x\r\n"),
            ("nul", b"k a\x00b\n"), ("ff-nul", b"k \xff\x00z\n"),
            ("spaces", b"  k   x\n"), ("plain", b"alpha beta\ncat dog\n"),
        ]:
            yield stream(app, tag, data)
        yield case(app, "bad-option", ["--no-such-option"])
        # Same contents, different spellings. Disambiguate a literal '\'
        # from the slash path by placing a different file at the latter.
        if app == "col":  # col has no file operands
            yield case(app, "path-rejected", [r"d\in"], files={r"d\in": b"xyz\n"})
            continue
        for tag, name in [("plain", "f"), ("middle", r"d\in"), ("end", "e\\"),
                          ("start", r"\f"), ("double", r"d\\in"), ("mixed", r"d/a\b")]:
            files = {name.replace("\\", "/"): b"k decoy\n"} if tag in ("middle", "mixed") else {}
            yield stream(app, "path-" + tag, b"k actual\n", right=b"k r\n", path=name, files=files)
        yield stream(app, "path-long", b"k actual\n", right=b"k r\n", path=r"\foo")
        for tag, name, alias in [("drive", r"\f", "F:\\"), ("tail", r"\f\x", r"F:\x")]:
            yield stream(app, "path-" + tag, b"k actual\n", right=b"k r\n", path=name,
                         files={alias: b"k decoy\n"})
        yield stream(app, "path-binary", b"k \xff\n", right=b"k r\n", path=r"d\binary")
        yield stream(app, "path-absent", None, path=r"d\no", right=b"",
                     files={"d/no": b"k decoy\n"})
        yield stream(app, "path-end-absent", None, path="e\\", right=b"")
        yield stream(app, "path-symlink", None, path="s", right=b"k r\n",
                     files={"d/in": b"k decoy\n", r"d\in": b"k actual\n"}, links={"s": r"d\in"})
        yield stream(app, "path-denied-control", b"k v\n", right=b"k r\n", path="f",
                     modes={"f": "0000"})
        yield stream(app, "path-missing-control", None, path="no", right=b"")
        yield stream(app, "path-denied", b"k v\n", right=b"k r\n", path=r"d\deny",
                     modes={r"d\deny": "0000"})

    # Native output operand of traditional ptx. No shell redirection.
    for mask in (0o000, 0o002, 0o022, 0o027, 0o077, 0o777):
        for tag, name in [("plain", "o"), ("literal", r"d\o"), ("mixed", r"d/o\x")]:
            yield case("ptx", f"create-{tag}-{mask:03o}", ["-G", "-", name],
                       b"a", dirs=["d"], mask=mask)
    for mode in ("0600", "0644", "0750", "0400"):
        for tag, name in [("plain", "o"), ("literal", r"d\o")]:
            yield case("ptx", f"existing-{tag}-{mode}", ["-G", "i", name],
                       files={"i": b"a", name: b"old\n"}, modes={name: mode}, mask=0o077)
    for exists in (True, False):
        fs = {"d/o": b"keep"}
        if exists:
            fs[r"d\o"] = b"old"
        yield case("ptx", "symlink-" + ("existing" if exists else "new"),
                   ["-G", "-", "s"], b"a", fs, links={"s": r"d\o"})
    yield case("ptx", "new-empty", ["-G", "-", "o"])
    yield case("ptx", "new-binary", ["-G", r"d\i", r"d\o"], files={r"d\i": b"\xff"})
    yield case("ptx", "bad-parent", ["-G", "-", r"d/m\o"], b"a")
    yield case("ptx", "existing-empty", ["-G", "-", "o"], files={"o": b""})
    yield case("ptx", "literal-decoy", ["-G", "-", r"d\o"], b"a", {"d/o": b"keep"})
    for name, option in [("break", "-b"), ("ignore", "-i"), ("only", "-o")]:
        yield case("ptx", "path-" + name, [option, r"d\aux"], b"a b\n",
                   {r"d\aux": b"a\n", "d/aux": b"b\n"})
    for mask in (0o000, 0o022, 0o077):
        yield case("tac", f"tmp-{mask:03o}", data=b"one\ntwo\n", dirs=[r"d\tmp"],
                   tmpdir=r"d\tmp", mask=mask)

    # Field selection, line endings, widths, separators and option errors.
    matrix = {
        "cut": [
            (["-c2"], "éx\n".encode()), (["-b2"], "éx\n".encode()),
            (["-b1,3", "--output-delimiter=:"], b"\x80b\xff\n"),
            (["-f2", "-d:"], b"a:\xff:x\n"), (["-f2", "-d", ""], b"a\0\xff\n"),
            (["-z", "-f1", "-d:"], b"\xff:x\0a:z"),
            (["-b2-", "--complement"], b"\xff\xfe\n"), (["-f1", "-s"], b"\xff"),
            (["-f0"], b""), (["-b3-1"], b""), (["-c", "1 3"], b"abc"),
        ],
        "fold": [
            (["-w1"], "é水\n".encode()), (["-b", "-w1"], "é水\n".encode()),
            (["-w2"], b"a\t\xff\n"), (["-w2"], b"ab\bcd\n"),
            (["-w2"], b"a\r\x80\xffx"), (["-s", "-w3"], b"a \xffxx b"),
            (["-w2"], b"\0\xff\x80"), (["-w0"], b"a"),
        ],
        "fmt": [
            (["-s"], b"a\xff\nb c\n"), (["-w8"], b"a \xff b c \x80 d\n"),
            (["-u"], b"A.    B   \xff\n"), (["-c"], b" x y\n  z \xff\n"),
            (["-t"], b"one\n two\n three\n"), (["-p", ">"], b"> a\n> \xff\n"),
            (["-w4"], "é 水 x\n".encode()), (["-w0"], b"a"),
        ],
        "nl": [
            (["-ba", "-nrz", "-w2"], b"\xff\n\nx"), (["-bn"], b"\xff\n"),
            (["-bp."], b"\xff\n"), (["-ba", "-l2"], b"\n\n\n\xff\n"),
            (["-s\\"], b"\xff\n"), (["-ba", "-v-1"], b"a\nb\n"),
            (["-ha"], b"\\:\\:\\:\nhead\n\\:\\:\nbody\n"), (["-w0"], b"a\n"),
        ],
        "pr": [
            (["-t", "-c"], b"\x7f\x80\xff\n"), (["-t", "-v"], b"\x80\xff\n"),
            (["-t", "-W2"], b"\xffab\n"), (["-t", "-e4"], b"a\t\xff\n"),
            (["-t", "-n"], b"\xff\n\n"), (["-t", "-2", "-a", "-S|"], b"a\n\xff\nc\n"),
            (["-T"], b"x\f\xff\n"), (["-t", "-l0"], b""),
        ],
        "tac": [
            (["-s:"], b"a:\xff:b:"), (["-b", "-s:"], b":a:\x80:b"),
            (["-s", ""], b"a\0\xff\0b"), (["-s", "\\"], b"a\\\xff\\b"),
            (["-r", "-s", "a*"], b"aa\x80aaa\xff"), (["-s", "aa"], b"aaaaa\xff"),
            (["-b"], b"x\n\xff"), (["-r", "-s", "["], b"x"),
        ],
        "ptx": [
            (["-G"], b"a"), (["-G"], b"\xff"), (["-O"], b"a\xff"),
            (["-T"], b"a\xff"), (["-f"], b"A b"), (["-A"], b"a"),
            (["-W", "."], b"\xff"), (["-w", "20"], b"one two three\n"),
            (["-g0"], b"a"),
        ],
        "tsort": [
            ([], b"\x80 \xff"), ([], b"\xff \xfe\n\xfe \xff\n"), ([], b"a \xff\n\xff a"),
            ([], b"a b b c c a"), ([], b"a a"), ([], b"a b a c"), ([], b"a"),
            ([], b"a\x0bb"), ([], b"a\rb"), ([], "a\u00a0b".encode()),
            ([], b"\xff \xff"), ([], b"a b a b"),
        ],
        "col": [
            (["-b"], b"a\xff\bX\n"), (["-x"], b"a\t\x80\n"),
            (["-p"], b"a\x01b\n"), (["-f"], b"a\x1b9\xff\n"),
            ([], b"a\bX\n"), ([], b"a\x1b7b\n"), ([], b"a\rB\n"),
            (["-l0"], b"a"), (["-x", "-h"], b"a"),
        ],
        "column": [
            (["-t"], b"a \xff\nbb x\n"), (["-t", "-s:"], b"a::\xff\nb:c:d\n"),
            (["-t", "-s", "\\"], b"a\\b\n"), (["-x", "-c10"], b"a\nb\nc\n"),
            (["-t", "-N", "a,b"], b"one two\n"), (["-t", "-L"], b"a\n\nb\n"),
            (["-t", "-o|"], b"a b\nc d\n"), (["-t", "-R2"], b"a 10\nb 1\n"),
            (["-c0"], b"a\n"), (["-t", "-x"], b""),
        ],
        "rev": [
            (["-0"], b"a\nb\0c\xff\0"), (["-0"], b"ab\0cd"),
            ([], "é水\n🦊".encode()), ([], b"a\0b\n"), ([], b"a\nb\xff"),
            ([], b"\xff\nb\n"), (["-"], b"a\n"), (["--zero"], b"a\nb\0"),
        ],
    }
    for app, rows in matrix.items():
        for n, (args, data) in enumerate(rows):
            yield case(app, f"opt-{n:02}", args, data, locale="C.UTF-8")

    for app in ("join", "comm"):
        for n, (left, right) in enumerate([
            (b"\xff", b"\x80"), (b"a \xff", b"a"), (b"k", b"k \x80"),
            (b"a\nb\n", b"b\nc\n"), (b"a\na\n", b"a\na\n"),
            (b"", b"z\n"), (b"\xff\nx\n", b"a\n"), (b"\0x", b"\0y"),
        ]):
            yield stream(app, f"pair-{n:02}", left, right=right)
        for n, opts in enumerate([["-z"], ["--check-order"], ["--nocheck-order"]]):
            data = b"z\0\xff\0" if n == 0 else b"z\nb \xff\n"
            yield stream(app, f"check-{n}", data, right=b"z\n", args=opts)
        yield case(app, "path-right", ["l", r"d\r"], files={"l": b"k a", r"d\r": b"k b"})
        yield case(app, "path-both", [r"d\l", r"d\r"], files={r"d\l": b"k a", r"d\r": b"k \xff"})
    for n, opts in enumerate([["-1"], ["-2"], ["-3"], ["-12"], ["--total"],
                              ["--output-delimiter=\\"], ["-123", "--total"]]):
        yield stream("comm", f"opt-{n:02}", b"a\nk\n\xff\n", args=opts, right=b"b\nk\n\xff\n")
    for n, (opts, left, right) in enumerate([
        (["-t:"], b"x:\xff\n", b"x:y\n"), (["-a1"], b"\xff", b""),
        (["-i"], b"A \xff", b"a"), (["-o", "1.2"], b"a \xff", b"a"),
        (["-v2"], b"", b"\x80"), (["-j2"], b"\xff x", b"a x"),
        (["-z"], b"a \xff\0", b"a\0"), (["--header"], b"A B\nx y\n", b"C D\nx z\n"),
        (["-t", "\\"], b"a\\\xff", b"a\\q"), (["-t", ""], b"a\n", b"a\n"),
    ]):
        yield stream("join", f"opt-{n:02}", left, args=opts, right=right)

    # Locale controls, distinct non-UTF-8 identifiers and a version control.
    for app in ("col", "column", "rev"):
        for tag, data in (("lead", b"\xc2"), ("two", b"\xc3\xa9"), ("single", b"\xff")):
            yield case(app, tag + "-utf", data=data, locale="C.UTF-8")
    yield case("nl", "regex-C", ["-bp."], b"\xff\n")
    yield stream("join", "nul-lf", b"a\n", right=b"a", args=["-z"])
    yield stream("join", "nul-clean", b"a\0", right=b"a\0", args=["-z"])
    yield stream("join", "same-valid", "é".encode(), right="é".encode())
    yield stream("join", "different-valid", b"a", right=b"b")
    yield case("tsort", "cycle-control", data=b"a b b a")
    yield case("tsort", "byte-cycle", data=b"\x80 \xff \xff \x80")
    yield case("tsort", "byte-chain", data=b"\x80 b b \xff")
    yield case("tsort", "chain-control", data=b"a b b c")
    for app in ("join", "comm"):
        for tag, path in [("plain", "f"), ("slash", "\\"), ("middle", r"d\no"),
                          ("start", r"\f")]:
            yield case(app, "one-" + tag, [path])
