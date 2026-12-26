# Refs #1865 — import std graph check

Run from the repository root with Python 3.9+ and Ninja.

- Synthetic Ninja regression cases: `python tests/import_std_1865/test1865.py`
- Existing single-config Ninja tree: `python tests/import_std_1865/check1865.py --inspect build-x64`
- Fresh Release build in an x64 VS developer prompt with the project dependencies and CMake 4.5+: `python tests/import_std_1865/check1865.py --arch x64 --edition default --link`

Omit `--link` for configure and graph inspection only. For ARM64 use the x64_arm64 prompt with `--arch arm64`. For full builds use `--edition full`. Fresh builds retain their printed temporary directory.

Exit 0 means recognized synth object paths have compiler rules and any requested link succeeded. Exit 1 indicates missing rules, 2 indicates unknown layout or invalid setup, and 3 indicates a command or file error. Check renamed rules and paths containing spaces manually. Graph checks alone do not verify Windows linking or release jobs.
