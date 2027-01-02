"""Verify report membership and, optionally, compare new libtest output logs."""
from collections import Counter
import csv
import hashlib
from pathlib import Path
import re
import sys

here = Path(__file__).resolve().parent
report = (here / "README.md").read_text()
with (here / "failures.tsv").open() as source:
    rows = list(csv.DictReader(source, delimiter="\t", quoting=csv.QUOTE_NONE))
expected = {row["test"] for row in rows}
assert len(expected) == len(rows) == 289
assert all(row["exact1"] == row["exact2"] == "F" for row in rows)
assert all(row["r1"] == row["r2"] == row["r3"] == row["r5"] ==
           row["r9"] == row["r10"] == "F" for row in rows)
assert all(row["r4"] == row["r6"] == row["r7"] for row in rows)
assert {row["test"] for row in rows if row["r6"] == "P"} == {
    "chmod::tests::recursive_preorder"}
assert {row["test"] for row in rows if row["r8"] == "P"} == {
    row["test"] for row in rows if row["case"] == "identity"}
assert (here / "failures.txt").read_text().splitlines() == sorted(expected)
records = (here / "runs.txt").read_text()
hashes = re.findall(r"^failure list sha256 ([0-9a-f]{64})$", records, re.M)
assert len(hashes) == 10
for i, digest in enumerate(hashes, 1):
    failed = sorted(r["test"] for r in rows if r[f"r{i}"] == "F")
    payload = "".join(name + "\n" for name in failed).encode()
    assert hashlib.sha256(payload).hexdigest() == digest
obs = (here / "observations.txt").read_text()
seen = []
for rank, count, category in re.findall(
        r"^\| (\d+) \| [^|]+ \| (\d+) \| ([A-Z-]+) \|", report, re.M):
    selected = [r for r in rows if r["rank"] == rank]
    assert len(selected) == int(count)
    assert {r["classification"] for r in selected} == {category}
    body = report.split(f"### {rank}. ", 1)[1].split("\n##", 1)[0]
    fence = chr(96) * 3
    listed = body.split(fence + "text\n")[-1].split("\n" + fence)[0].splitlines()
    assert sorted(listed) == sorted(r["test"] for r in selected)
    key = selected[0]["case"]
    assert f" {key}\n" in body and f"## {key}\n" in obs
    if category == "PRODUCT-DIVERGENCE":
        assert int(rank) <= 5 and "\nGNU " in body
    seen.extend(listed)
assert sorted(seen) == sorted(expected)
print(len(seen), "unique names", Counter(r["classification"] for r in rows))
for path in sys.argv[1:]:
    data = Path(path).read_text(errors="replace")
    # The final list is independent of interleaved child stdout.
    footer = data.rsplit("\nfailures:\n", 1)[-1]
    names, marker, summary = footer.partition("test result: FAILED.")
    assert marker, "missing libtest failure summary"
    failed = set(names.split())
    totals = re.search(r"(\d+) passed; (\d+) failed; 0 ignored; 0 measured; 0 filtered out", summary)
    assert totals and int(totals[2]) == len(failed)
    assert int(totals[1]) + len(failed) == 1990
    print(path, len(failed), "failures")
    for name in sorted(failed - expected):
        print("added", name)
    for name in sorted(expected - failed):
        print("absent", name)
