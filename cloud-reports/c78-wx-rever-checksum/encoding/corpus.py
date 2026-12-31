"""Deterministic byte fixtures. Each yielded Probe is one independent comparison."""

import base64
from dataclasses import dataclass, field
import hashlib
import os

DIGESTS = ("md5sum", "sha1sum", "sha224sum", "sha256sum", "sha384sum", "sha512sum", "b2sum")
GNU = DIGESTS + ("cksum", "sum", "base32", "base64", "basenc", "od")
EXTRA = ("hexdump", "xxd")
HIGH = bytes(range(128, 256))
ALL = bytes(range(256))
BS = "d\\f"
BAD = os.fsdecode(b"\xff")
REPLACEMENT = "\ufffd"


@dataclass
class Probe:
    app: str
    label: str
    args: tuple = ()
    stdin: bytes = b""
    files: dict = field(default_factory=dict)
    mask: int = 0o022
    modes: dict = field(default_factory=dict)

    @property
    def id(self):
        return self.app + "/" + self.label


def common(app):
    opts = ("--base64",) if app == "basenc" else ()
    samples = {
        "empty": b"", "ascii": b"abc", "nul": b"\0", "80": b"\x80",
        "ff": b"\xff", "feff": b"\xfe\xff", "crlf": b"\r\n\x1a\xff\r\n",
        "utf8": "é書🦊".encode(), "truncated": b"\xf0\x9f\x90",
        "mixed": b"A\x80\n\x00\xff\t\xc0\xaf\rZ", "high": HIGH,
        "all": ALL, "descending": ALL[::-1], "repeat": b"\xff" * 64 + b"\x80",
    }
    for n in range(0x81, 0xff):
        samples[f"{n:02x}"] = bytes([n])
    for label, data in samples.items():
        yield Probe(app, "pipe-" + label, opts, data)
    for length in (15, 16, 17, 55, 56, 63, 64, 65, 111, 112, 127, 129, 4097):
        data = (HIGH * (length // 128 + 1))[:length-1] + b"\xff"
        yield Probe(app, f"boundary-{length}", opts, data)
    yield Probe(app, "dash", opts + ("-",), HIGH)
    for label, name in (("high", "f"), ("backslash", BS), ("trailing", "t\\"),
                        ("nested", "d/f"), ("space", "a b"), ("unicode", "é")):
        yield Probe(app, "file-" + label, opts + (name,), files={name: HIGH})
    # The nested spelling denotes a different file. A separator rewrite changes the result.
    yield Probe(app, "collision", opts + (BS,), files={BS: HIGH, "d/f": b"wrong"})
    yield Probe(app, "missing", opts + ("missing",))
    yield Probe(app, "missing-bs", opts + (BS,), files={"d/f": b"wrong"})


def manifest(app, raw_name, data, *, tagged=False, escape=True):
    algo = "md5" if app == "cksum" else "blake2b" if app == "b2sum" else app[:-3]
    digest = hashlib.new(algo, data).hexdigest().encode()
    tag = b"BLAKE2b" if algo == "blake2b" else algo.upper().encode()
    name = raw_name
    if escape:
        name = name.replace(b"\\", b"\\\\").replace(b"\r", b"\\r").replace(b"\n", b"\\n")
    prefix = b"\\" if name != raw_name else b""
    record = tag + b" (" + name + b") = " + digest if tagged else digest + b"  " + name
    return prefix + record + b"\n"


def checks(app):
    tag = app == "cksum"
    opts = ("-a", "md5") if tag else ()
    for label, args in (("binary", ("-b",)), ("text", ("-t",)), ("zero", ("-z",)),
                        ("tag", ("--tag",)), ("tag-zero", ("--tag", "-z"))):
        if tag and label in ("binary", "text"):
            continue
        yield Probe(app, "emit-" + label, opts + args + (BS,), files={BS: ALL})
    for label, name in (("bs", BS), ("cr", "x\ry"), ("lf", "x\ny")):
        yield Probe(app, "emit-" + label, opts + (name,), files={name: b"\xff"})
    good = manifest(app, b"f", HIGH, tagged=tag)
    escaped = manifest(app, os.fsencode(BS), HIGH, tagged=tag)
    raw = manifest(app, os.fsencode(BS), HIGH, tagged=tag, escape=False)
    for label, line, files in (
        ("ok", good, {"f": HIGH}), ("crlf", good[:-1] + b"\r\n", {"f": HIGH}),
        ("mismatch", good, {"f": ALL}), ("missing", good, {}),
        ("escaped", escaped, {BS: HIGH}), ("literal", raw, {BS: HIGH}),
        ("tagged-bs", manifest(app, b"a\\b", ALL, tagged=True), {"a\\b": ALL}),
        ("invalid", HIGH + b"\n", {}), ("comment", b"#" + HIGH + b"\n" + good, {"f": HIGH}),
        ("nonutf8", manifest(app, b"\xff", HIGH, tagged=tag), {BAD: HIGH}),
        ("alias", manifest(app, b"\xff", HIGH, tagged=tag), {BAD: b"wrong", REPLACEMENT: HIGH}),
    ):
        yield Probe(app, "check-" + label, ("-c",), line, files)
    alias_line = manifest(app, b"\xff", HIGH, tagged=tag)
    yield Probe(app, "check-alias-status", ("-c", "--status"), alias_line,
                {BAD: b"wrong", REPLACEMENT: HIGH})
    valid_line = manifest(app, REPLACEMENT.encode(), HIGH, tagged=tag)
    yield Probe(app, "check-utf8-control", ("-c",), valid_line, {BAD: b"wrong", REPLACEMENT: HIGH})
    yield Probe(app, "list-bs", ("-c", BS), files={BS: good, "f": HIGH})
    yield Probe(app, "check-status", ("-c", "--status"), good, {"f": b"\xff"})
    yield Probe(app, "check-quiet", ("-c", "--quiet"), good, {"f": HIGH})
    yield Probe(app, "check-strict", ("-c", "--strict", "-w"), b"?\n" + good, {"f": HIGH})
    yield Probe(app, "sequence", opts + ("a", "-", "b"), HIGH, {"a": b"\xff", "b": ALL})
    yield Probe(app, "large", opts, ALL * 256 + b"\x80\xff")


def sums():
    for app in DIGESTS + ("cksum",):
        yield from checks(app)
    for size in (0, 7, 8, 128, 256, 512, 520):
        yield Probe("b2sum", f"bits-{size}", ("-l", str(size)), HIGH)
    algos = ("sysv", "bsd", "crc", "crc32b", "md5", "sha1", "sha224",
             "sha256", "sha384", "sha512", "blake2b", "sm3")
    for algo in algos:
        for label, opt in (("default", ()), ("raw", ("--raw",)), ("base64", ("--base64",))):
            yield Probe("cksum", algo + "-" + label, ("-a", algo) + opt, HIGH)
    yield Probe("cksum", "untagged", ("-a", "md5", "--untagged", BS), files={BS: HIGH})
    for opt in ("-r", "-s"):
        for n in (511, 512, 513, 1023, 1024, 1025, 65537):
            yield Probe("sum", f"{opt[1]}-{n}", (opt,), (ALL * 257)[:n])
        yield Probe("sum", opt[1] + "-files", (opt, "f", BS), files={"f": HIGH, BS: ALL})


def encodings():
    for app, codec, badbits in (("base32", base64.b32encode, b"AB======"),
                                ("base64", base64.b64encode, b"AB==")):
        for n in (0, 1, 2, 3, 4, 5, 7, 75, 76, 77):
            yield Probe(app, f"wrap-{n}", ("-w", str(n)), HIGH)
        encoded = codec(HIGH)
        for label, data in (
            ("all", codec(ALL)), ("high", encoded), ("ff", codec(b"\xff")),
            ("newline", encoded[:3] + b"\n" + encoded[3:]), ("nonzero-bits", badbits),
            ("unpadded", codec(b"\xff").rstrip(b"=")), ("short", b"A"),
            ("high-prefix", HIGH + encoded), ("high-suffix", encoded + HIGH),
            ("interior", encoded[:5] + b"\xff" + encoded[5:]), ("nul", encoded[:3] + b"\0"),
        ):
            yield Probe(app, "decode-" + label, ("-d",), data)
        yield Probe(app, "ignore", ("-di",), encoded[:3] + HIGH + encoded[3:])
        yield Probe(app, "decode-bs", ("-d", BS), files={BS: encoded})
        yield Probe(app, "large", ("-w0",), ALL * 256 + b"\xff")
    for codec, data in (
        ("base64", base64.b64encode(HIGH)), ("base64url", base64.urlsafe_b64encode(HIGH)),
        ("base32", base64.b32encode(HIGH)), ("base32hex", base64.b32hexencode(HIGH)),
        ("base16", base64.b16encode(HIGH)),
        ("base2msbf", b"".join(f"{x:08b}".encode() for x in HIGH)),
        ("base2lsbf", b"".join(f"{x:08b}"[::-1].encode() for x in HIGH)),
        ("z85", b"HelloWorld"),
    ):
        mode = ("--" + codec,)
        yield Probe("basenc", codec + "-encode", mode + ("-w0",), ALL)
        yield Probe("basenc", codec + "-decode", mode + ("-d",), data)
        yield Probe("basenc", codec + "-ignore", mode + ("-di",), data[:1] + HIGH + data[1:])
        yield Probe("basenc", codec + "-path", mode + ("-w5", BS), files={BS: HIGH})
    yield Probe("basenc", "lower", ("--base16", "-d"), b"ff80")
    yield Probe("basenc", "z85-short", ("--z85",), b"\xff")


def dumps():
    for kind in ("a", "c", "x1", "x2", "x4", "x8", "o1", "u1", "d1", "d2", "d4", "d8", "x1z"):
        yield Probe("od", "type-" + kind, ("-An", "-v", "-t", kind), HIGH + b"\xff")
    for label, args in (("be", ("--endian=big", "-tx2")), ("le", ("--endian=little", "-tx4")),
                        ("width", ("-Ax", "-w3", "-tx1")), ("skip", ("-j7", "-N17", "-c")),
                        ("ascii", ("-S3",)), ("multi", ("-tx1", "-tc"))):
        yield Probe("od", label, args, b"\xffABC\0" + HIGH)
    for opt in ("-C", "-b", "-c", "-d", "-o", "-x", "-v"):
        yield Probe("hexdump", "format" + opt, (opt,), HIGH + b"\xff")
    yield Probe("hexdump", "count", ("-C", "-s3", "-n17"), HIGH)
    yield Probe("hexdump", "count-file", ("-C", "-s3", "-n17", "f"), files={"f": HIGH})
    yield Probe("hexdump", "custom", ("-e", '1/1 "%02x "'), HIGH)
    for opt in ("-p", "-b", "-u", "-a", "-d", "-i", "-g1", "-c7", "-l17", "-s3"):
        yield Probe("xxd", "format" + opt, (opt,), HIGH + b"\xff")
    yield Probe("xxd", "include-bs", ("-i", BS), files={BS: HIGH})
    yield Probe("xxd", "plain-reverse", ("-r", "-p"), ALL.hex().encode())
    yield Probe("xxd", "reverse", ("-r",), b"00000000: 80ff 00fe  ....\n")
    yield Probe("xxd", "reverse-junk", ("-r", "-p"), b"80" + HIGH + b"ff\n")
    # Only xxd has an output file operand. Do not substitute shell redirection.
    for mode, args, data in (("dump", ("-p",), ALL), ("reverse", ("-r", "-p"), HIGH.hex().encode())):
        for path, target in (("plain", "out"), ("bs", "d\\out")):
            for mask in (0o000, 0o002, 0o022, 0o027, 0o077, 0o277, 0o777):
                yield Probe("xxd", f"create-{mode}-{path}-{mask:03o}", args + ("-", target),
                            data, {"d/keep": b"guard"}, mask)
            for perm in (0o600, 0o640, 0o755):
                yield Probe("xxd", f"reuse-{mode}-{path}-{perm:03o}", args + ("-", target),
                            data, {target: b"old", "d/keep": b"guard"}, 0o077, {target: perm})


def battery():
    for app in GNU + EXTRA:
        yield from common(app)
    yield from sums()
    yield from encodings()
    yield from dumps()
