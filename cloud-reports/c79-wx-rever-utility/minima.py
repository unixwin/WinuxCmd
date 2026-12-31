"""Reduced witnesses with the full-size input IDs each one explains."""
from cases import Case


def groups():
    out = []

    def add(app, label, originals, *args, **kw):
        case = Case(f"{app}.{label}", app, args, **kw)
        out.append((case, [f"{app}.{s}" for s in originals.split()]))

    raw = b"\xff"
    other = b"\x80"
    add("date", "invalid", "parse20", "-d", raw)
    add("date", "format", "fmt14", b"+\xff")
    add("date", "stdin", "batch2 batch3", "-f", "-", data=raw)
    add("date", "valid-line", "mixed", "-f", "-", data=b"@0\n\xff")
    add("date", "file", "raw-file", "-f", "f", files={"f": b"@0\n\xff"})
    add("seq", "separator", "range13", "-s", raw, "2")
    add("seq", "percent", "range16", "-f", "%%%g", "1")
    add("expr", "bracket", "eval31", "", ":", "[")
    add("expr", "length", "eval32", "length", "é")
    add("expr", "substr", "eval33", "substr", "é", "1", "1")
    add("expr", "literal", "eval34", raw)
    add("expr", "index", "eval36", "index", raw, other)
    add("expr", "equal", "eval37", other, "=", raw)
    add("factor", "operand", "arg17", raw)
    add("factor", "cr", "stdin3", data=b"\r")
    add("factor", "nul", "stdin4", data=b"1\0")
    add("factor", "token", "stdin6 stdin7 stdin8", data=raw)
    add("factor", "vt", "stdin9", data=b"\v")
    add("sleep", "invalid", "duration19", raw)
    add("yes", "pipe", " ".join(f"stream{i:02}" for i in (*range(8), 10, 11)))
    add("yes", "byte", "stream12 stream13", raw)
    add("echo", "byte", "arg21 arg22 arg23", raw)
    add("printf", "octal", "fmt11 integer03", "%d", "08")
    add("printf", "unicode", "fmt24", r"\u00e9")
    add("printf", "string", "fmt25 fmt29", "%s", raw)
    add("printf", "char", "fmt26", "%c", raw)
    add("printf", "escape", "fmt27", "%b", other)
    add("printf", "format", "fmt28", raw)
    add("printf", "empty", "integer02", "%u", "")
    add("printenv", "value", "raw range", "X", env={b"X": raw})
    add("printenv", "key-alias", "collision", raw, env={other: b"a", raw: b"b"})
    add("env", "assign", "raw", "-i", b"X=\xff")
    add("env", "value", "range inherited", env={b"X": raw})
    add("basename", "byte", "path26 path28 path29", raw)
    add("dirname", "byte", "path27", b"\xff/x")
    add("pathchk", "wild", "name08", "*")
    add("pathchk", "device", "name09", "CON")
    add("pathchk", "escape", "name13", "-p", "\\")
    add("pathchk", "unicode", "name25", "-p", "é")
    add("pathchk", "byte", "name26", "-p", raw)
    add("pathchk", "length", "name29", "x" * 256)

    # Keep the option or filesystem condition that triggers each walk.
    f = {"f": b""}
    add("namei", "root", "walk00", "/")
    add("namei", "relative", "walk01", ".")
    add("namei", "file", "walk02 walk05 walk06", "f", files=f)
    add("namei", "missing", "walk03 walk16", "x")
    add("namei", "enotdir", "walk04", "f/x", files=f)
    add("namei", "mode", "walk07", "-m", "f", files=f)
    add("namei", "vertical", "walk08", "-v", "f", files=f)
    add("namei", "long", "walk09", "-l", "f", files=f)
    add("namei", "owner", "walk10", "-o", "f", files=f)
    add("namei", "mount", "walk11", "-x", "/")
    add("namei", "split", "walk12", "a\\b", files={"a\\b": b""})
    add("namei", "link", "regular-link", "s", files=f, links={"s": "f"})
    add("namei", "back-link", "walk13", "s", files={"a\\b": b""}, links={"s": "a\\b"})
    add("namei", "nosym", "walk14", "-n", "s", files={"a\\b": b""}, links={"s": "a\\b"})
    add("namei", "broken", "plain-broken", "s", links={"s": "x"})
    add("namei", "back-broken", "walk15", "s", links={"s": "a\\b"})
    add("namei", "usage", "walk17")
    add("namei", "private", "permissions", "-m", "f", files=f, pre_mode=0o600)
    add("namei", "broken-n", "no-follow", "-n", "s", links={"s": "x"})
    add("namei", "split-missing", "back-dir", "d\\f", files={"d/f": b""})
    add("namei", "split-existing", "back-leaf", "d\\f", files={"d/x": b"", "d\\f": b""})

    add("uniq", "quote", "file02", "\\")
    add("sort", "end", "order16", "-k1,")
    add("sort", "owner-write", "new-plain-777 new-slash-777 new-nested-777 mask200",
        "-s", "-o", "o", mask=0o200, data=b"\n")
    for app in ("head", "tail", "uniq", "sort"):
        flags = ("-s",) if app == "sort" else ()
        add(app, "read", "raw-path", *flags, raw, files={raw: b"x"})
        add(app, "alias", "collision", *flags, raw, files={raw: b"", "\ufffd": b"x"})
    for app, args in (("uniq", ("-",)), ("sort", ("-s", "-o"))):
        add(app, "create", "raw-new", *args, raw)
        add(app, "truncate", "raw-collision", *args, raw, files={"\ufffd": b"x"})
    add("sort", "list", "raw-list", "-s", "--files0-from=-", data=b"\xff\0",
        files={raw: b"", "\ufffd": b"x"})
    add("sort", "separator", "raw-sep", "-s", "-t", raw, "-k1", data=b"\n")
    return out


def minima():
    return [case for case, _ in groups()]
