"""Deterministic inputs. Strings are UTF-8, bytes are passed verbatim."""
from dataclasses import dataclass, field

HIGH = bytes(range(128, 256))
BASE_ENV = {b"LC_ALL": b"C", b"TZ": b"UTC0", b"PATH": b"/usr/bin:/bin"}
SLASH = "a\\b"


@dataclass
class Case:
    id: str
    app: str
    args: tuple = ()
    data: bytes = b""
    files: dict = field(default_factory=dict)
    links: dict = field(default_factory=dict)
    env: dict = field(default_factory=dict)
    mask: int = 0o022
    pre_mode: int = 0o644


def cases():
    rows = []

    def add(app, label, *args, **kw):
        rows.append(Case(f"{app}.{label}", app, args, **kw))

    def table(app, group, args, prefix=(), **kw):
        for n, argv in enumerate(args):
            add(app, f"{group}{n:02}", *prefix, *argv, **kw)

    # Absolute dates only. Neither wall-clock progression nor local DST is an oracle.
    for n, date in enumerate([
        "@0", "@-1", "@0.5", "@-0.5", "@1234567890.123456789", "@2147483648",
        "1969-12-31 23:59:59 UTC", "2000-02-29", "1900-02-29", "2024-02-29",
        "2020-02-29 +1 year", "2020-01-31 +1 month", "2020-03-01 -1 day",
        "2001-09-09T01:46:40Z", "1970-01-01 00:00:00 +0130",
        "Thu, 01 Jan 1970 00:00:00 GMT", "2 Jan 2020", "Jan 2 2020",
        "2024-12-31 23:59:59", "not-a-date", b"\xff",
    ]):
        add("date", f"parse{n:02}", "-u", "-d", date, "+%F %T.%N %s %z")
    for n, fmt in enumerate([
        "%s", "%c", "%G-%V-%u", "%D %j %U %W %w", "%3N %6N %9N", "%:z %::z %:::z",
        "%Y %C %y %m %d %e", "%A %a %B %b %p %P", "%n%t%%", "%R %T %r %X",
        "%_5d %05e %-H", "%q %Q", "%Z %z", r"a\b", b"\xff",
    ]):
        add("date", f"fmt{n:02}", "-d", "@1609459200", b"+" + (fmt if isinstance(fmt, bytes) else fmt.encode()))
    table("date", "style", [
        ("-R",), ("-I",), ("-Iseconds",), ("--iso-8601=ns",), ("--rfc-3339=date",),
        ("--rfc-3339=seconds",), ("--rfc-3339=ns",),
    ], prefix=("-u", "-d", "@0"))
    for n, data in enumerate([b"@0\n@1\n", b"@0\nbad\n@1", HIGH + b"\n", b"\xff"]):
        add("date", f"batch{n}", "-f", "-", "+%s", data=data)
    add("date", "ref", "-r", SLASH, "+%s", files={SLASH: b""})

    table("seq", "range", [
        ("4",), ("0",), ("-1",), ("3", "1"), ("3", "-1", "1"), ("-3", "0"),
        ("-1", ".5", "1"), (".1", ".1", ".3"), ("1.00", ".2", "1.6"),
        ("-w", "8", "12"), ("-w", "-2", "2"), ("-s", "", "3"), ("-s", r"\n", "3"),
        ("-s", b"\xff", "2"), ("-f", "%02g", "3"), ("-f", "[%.2f]", "3"),
        ("-f", "%%%.0f", "3"), ("-f", "%d", "2"), ("-f", "%g%g", "1"),
        ("1", "0", "4"), ("x",), (), ("1", "2", "3", "4"), ("--", "-2", "1"),
        ("1e1", "12"), ("0x2", "4"), ("99999999999999999998", "100000000000000000001"),
        ("--separator=:", "1", "2"), ("--equal-width", "09", "11"),
    ])
    table("expr", "eval", [
        (), ("0",), ("00",), ("",), ("-1",), ("+", "length"), ("1", "+", "2"),
        ("9", "-", "10"), ("-3", "*", "2"), ("7", "/", "-2"), ("-7", "%", "2"),
        ("1", "/", "0"), ("x", "+", "1"), ("1", "+"), ("1", "+", "2", "*", "3"),
        ("(", "1", "+", "2", ")", "*", "3"), ("1", "|", "1", "/", "0"),
        ("0", "&", "1", "/", "0"), ("1", "&", "2"), ("0001", "=", "1"),
        ("a", "<", "b"), ("-10", "<", "-2"), ("9" * 40, "+", "1"),
        ("index", "abc", "bc"), ("substr", "abc", "2", "2"), ("length", "xyz"),
        ("ab", ":", "a."), ("ab", ":", r"a\(.\)"), ("match", "ab", "b"),
        ("abc", ":", "[a-z]*"), ("abc", ":", "^a"), ("ab", ":", "["),
        ("length", "é"), ("substr", "é", "1", "1"), (b"\xff",), ("length", b"\x80"),
        ("index", b"a\xff", b"\x80"), (b"\x80", "=", b"\xff"),
    ])
    table("factor", "arg", [
        ("0",), ("1",), ("2",), ("3", "4", "5", "6"), ("360",), ("00012",),
        ("+8",), ("--", "-1"), ("-1",), ("abc",), ("11", "x", "32"),
        ("65537",), ("4294967296",), ("18446744073709551616",), ("1234567890",),
        ("--exponents", "64"), ("-h", "12"), (b"\xff",),
    ])
    for n, data in enumerate([b"", b"0 1 2 3", b"12\t18\n25\n", b"6\r\n8", b"12\0003",
                              b"-2\n+4\n", b"2 \xff 3\n", HIGH, b"\xff", b"1\v2\f3"]):
        add("factor", f"stdin{n}", data=data)
    table("sleep", "duration", [
        ("0",), ("0s",), ("0m",), ("0h",), ("0d",), (".001",), ("1e-3",),
        ("0", "0.0", "0s"), ("+0",), ("-0",), ("--", "-1"), ("-1",), ("0x0",),
        ("0ms",), ("1x",), ("x",), (), ("0", "bad"), ("nan",), (b"\xff",),
    ])
    for app in ("true", "false"):
        table(app, "status", [
            (), ("",), ("-",), ("--",), ("bad",), ("-x",), ("--help", "x"),
            ("x", "--version"), ("--help", "--version"), (b"\xff",), (SLASH,),
        ])
    table("yes", "stream", [
        (), ("",), ("a",), ("x", "y"), ("a\nb",), ("--", "-n"), ("--", "--help"),
        ("--",), ("-n",), ("--bad",), ("é",), (SLASH,), (b"\xff",), (HIGH,),
    ])
    table("echo", "arg", [
        (), ("",), ("a", "b"), ("-n",), ("-nn", "x"), ("-eE", r"\t"), ("-Ee", r"\t"),
        ("--", "-n"), ("-ne", r"\0x"), ("-e", r"a\cb", "c"), ("-e", r"\a\b\e\f\n\r\t\v\\"),
        ("-e", r"\x80\xff"), ("-e", r"\0200\0377"), ("-e", r"\0777"), ("-e", r"\x"),
        ("-e", r"\u1234"), ("-e", r"\1"), ("-e", "\\"), ("-E", SLASH), ("-x", "z"),
        ("é",), (b"\xff",), ("-n", HIGH), ("-e", b"\x80\\n"),
    ])
    table("printf", "fmt", [
        ("",), ("%%",), ("%s",), ("%s", "x", "y"), ("%s:%d\n", "A", "12", "B"),
        ("%05d", "-12"), ("%+d", "42"), ("%#x", "255"), ("%o", "010"), ("%u", "-1"),
        ("%d", "'A"), ("%d", "08"), ("%.3f", "1.25"), ("%g", "1e5"),
        ("%*.*s", "4", "2", "abc"), ("%c", "abc"), ("%q", "a b"), ("%q", SLASH),
        ("%b", r"\n\t\\\0"), ("%b", r"\x80\xff"), ("%b", r"\0200\0377"),
        (r"\200\377",), (r"\x80\xff",), ("%b", r"a\cb", "later"), (r"\u00e9",),
        ("%s", b"\xff"), ("%c", b"\xff"), ("%b", b"\x80"), (b"\xff",),
        ("%s", HIGH), ("%.1s", "é"), ("%c", "é"), ("--", "-x"), ("%Z", "x"),
        ("a", "extra"), ("%",), (),
    ])
    e = {b"A": b"1", b"B": b"", b"C": b"a\nb", b"P": b"a\\b", b"-0": b"zero"}
    table("printenv", "names", [
        (), ("-0",), ("A",), ("a",), ("B",), ("C",), ("P",), ("A", "B", "A"),
        ("missing",), ("missing", "A"), ("A", "missing", "B"), ("-0", "A", "C"),
        ("--null", "B"), ("--", "-0"), ("A", "-0"), ("A=1",), ("--bad",),
    ], env=e)
    add("printenv", "raw", "X", env={b"X": b"\xff"})
    add("printenv", "range", "-0", "X", env={b"X": HIGH})
    add("printenv", "key", b"\xff", env={b"\xff": b"v"})
    table("env", "block", [
        (), ("-i",), ("-",), ("-i", "X="), ("-i", "A=1", "B=2", "A=3"),
        ("-0", "-i", "A=1", "X=a\nb"), ("-i", "x=a=b"), ("-i", "=a"),
        ("-u", "A"), ("-u", "B", "-u", "A"), ("-u", "no"), ("-u", ""),
        ("-u", "x=y"), ("-i", "-u", "x=y"), ("-i", r"X=a\b"), ("-i", "a=1", "A=2"),
        ("-S", "-i A=1 B='x y'"), ("-S", r"-i A=a\_B=2"), ("-S", "-i X=" + "$" + "{A}"),
        ("-i", "X=é"), ("-C", "."), ("-0", "cmd"), ("--bad",),
    ], env=e)
    add("env", "raw", "-i", b"X=\xff")
    add("env", "range", env={b"X": HIGH})
    add("env", "inherited", env={b"X": b"\xff"})

    paths = [
        "", ".", "..", "/", "//", "///", "a", "a/", "a//", "/a", "//a///",
        "a//b", "a/./b", "a/../b", "a b/c d", "foo.tar.gz", "--", "é/λ",
        "\\", SLASH, r"a\b/c", r"a/b\c", "a\\", r"C:\dir\f.txt", r"\\host\sh\f",
        "a/\nb", b"\xff", b"\xff/x", b"x/\x80", HIGH,
    ]
    for n, name in enumerate(paths):
        for app in ("dirname", "basename"):
            add(app, f"path{n:02}", "--", name)
    table("dirname", "options", [(), ("-z", "a/b", "c"), ("/a", "b/c"), ("--bad",)])
    table("basename", "options", [
        (), ("foo.c", ".c"), ("a/a", "a"), ("abc", "abc"), ("a/", "a"),
        ("-s", ".txt", "a.txt", "b.txt"), ("-az", "a/b", "c"), ("a", "b", "c"),
        ("--suffix=.c", r"dir\a.c"), ("-s", "\\", "x\\"), ("--bad",),
    ])
    table("pathchk", "name", [
        (), ("",), ("ok",), (".",), ("/",), ("no/such",), ("f/x",), ("a b",),
        ("a*b",), ("CON",), (SLASH,), (r"a\-b",), ("-P", r"a\-b"), ("-p", SLASH),
        ("-p", ""), ("-P", ""), ("-P", "--", "-x"), ("-P", "x/-a"), ("-p", "a b"),
        ("-p", "a" * 14), ("-p", "a" * 15), ("-p", "./" * 127 + "a"),
        ("-p", "./" * 128), ("--portability", "a/b"), ("--portability", "x/-"),
        ("-p", "é"), ("-p", b"\xff"), (b"\xff",), ("x" * 255,), ("x" * 256,),
        ("-p", "a?", "b:"), ("-h",),
    ], files={"f": b""})
    table("namei", "walk", [
        ("/",), (".",), ("f",), ("missing",), ("f/x",), ("d/f",), ("d//f",),
        ("-m", "f"), ("-v", "f"), ("-l", "f"), ("-o", "f"), ("-x", "/"),
        (SLASH,), ("s",), ("-n", "s"), ("broken",), ("f", "missing"), (),
    ], files={"f": b"", "d/f": b"", SLASH: b""},
          links={"s": SLASH, "broken": r"bad\target"})

    # Each high byte in isolation. Repetition tests grouping, and the two
    # tied keys are deliberately in reverse byte order.
    for b in HIGH:
        v = bytes([b])
        label = f"byte{b:02x}"
        add("head", label, "-c1", data=v + b"\n")
        add("tail", label, "-c1", data=b"\n" + v)
        add("uniq", label, data=(v + b"\n") * 2)
        add("sort", label, "-s", "-k1,1", data=b"k " + v + b"\nk a\n")

    binary = HIGH + b"\n" + HIGH[::-1] + b"\n\x00\xff"
    lines = b"one\ntwo\nthree\nlast"
    nul = b"a\0b\nc\0\0" + HIGH
    for app in ("head", "tail"):
        for n, count in enumerate(("0", "1", "2", "4", "5", "+0", "+1", "+2", "-0", "-1", "-2", "1K")):
            add(app, f"lines{n:02}", "-n", count, data=lines)
            add(app, f"bytes{n:02}", "-c", count, data=binary)
            add(app, f"nul{n:02}", "-z", "-n", count, data=nul)
        table(app, "option", [
            (), ("-2",), ("-q",), ("-v",), ("--lines=2",), ("--bytes=4",),
            ("-n", "x"), ("-c", "1x"), ("-n",), ("--bad",), ("-", "-"),
        ], data=binary)
        table(app, "file", [
            (SLASH,), ("-v", SLASH), ("-q", "f", SLASH), ("f", SLASH), ("not\\here",),
            ("-n1", "f", "missing"), ("-c-1", "f"), ("-n+2", "f"), ("-z", "f"),
            ("-n0", "missing"), ("d",), ("-v", "-"),
        ], files={"f": binary, SLASH: b"\xff\n", "d/x": b""}, data=b"\x80")
        add(app, "boundary", "-n1", data=b"x" * 8191 + HIGH + b"\nend")

    repeated = b"a\nA\na\na\nb\nc\nc\nc\nx"
    table("uniq", "group", [
        (), ("-c",), ("-i",), ("-d",), ("-D",), ("-u",), ("-ic",), ("-id",),
        ("-cd",), ("-cu",), ("-cD",), ("-du",), ("--all-repeated=prepend",),
        ("--all-repeated=separate",), ("--group",), ("--group=both",),
        ("--group=prepend",), ("--group=append",), ("-c", "--group"), ("-w0",),
        ("-s1",), ("-f1",), ("-1",), ("-f", "x"), ("-w", "-1"), ("--bad",),
    ], data=repeated)
    table("uniq", "compare", [
        ("-f1",), ("-s2",), ("-w1",), ("-i", "-f", "1"), ("-f1", "-s1", "-w1"),
    ], data=b"1 a\n2 a\n2 A\n3\tb\n4  b\n4  z")
    for n, data in enumerate([b"", b"\0", nul, binary, b"\xff\0\xff\0\x80", HIGH + b"\0" + HIGH]):
        add("uniq", f"nul{n}", "-z", "-c", data=data)
    table("uniq", "file", [(SLASH,), ("missing",), (r"bad\file",), ("-", "-")],
          files={SLASH: binary}, data=repeated)

    # Every sort invocation is keyed or stable. Preserve and expose tie order,
    # key inheritance, field spans and numeric vs lexical order.
    words = b"z 2 X\na 2 Y\nb 10 Z\nA 02 A\na 2 Z\nz 1 W\nq\n"
    colon = words.replace(b" ", b":") + b"z::z\na::a\n"
    for n, key in enumerate([
        "1", "1,1", "2", "2,2", "2,2n", "2n", "2n,2", "2,2nr", "2r,2",
        "1f,1", "1,1f", "1b,1", "2b,2", "2,2b", "2.1,2.1", "2.2,2.2", "2.1,2.0",
        "2.1,3.1", "3,2", "4,4", "1,1d", "1,1i", "2,2g", "2,2h", "2,2V", "2,2M",
    ]):
        add("sort", f"key{n:02}", "-s", "-k", key, data=words)
        add("sort", f"sep{n:02}", "--stable", "-t:", "--key=" + key, data=colon)
    table("sort", "order", [
        ("-s",), ("-sr",), ("-k2,2",), ("-k2,2n",), ("-s", "-k2,2n", "-k1,1"),
        ("-s", "-k2,2n", "-k1,1r"), ("-s", "-n", "-k2,2"), ("-sr", "-k2,2n"),
        ("-s", "-k2,2n", "-u"), ("-s", "-f", "-k1,1"), ("-s", "+1", "-2"),
        ("-s", "+1n", "-2"), ("-s", "+0.1", "-1.0"), ("-s", "-b", "-k2.1,2.1"),
        ("-s", "-k0"), ("-s", "-k1.0"), ("-s", "-k1,"), ("-s", "-k1,0"),
        ("-s", "-k1z"), ("-s", "-k"), ("-s", "-k1,1nV"),
    ], data=words)
    add("sort", "zero", "-z", "-s", "-k1,1", data=words.replace(b"\n", b"\0"))
    add("sort", "backsep", "-s", "-t", "\\", "-k2,2n", data=words.replace(b" ", b"\\"))
    add("sort", "high", "-s", "-k1,1", data=binary)
    add("sort", "files", "-s", "-k1,1", SLASH, "f",
        files={SLASH: b"k z\nk c", "f": b"k b\nk a\n"})
    add("sort", "missing", "-s", "-k1,1", r"bad\path")
    add("sort", "months", "-s", "-k2,2M", data=b"z FEB\na feb\nb JAN\nx xxx\n")
    add("sort", "version", "-s", "-k2,2V", data=b"x v01\na v1\nb v10\nc v2\n")

    # Only uniq and keyed sort create named outputs. Probe each mask and
    # each spelling from an absent target and check existing modes separately.
    for app in ("uniq", "sort"):
        for name, target in (("plain", "out"), ("slash", r"out\file"), ("nested", r"d/o\ut")):
            args = ("src", target) if app == "uniq" else ("-s", "-k1,1", "-o", target, "src")
            fixtures = {"src": binary, "d/in": b""}
            for mask in (0o000, 0o002, 0o022, 0o027, 0o077, 0o137, 0o777):
                add(app, f"new-{name}-{mask:03o}", *args, files=fixtures, mask=mask)
            for mode in (0o600, 0o640, 0o755):
                add(app, f"old-{name}-{mode:03o}", *args, files={**fixtures, target: b"old"},
                    pre_mode=mode)
        args = ("-", "s") if app == "uniq" else ("-s", "-k1,1", "-o", "s")
        add(app, "symlink", *args, data=binary, links={"s": SLASH})

    # Isolate the permission bit, then try the same mask on existing outputs.
    ties = b"k z\nk a\nk a\n"
    for app in ("uniq", "sort"):
        args = ("-", "o") if app == "uniq" else ("-s", "-k1,1", "-o", "o")
        for mask in (0o001, 0o004, 0o010, 0o020, 0o040, 0o100, 0o200, 0o400, 0o577):
            add(app, f"mask{mask:03o}", *args, data=ties, mask=mask)
        add(app, "existing", *args, data=ties, mask=0o777, files={"o": b"old"})
        add(app, "readonly", *args, data=ties, mask=0, files={"o": b"old"}, pre_mode=0o444)
        # Literal raw name and its UTF-8 replacement spelling are different paths.
        for label, files in (("new", {}), ("collision", {"\ufffd": b"keep"})):
            add(app, f"raw-{label}", *args[:-1], b"\xff", data=ties, files=files)
    for app in ("head", "tail", "uniq", "sort"):
        args = ("-s", "-k1,1") if app == "sort" else ()
        add(app, "raw-path", *args, b"\xff", files={b"\xff": b"ok\n"})
        add(app, "collision", *args, b"\xff", files={b"\xff": b"a\n", "\ufffd": b"b\n"})
    add("sort", "raw-list", "-s", "-k1,1", "--files0-from=-", data=b"\xff\0",
        files={b"\xff": b"a\n", "\ufffd": b"b\n"})
    add("sort", "raw-sep", "-s", "-t", b"\xff", "-k2,2", data=b"a\xffz\nb\xffa\n")
    add("date", "raw-file", "-f", SLASH, "+%s", files={SLASH: b"@0\n\xff\n@1\n"})
    add("date", "mixed", "-f", "-", "+%s", data=b"@0\n\xff\n@1\n")
    add("printenv", "collision", b"\xff", env={b"\x80": b"a", b"\xff": b"b"})
    add("namei", "permissions", "-m", "f", pre_mode=0o600, files={"f": b""})
    add("namei", "regular-link", "s", files={"f": b""}, links={"s": "f"})
    add("namei", "plain-broken", "s", links={"s": "x"})
    add("namei", "no-follow", "-n", "s", links={"s": "x"})
    add("namei", "back-dir", r"d\f", files={"d/f": b""})
    add("namei", "back-leaf", r"d\f", files={r"d\f": b"", "d/x": b""})
    table("printf", "integer", [("%d", "0b101"), ("%i", "0B1"), ("%u", ""), ("%d", "09")])
    table("env", "argv0", [("-a", "arg"), ("--argv0=arg",)])
    return rows
