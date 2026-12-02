#!/usr/bin/env python3
"""Check docs/COMPATIBILITY.md against the compiled device table.

The compatibility document is the public answer to "does my device work", so it must not
drift from the data that actually decides matching. Two failure modes matter:

- the document cites a record id that does not exist (a typo points at nothing);
- a record claims `Verified = model:` hardware proof but the document never lists it as
  tested -- which is exactly what happened before this check existed (two devices were
  marked model-verified in the table and missing from the README's test list).

It also keeps the headline numbers honest: they are counted here, not typed by hand.

    ./scripts/compat_doc.py --check    # validate; non-zero exit on any drift
"""

from __future__ import annotations

import argparse
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[1]
DOC = ROOT / "docs" / "COMPATIBILITY.md"

sys.path.insert(0, str(ROOT / "scripts"))
import device_registry  # noqa: E402  (same directory as this script)

# A record id is lowercase, dot-separated, and cited in backticks: `compx.atk-a9`.
RECORD_ID = re.compile(r"`([a-z][a-z0-9-]*(?:\.[a-z0-9-]+)+)`")
# A protocol id is a single camelCase word in backticks: `keychronLink`.
PROTOCOL_ID = re.compile(r"`([a-z][A-Za-z0-9]*)`")
SEPARATOR_CELL = re.compile(r":?-+:?")
STATS = {
    "reports": re.compile(r"\*\*(\d+)\*\*\s*组实测"),
    "devices": re.compile(r"\*\*(\d+)\*\*\s*台设备"),
    "records": re.compile(r"\*\*(\d+)\*\*\s*条识别规则"),
    "protocols": re.compile(r"\*\*(\d+)\*\*\s*个协议族"),
}
# The READMEs repeat the two headline numbers a visitor reads first. Optional: if the
# sentence is gone, nothing to check.
README_STATS = {
    "reports": re.compile(r"(\d+)\s*组实测"),
    "devices": re.compile(r"(\d+)\s*台设备"),
}
README_EN_STATS = {
    "reports": re.compile(r"\*\*(\d+)\*\*\s+test reports"),
    "devices": re.compile(r"\*\*(\d+)\*\*\s+devices"),
}


def load_records() -> list:
    """Every record in data/devices/*.devices, parsed by the generator's own reader."""
    records = []
    for path in sorted((ROOT / "data" / "devices").glob("*.devices")):
        records.extend(device_registry.parse_file(path))
    return records


def readmes() -> list[tuple[str, str, dict]]:
    """(label, text, patterns) for every README that repeats the headline numbers.

    The Linux port's root READMEs describe the port, not the macOS test matrix, so the
    numbers they used to repeat now live in `macos/`. Check whichever copies exist.
    """
    found = []
    for name, patterns in (("README.md", README_STATS), ("README.en.md", README_EN_STATS)):
        for directory in (ROOT, ROOT / "macos"):
            path = directory / name
            if path.is_file():
                label = name if directory == ROOT else f"macos/{name}"
                found.append((label, path.read_text(encoding="utf-8"), patterns))
    return found


def section(text: str, number: int) -> str:
    """The body of `## <number>. ...` up to the next level-two heading."""
    lines = text.splitlines()
    start = None
    for index, line in enumerate(lines):
        if re.match(rf"^##\s+{number}\.", line):
            start = index + 1
            continue
        if start is not None and re.match(r"^##\s+\d+\.", line):
            return "\n".join(lines[start:index])
    return "" if start is None else "\n".join(lines[start:])


def tables(text: str):
    """Yield (header, rows) for every pipe table in the text."""
    lines = text.splitlines()
    index = 0
    while index < len(lines):
        if not lines[index].lstrip().startswith("|"):
            index += 1
            continue
        block = []
        while index < len(lines) and lines[index].lstrip().startswith("|"):
            block.append(lines[index])
            index += 1
        rows = [[cell.strip() for cell in line.strip().strip("|").split("|")] for line in block]
        if len(rows) < 2:
            continue
        header, separator, body = rows[0], rows[1], rows[2:]
        if not all(SEPARATOR_CELL.fullmatch(cell) for cell in separator):
            continue
        yield header, [row for row in body if any(cell for cell in row)]


def column(header: list[str], name: str) -> int:
    for index, cell in enumerate(header):
        if name in cell:
            return index
    return -1


def cited(text: str) -> list[str]:
    return RECORD_ID.findall(text)


def check(doc: str, records: list, readmes: list = ()) -> list[str]:
    problems: list[str] = []
    by_id = {record.id: record for record in records}
    protocols = {record.protocol for record in records}

    tested = section(doc, 3)
    if not tested.strip():
        return ["missing section '## 3.' (the tested-device tables)"]

    # 1 + 2: every cited id exists, and every model-verified record is cited.
    tested_ids: set[str] = set()
    rows = 0
    devices: set[str] = set()
    for header, body in tables(tested):
        at = column(header, "识别记录")
        if at < 0:
            problems.append(f"table under '## 3.' has no 识别记录 column: {' | '.join(header)}")
            continue
        for row in body:
            rows += 1
            if row and row[0]:
                devices.add(row[0])
            cell = row[at] if at < len(row) else ""
            for record_id in cited(cell):
                tested_ids.add(record_id)
                if record_id not in by_id:
                    problems.append(f"'## 3.' cites `{record_id}`, which is not a record in data/devices/")

    for record in records:
        verified = record.one("Verified") or ""
        if "model:" in verified and record.id not in tested_ids:
            problems.append(
                f"`{record.id}` claims hardware verification ({verified}) "
                f"but is missing from the '## 3.' tested tables"
            )

    # 3: every protocol family is documented, with the right record count.
    documented: set[str] = set()
    families = section(doc, 4)
    if not families.strip():
        problems.append("missing section '## 4.' (the protocol-family table)")
    else:
        found = False
        for header, body in tables(families):
            at_protocol = column(header, "Protocol")
            at_count = column(header, "记录数")
            if at_protocol < 0 or at_count < 0:
                continue
            found = True
            for row in body:
                names = PROTOCOL_ID.findall(row[at_protocol]) if at_protocol < len(row) else []
                documented.update(names)
                for name in names:
                    if name not in protocols:
                        problems.append(f"'## 4.' documents protocol `{name}`, which no record uses")
                if not names:
                    continue  # The standard-HID fallback has no protocol and no records.
                actual = sum(1 for record in records if record.protocol in names)
                try:
                    claimed = int(row[at_count])
                except (IndexError, ValueError):
                    problems.append(f"'## 4.' row for {names} has an unreadable 记录数")
                    continue
                if claimed != actual:
                    problems.append(
                        f"'## 4.' says {claimed} records for {', '.join(names)}, but data/devices/ has {actual}"
                    )
        if not found:
            problems.append("no table with Protocol and 记录数 columns under '## 4.'")

    for protocol in sorted(protocols - documented):
        problems.append(f"protocol `{protocol}` has records in data/devices/ but no row in '## 4.'")

    # 4: the headline numbers are counted, not typed.
    actual_stats = {
        "reports": rows,
        "devices": len(devices),
        "records": len(records),
        "protocols": len(protocols),
    }
    for key, pattern in STATS.items():
        match = pattern.search(doc)
        if match is None:
            problems.append(f"the stats line is missing '{key}' (expected `**{actual_stats[key]}**`)")
        elif int(match.group(1)) != actual_stats[key]:
            problems.append(
                f"the stats line says {match.group(1)} for {key}, but the repository has {actual_stats[key]}"
            )

    for name, text, patterns in readmes:
        for key, pattern in patterns.items():
            match = pattern.search(text)
            if match is not None and int(match.group(1)) != actual_stats[key]:
                problems.append(
                    f"{name} says {match.group(1)} for {key}, but the repository has {actual_stats[key]}"
                )

    return problems


def main() -> int:
    parser = argparse.ArgumentParser(description="Check the compatibility document against data/devices/")
    parser.add_argument("--check", action="store_true", help="validate and exit non-zero on drift")
    parser.parse_args()

    if not DOC.is_file():
        print(f"{DOC} is missing", file=sys.stderr)
        return 1
    try:
        records = load_records()
    except device_registry.RegistryError as failure:
        print(f"data/devices/ is invalid: {failure}", file=sys.stderr)
        return 1

    problems = check(DOC.read_text(encoding="utf-8"), records, readmes())
    if problems:
        for problem in problems:
            print(f"error: {problem}", file=sys.stderr)
        print(f"\n{len(problems)} problem(s) in {DOC.relative_to(ROOT)}", file=sys.stderr)
        return 1

    protocols = len({record.protocol for record in records})
    print(f"{DOC.relative_to(ROOT)} is consistent with data/devices/ "
          f"({len(records)} records, {protocols} protocols)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
