"""Embed file's compiled, little-endian magic database in the command library."""
from pathlib import Path
import sys
import zlib


def embed(database, output):
    data = database.read_bytes()
    if data[:4] != bytes.fromhex("1c041ef1"):
        raise ValueError("Expected a little-endian magic.mgc")
    packed = zlib.compress(data, 9)
    with output.open("w", encoding="ascii") as dest:
        dest.write(f"const unsigned long winux_magic_size = {len(data)};\n")
        dest.write(f"const unsigned long winux_magic_packed_size = {len(packed)};\n")
        dest.write("const unsigned char winux_magic_data[] = {\n")
        for start in range(0, len(packed), 32):
            dest.write(",".join(map(str, packed[start:start + 32])) + ",\n")
        dest.write("};\n")


if __name__ == "__main__":
    embed(Path(sys.argv[1]), Path(sys.argv[2]))
