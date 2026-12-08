"""Validate product-face evidence independently of the human summary."""

import csv
import os

GNU_MODES = {"strict", "sorted", "exit", "posix", "posix-exit"}


def summarize(path, ledger_rows, required=False):
    """Return (product column, errors); old artifacts honestly say not run."""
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
    total = passed = not_run = skipped = excluded = 0
    for row in faces:
        if len(row) != 10:
            errors.append("malformed faces.tsv row")
            continue
        cmd, case, mode, driver, product, r_rc, p_rc, g_rc, out_eq, reason = row
        matching = by_key.get((cmd, case, mode))
        if matching is not None:
            for key, value in (("r_rc", r_rc), ("c_rc", p_rc), ("g_rc", g_rc)):
                if key in matching and matching[key] != value:
                    errors.append(f"{cmd}/{case}: {key} differs between ledgers")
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
            skipped += 1
            continue
        total += 1
        if product == "not-run":
            not_run += 1
            continue
        # An excluded/unknown label on a GNU row is missing evidence, not pass.
        ok = (product == "green" and p_rc.isascii() and p_rc.isdigit()
              and g_rc.isascii() and g_rc.isdigit() and p_rc == g_rc)
        if mode in {"strict", "sorted", "posix"}:
            ok = ok and out_eq == "yes"
        if ok:
            passed += 1
        else:
            errors.append(f"{cmd}/{case}: product RED (rc {p_rc}/{g_rc}, stdout {out_eq})")
    if not_run:
        if required or not_run != total:
            errors.append(f"product not run for {not_run}/{total} GNU rows")
        label = f"product: not run ({not_run}/{total}; completed {passed}/{total - not_run})"
    elif total == 0:
        label = "product: not run (no eligible rows)"
    else:
        label = f"product: {passed}/{total}"
    return f"{label}; skipped={skipped}, excluded={excluded}", errors
