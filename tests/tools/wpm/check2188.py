from pathlib import Path
from tempfile import TemporaryDirectory
from mingw2188 import accepted, DLL

with TemporaryDirectory() as tmp:
    root = Path(tmp).resolve() / 'sample root'
    private, entry, git = [root / x / DLL for x in ('opt/mingw/bin', 'bin', 'Git/mingw64/bin')]
    for path in private, entry, git:
        path.parent.mkdir(parents=True)
        path.write_bytes(b'fixture')
    for label, rc, path, expected in [
            ('private', 0, private, True), ('entry copy', 0, entry, True),
            ('Git same bytes', 0, git, False), ('loader failure', 0xc0000135, private, False),
            ('no module', 0, None, False), ('relative', 0, DLL, False)]:
        got = accepted(rc, ['thread', str(path)] if path else ['thread'], root)
        assert got == expected, label
        print(label, got)
    entry.write_bytes(b'different')
    assert not accepted(0, ['thread', str(entry)], root)
    print('wrong entry bytes', False)
