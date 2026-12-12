"""Validate product-face evidence and ratchet visible, row-scoped product debt."""

import argparse
import csv
import json
import os
from pathlib import Path

GNU_MODES = {"strict", "sorted", "exit", "posix", "posix-exit"}
DEFAULT_BASELINE = Path(__file__).with_name("product-face-baseline.json")


def load_baseline(path):
    """Fail closed on typos, duplicates, and reasonless/wildcard exemptions."""
    with open(path, encoding="utf-8") as stream:
        document = json.load(stream)
    if document.get("format") != 1 or not isinstance(document.get("rows"), list):
        raise ValueError("expected product baseline format 1 and rows array")
    result = {}
    for row in document["rows"]:
        if not isinstance(row, dict) or any(
            not isinstance(row.get(k), str) or not row[k].strip()
            or any(c in row[k] for c in "\r\n\t")
            for k in ("corpus", "command", "id", "mode", "reason")
        ):
            raise ValueError("each baseline row needs identity, mode, and a one-line reason")
        if row["corpus"] not in {"cases", "cases-posix"} or row["mode"] not in GNU_MODES:
            raise ValueError("baseline rows must name a corpus and GNU-gated mode")
        key = (row["corpus"], row["command"], row["id"])
        if key in result:
            raise ValueError(f"duplicate product baseline row: {'/'.join(key)}")
        result[key] = row
    return result


def load_ledger(path):
    rows = []
    if not os.path.isfile(path):
        return rows
    with open(path, "r", encoding="utf-8", errors="replace") as fh:
        for line in fh:
            line = line.rstrip("\n")
            if not line:
                continue
            f = line.split("|")
            if len(f) < 6:
                continue
            rcs = f[3].split("=", 1)[-1].split("/")
            out = f[4]
            rows.append({
                "cmd": f[0],
                "id": f[1],
                "mode": f[2],
                "r_rc": rcs[0] if len(rcs) > 0 else "?",
                "g_rc": rcs[1] if len(rcs) > 1 else "?",
                "c_rc": rcs[2] if len(rcs) > 2 else "?",
                "g_out_eq": "r=g:yes" in out,
                "c_eq": "r=c:yes" in out,
                "note": f[5],
            })
    return rows


def summarize(path, ledger_rows, required=False, baseline=None, corpus="cases", details=None):
    """Return (product column, errors); debt never increments the pass count."""
    if details is None:
        details = []
    try:
        debt = load_baseline(baseline if baseline is not None else DEFAULT_BASELINE)
    except (OSError, ValueError, TypeError, AttributeError) as exc:
        return "product: not verified (invalid baseline)", [f"product baseline: {exc}"]
    if not os.path.isfile(path):
        return "product: not run", ["no faces.tsv artifact"] if required else []
    with open(path, encoding="utf-8", newline="") as stream:
        faces = list(csv.reader(stream, delimiter="\t"))
    faces = [row for row in faces if row and not row[0].startswith("#")]
    expected = [(r["cmd"], r["id"], r["mode"]) for r in ledger_rows]
    errors = []
    if [tuple(row[:3]) for row in faces] != expected:
        errors.append("faces.tsv rows do not exactly cover the driver ledger")
    by_key = {(r["cmd"], r["id"], r["mode"]): r for r in ledger_rows}
    active = required or any(len(row) == 10 and row[4] in {"green", "red"} for row in faces)
    commands = {r["cmd"] for r in ledger_rows}
    seen = {(corpus, r["cmd"], r["id"]) for r in ledger_rows}
    if active:
        for key in debt:
            if key[0] == corpus and key[1] in commands and key not in seen:
                errors.append(f"{'/'.join(key)}: baseline row missing from scored table; review/remove stale entry")
    total = passed = not_run = skipped = excluded = known = new = resolved = 0
    for row in faces:
        if len(row) != 10:
            errors.append("malformed faces.tsv row")
            continue
        cmd, case, mode, driver, product, r_rc, p_rc, g_rc, out_eq, reason = row
        key = (corpus, cmd, case)
        entry = debt.get(key)
        if active and entry is not None and entry["mode"] != mode:
            errors.append(f"{cmd}/{case}: mode differs from product baseline; review/remove stale entry")
        matching = by_key.get((cmd, case, mode))
        if matching is not None:
            for field, value in (("r_rc", r_rc), ("c_rc", p_rc), ("g_rc", g_rc)):
                if field in matching and matching[field] != value:
                    errors.append(f"{cmd}/{case}: {field} differs between ledgers")
        if mode not in GNU_MODES:
            if mode not in {"win", "note"} or product != "excluded":
                errors.append(f"{cmd}/{case}: invalid excluded mode/verdict")
            excluded += 1
            continue
        if product == "skipped":
            # Only the pre-existing fixture skip is allowed; a missing product
            # cannot create an exemption that the driver ledger did not have.
            if matching is None or not matching["note"].startswith("skipped"):
                errors.append(f"{cmd}/{case}: unsubstantiated product skip")
            if entry is not None:
                details.append(f"BASELINE UNVERIFIED {cmd}/{case}: fixture skipped (not resolved)")
            skipped += 1
            continue
        total += 1
        if product == "not-run":
            not_run += 1
            continue
        # Baselines exempt real disagreements, never absent/invalid captures.
        valid = (p_rc.isascii() and p_rc.isdigit() and g_rc.isascii()
                 and g_rc.isdigit() and out_eq in {"yes", "no"})
        agrees = valid and p_rc == g_rc
        if mode in {"strict", "sorted", "posix"}:
            agrees = agrees and out_eq == "yes"
        ok = product == "green" and agrees
        if ok:
            passed += 1
            if entry is not None:
                resolved += 1
                errors.append(f"{cmd}/{case}: RESOLVED product baseline row; remove it from the baseline")
        elif (product == "red" and valid and not agrees and entry is not None
              and entry["mode"] == mode and reason == "stdout/status mismatch"):
            known += 1
            details.append(f"KNOWN PRODUCT RED {cmd}/{case}: {entry['reason']}")
        else:
            new += 1
            errors.append(f"{cmd}/{case}: NEW product RED (rc {p_rc}/{g_rc}, stdout {out_eq})")
    if not_run:
        if required or not_run != total:
            errors.append(f"product not run for {not_run}/{total} GNU rows")
        label = f"product: not run ({not_run}/{total}; completed {passed}/{total - not_run})"
    elif total == 0:
        label = "product: not run (no eligible rows)"
    else:
        label = f"product: {passed}/{total}"
    label += f"; known-red={known}, new-red={new}, resolved={resolved}"
    return f"{label}; skipped={skipped}, excluded={excluded}", errors


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--faces", required=True)
    parser.add_argument("--ledger", required=True)
    parser.add_argument("--baseline", default=str(DEFAULT_BASELINE))
    parser.add_argument("--corpus", choices=("cases", "cases-posix"), default="cases")
    args = parser.parse_args()
    if not os.path.isfile(args.ledger):
        parser.error("driver ledger is missing")
    details = []
    label, errors = summarize(args.faces, load_ledger(args.ledger), required=True,
                              baseline=args.baseline, corpus=args.corpus, details=details)
    print(label)
    for line in details + errors:
        print(line)
    print("product ratchet: " + ("RED" if errors else "GREEN (known debt is not a product pass)"))
    return 1 if errors else 0


if __name__ == "__main__":
    raise SystemExit(main())
