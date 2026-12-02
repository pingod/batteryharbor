#!/usr/bin/env python3
"""Compile data/devices/*.devices into a typed Rust table.

The device table is data: one record per match rule, hwdb-subset syntax so a record can
carry comments explaining why it exists. This script parses those files, validates them,
and emits crates/batteryharbor-core/src/registry/generated.rs.

Why a generator instead of reading the files at runtime:
- libinput's own documentation says a parsing error in device quirks disables *all* quirks.
  Compiling the table means a bad record fails the build, not the user's device detection.
- The generated Rust references `Protocol` variants by name, so a typo in a `Protocol`
  line becomes a compile error instead of a device that silently never matches.

The generated file is committed; CI re-runs this script and fails if it drifts.

    ./scripts/device_registry.py            # regenerate
    ./scripts/device_registry.py --check    # validate + fail if the generated file is stale
"""

from __future__ import annotations

import argparse
import fnmatch
import pathlib
import re
import shutil
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[1]
DEVICES = ROOT / "data" / "devices"
OUTPUT = ROOT / "crates" / "batteryharbor-core" / "src" / "registry" / "generated.rs"

# Where `Verified = test:<name>` citations are resolved. Both trees are scanned so the table
# stays valid while the macOS Swift reference (macos/) still ships next to the Rust port.
TEST_TREES = (ROOT / "crates", ROOT / "macos")
TEST_PATTERNS = (re.compile(r"\bfn\s+(test[A-Za-z0-9_]*)"), re.compile(r"\bfunc (test[A-Za-z0-9_]*)"))

# Every key a record may use. An unknown key is an error, not a silently ignored line:
# a typo like `MatchUsv` must not look like a working record.
SCALAR_KEYS = {
    "MatchUsagePage", "MatchUsage", "MatchInterface", "MatchProduct",
    "MatchVendorCollection", "MatchLocationNonZero",
    "Protocol", "Name", "Category", "Transaction", "ReportID", "PayloadLength",
    "Role", "Slots", "Peer", "Verified", "Note", "Disabled",
}
LIST_KEYS = {"MatchUsb", "ReportShape", "InputReports", "MatchDescriptor"}
ALL_KEYS = SCALAR_KEYS | LIST_KEYS

# Protocols are `Protocol` variants in Rust; the generator emits them as snake_case names so a
# typo is a compile error. Keep this list in sync with the enum -- the build will tell you.
PROTOCOLS = {
    "qhw", "logitech", "yjx", "aulaF75", "aulaSC580", "razer", "keychron",
    "glorious", "steelSeries", "compx", "mchose", "atkKeyboard", "asusMouse",
    "asusOmni", "keychronLink", "endgameGear", "vaxee", "nordicDongle", "pmo",
}
ROLES = {"battery", "peer"}
CATEGORIES = {"Keyboard", "Mouse", "System", "Accessory", "Display"}


class Record:
    def __init__(self, record_id: str, source: str, line: int) -> None:
        self.id = record_id
        self.source = source
        self.line = line
        self.values: dict[str, list[str]] = {}

    def add(self, key: str, value: str) -> None:
        self.values.setdefault(key, []).append(value)

    def one(self, key: str) -> str | None:
        items = self.values.get(key)
        if not items:
            return None
        if len(items) > 1:
            raise error(self, f"{key} may appear only once")
        return items[0]

    def many(self, key: str) -> list[str]:
        out: list[str] = []
        for item in self.values.get(key, []):
            out.extend(part.strip() for part in item.split(",") if part.strip())
        return out

    # -- parsed accessors -------------------------------------------------
    @property
    def protocol(self) -> str:
        value = self.one("Protocol")
        if value is None:
            raise error(self, "missing Protocol")
        if value not in PROTOCOLS:
            raise error(self, f"unknown Protocol '{value}'; add it to Protocol first")
        return value

    @property
    def role(self) -> str:
        return self.one("Role") or "battery"

    @property
    def match_usb(self) -> list[tuple[int, int | None]]:
        out = []
        for item in self.many("MatchUsb"):
            match = re.fullmatch(r"([0-9a-fA-F]{4}):((?:[0-9a-fA-F]{4})|\*)", item)
            if not match:
                raise error(self, f"MatchUsb '{item}' must be VID:PID in hex, PID may be *")
            vid = int(match.group(1), 16)
            pid = None if match.group(2) == "*" else int(match.group(2), 16)
            out.append((vid, pid))
        return out

    @property
    def shapes(self) -> list[tuple[int, int, int]]:
        out = []
        for item in self.many("ReportShape"):
            match = re.fullmatch(r"(0x[0-9a-fA-F]+|\d+):(\d+):(\d+)", item)
            if not match:
                raise error(self, f"ReportShape '{item}' must be reportID:mainTag:payloadLength")
            out.append((int(match.group(1), 0), int(match.group(2)), int(match.group(3))))
        return out

    def hex_value(self, key: str) -> int | None:
        value = self.one(key)
        return None if value is None else int(value, 0)

    @property
    def descriptor_signatures(self) -> list[bytes]:
        out = []
        for item in self.many("MatchDescriptor"):
            cleaned = item.replace(" ", "")
            if not re.fullmatch(r"(?:[0-9a-fA-F]{2})+", cleaned):
                raise error(self, f"MatchDescriptor '{item}' must be hex bytes")
            out.append(bytes.fromhex(cleaned))
        return out

    @property
    def name(self) -> str | None:
        return self.one("Name")

    @property
    def specificity(self) -> int:
        """How specific this rule is. Computed, printed by `probe`, and pinned by tests --
        unlike a hand-written priority number, which nobody can verify."""
        score = 0
        for key in ("MatchUsagePage", "MatchUsage", "MatchInterface", "MatchProduct",
                    "MatchVendorCollection", "MatchLocationNonZero", "MatchDescriptor"):
            if key in self.values:
                score += 1
        usb = self.match_usb
        if usb:
            score += 1
            if all(pid is not None for _, pid in usb):
                score += 2   # an exact ID beats a wildcard, like hwdb ordering
        score += 2 * len(self.shapes)   # descriptor evidence is the strongest signal
        return score


class RegistryError(Exception):
    pass


def known_tests() -> set[str]:
    """Every test function in the Rust crates and the macOS reference tree. Citations are
    checked against this so a record cannot claim evidence that does not exist -- the first
    draft of the table cited seven fixtures that were all invented, which is exactly the
    failure this closes."""
    names: set[str] = set()
    for tree in TEST_TREES:
        if not tree.is_dir():
            continue
        for suffix in ("*.rs", "*.swift"):
            for path in tree.rglob(suffix):
                text = path.read_text(encoding="utf-8", errors="replace")
                for pattern in TEST_PATTERNS:
                    names.update(pattern.findall(text))
    return names


def error(record: Record, message: str) -> RegistryError:
    return RegistryError(f"{record.source}:{record.line}: [{record.id}] {message}")


def parse_file(path: pathlib.Path) -> list[Record]:
    records: list[Record] = []
    current: Record | None = None
    for number, raw in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        line = raw.split("#", 1)[0].strip()
        if not line:
            continue
        if line.startswith("[") and line.endswith("]"):
            current = Record(line[1:-1].strip(), path.name, number)
            records.append(current)
            continue
        if "=" not in line:
            raise RegistryError(f"{path.name}:{number}: expected 'Key = value' or '[record]'")
        if current is None:
            raise RegistryError(f"{path.name}:{number}: key outside a [record] section")
        key, value = (part.strip() for part in line.split("=", 1))
        if key not in ALL_KEYS:
            hint = ""
            close = [k for k in ALL_KEYS if k.lower().startswith(key.lower()[:5])]
            if close:
                hint = f"; did you mean {close[0]}?"
            raise RegistryError(f"{path.name}:{number}: [{current.id}] unknown key '{key}'{hint}")
        if key not in LIST_KEYS and key in current.values:
            raise RegistryError(f"{path.name}:{number}: [{current.id}] duplicate key '{key}'")
        current.add(key, value)
    return records


def validate(records: list[Record]) -> None:
    seen: set[str] = set()
    ids = {record.id for record in records}
    tests = known_tests()
    for record in records:
        if record.id in seen:
            raise error(record, "duplicate record id")
        seen.add(record.id)

        # A wildcard product ID and an explicit one on the same vendor are contradictory:
        # the record would match everything and nothing at once. Reject it as data.
        usb = record.match_usb
        for vid in {v for v, _ in usb}:
            wildcard = any(p is None for v, p in usb if v == vid)
            exact = any(p is not None for v, p in usb if v == vid)
            if wildcard and exact:
                raise error(record, f"MatchUsb mixes a wildcard and explicit product IDs for "
                                    f"vendor {vid:04x}; use one or the other")
        if not usb and "MatchProduct" not in record.values:
            raise error(record, "a rule needs MatchUsb or MatchProduct, or it matches anything")
        verified = record.one("Verified")
        if verified is None:
            raise error(record, "Verified is required: say which hardware and test proved this")
        for cited in re.findall(r"\btest:([A-Za-z0-9_]+)", verified):
            if cited not in tests:
                raise error(record, f"Verified cites test '{cited}', which does not exist")
        if "test:" in verified and not re.search(r"\btest:[A-Za-z0-9_]+", verified):
            raise error(record, "Verified has an empty test: citation")
        if not re.search(r"\b(test|code|model):", verified):
            raise error(record, "Verified must cite test:<name>, model:<hardware> or code:<source>")
        if record.role not in ROLES:
            raise error(record, f"Role must be one of {sorted(ROLES)}")
        if record.role == "peer" and record.one("Name") is not None:
            raise error(record, "a peer record inherits its name from the record that links it")
        category = record.one("Category")
        if category is not None and category not in CATEGORIES:
            raise error(record, f"Category must be one of {sorted(CATEGORIES)}")
        if record.role == "battery" and category is None:
            raise error(record, "Category is required on a battery record")
        if record.role == "battery" and record.name is None:
            raise error(record, "Name is required on a battery record")

        peer = record.one("Peer")
        if peer is not None:
            if peer not in ids:
                raise error(record, f"Peer points at unknown record '{peer}'")
            parent = next((other for other in records if other.id == peer), None)
            if parent is None or parent.role != "peer":
                raise error(record, f"Peer '{peer}' must be a Role = peer record")
            # The peer interface is opened by the parent's driver, so it must not claim a
            # different protocol: that would let two codecs race for the same channel.
            if parent.one("Protocol") != record.one("Protocol"):
                raise error(record, f"Peer '{peer}' must declare the same Protocol as its parent")

        # A name that interpolates {product} needs a product string to fall back from, and a
        # fallback in case the device reports none.
        name = record.name
        if name is not None and "{product" in name and "|" not in name:
            raise error(record, "Name uses {product|fallback}; the fallback is required")

        for page in ([record.hex_value("MatchUsagePage")] if "MatchUsagePage" in record.values else []):
            if page is None or not 0 <= page <= 0xFFFF:
                raise error(record, "MatchUsagePage must be a 16-bit value")

        # Two rules that can both match but disagree on Protocol are ambiguous at any
        # priority: the winner would be decided by tie-break order rather than evidence.
        for other in records:
            if other is record or other.id <= record.id:
                continue
            if overlap(record, other) and record.protocol != other.protocol:
                raise error(record, f"ambiguous with '{other.id}': both can match, different Protocol")


def overlap(a: Record, b: Record) -> bool:
    """True when one device could satisfy both rules (ignoring descriptor shapes, which we
    cannot evaluate statically). Deliberately conservative: it only needs to catch the
    mistake of writing two rules for the same IDs."""
    usb_a, usb_b = a.match_usb, b.match_usb
    if usb_a and usb_b:
        shared = False
        for vid_a, pid_a in usb_a:
            for vid_b, pid_b in usb_b:
                if vid_a != vid_b:
                    continue
                if pid_a is None or pid_b is None or pid_a == pid_b:
                    shared = True
        if not shared:
            return False
    for key in ("MatchUsagePage", "MatchUsage", "MatchInterface"):
        value_a, value_b = a.one(key), b.one(key)
        if value_a is not None and value_b is not None and value_a != value_b:
            return False
    name_a, name_b = a.one("MatchProduct"), b.one("MatchProduct")
    if name_a is not None and name_b is not None:
        # Different product globs may still overlap; only a clearly disjoint pair is safe.
        if not (_glob_overlaps(name_a, name_b)):
            return False
    shapes_a, shapes_b = set(a.shapes), set(b.shapes)
    if shapes_a and shapes_b and not (shapes_a & shapes_b):
        return False
    return True


def _glob_overlaps(a: str, b: str) -> bool:
    if "*" not in a and "*" not in b:
        return a.lower() == b.lower()
    if "*" not in a:
        return fnmatch.fnmatch(a.lower(), b.lower())
    if "*" not in b:
        return fnmatch.fnmatch(b.lower(), a.lower())
    return True


# -- emission -----------------------------------------------------------------

def rust_string(value: str) -> str:
    return '"' + value.replace("\\", "\\\\").replace('"', '\\"') + '"'


def rust_ident(name: str) -> str:
    """`aulaF75` -> `AulaF75`, `aulaSC580` -> `AulaSc580`, `steelSeries` -> `SteelSeries`."""
    # Split camelCase runs so an acronym like SC580 becomes `Sc580`, matching Rust's
    # UpperCamelCase convention; the enum in receiver_table.rs uses the same spelling.
    words = re.findall(r"[A-Z]+(?=[A-Z][a-z])|[A-Z]?[a-z]+|[A-Z]+|\d+", name)
    return "".join(word[0].upper() + word[1:].lower() for word in words)


def byte_slice(data: bytes) -> str:
    return "&[" + ", ".join(f"0x{byte:02x}" for byte in data) + "]"


def emit_record(record: Record) -> str:
    """One record per three lines: identity, parameters, match. Every field is emitted
    explicitly so the table is a `static` and cannot rely on non-const `Default::default()`."""
    usb = record.match_usb
    vids = sorted({vid for vid, _ in usb})
    pids = sorted({pid for _, pid in usb if pid is not None})
    wildcard = any(pid is None for _, pid in usb)

    identity = [f"id: {rust_string(record.id)}", f"protocol: Protocol::{rust_ident(record.protocol)}"]
    identity.append("role: Role::Peer" if record.role == "peer" else "role: Role::Battery")
    identity.append(
        f"name: Some({rust_string(record.name)})" if record.name is not None else "name: None")
    category = record.one("Category")
    identity.append(
        f"category: Some({rust_string(category)})" if category is not None else "category: None")

    parameters: list[str] = []
    for key, field in (("Transaction", "transaction"), ("ReportID", "report_id")):
        value = record.hex_value(key)
        parameters.append(f"{field}: Some({hex_literal(value)})" if value is not None else f"{field}: None")
    payload = record.hex_value("PayloadLength")
    parameters.append(f"payload_length: Some({payload})" if payload is not None else "payload_length: None")
    slots = record.hex_value("Slots")
    parameters.append(f"slots: Some({slots})" if slots is not None else "slots: None")
    reports = record.many("InputReports")
    parameters.append("input_reports: &[" + ", ".join(hex_literal(int(r, 0)) for r in reports) + "]")
    peer = record.one("Peer")
    parameters.append(f"peer: Some({rust_string(peer)})" if peer is not None else "peer: None")
    parameters.append(f"verified: {rust_string(record.one('Verified') or '')}")
    note = record.one("Note")
    parameters.append(f"note: Some({rust_string(note)})" if note is not None else "note: None")

    match_parts: list[str] = [
        "vids: &[" + ", ".join(hex_literal(v) for v in vids) + "]",
        "pids: &[" + ", ".join(hex_literal(p) for p in pids) + "]",
        "any_pid: true" if wildcard else "any_pid: false",
    ]
    for key, field in (("MatchUsagePage", "usage_page"), ("MatchUsage", "usage")):
        value = record.hex_value(key)
        match_parts.append(f"{field}: Some({hex_literal(value)})" if value is not None else f"{field}: None")
    interface = record.hex_value("MatchInterface")
    match_parts.append(
        f"interface_number: Some({interface})" if interface is not None else "interface_number: None")
    product = record.one("MatchProduct")
    match_parts.append(
        f"product_glob: Some({rust_string(product)})" if product is not None else "product_glob: None")
    match_parts.append(
        "requires_vendor_collection: true"
        if record.one("MatchVendorCollection") == "true" else "requires_vendor_collection: false")
    match_parts.append(
        "requires_location: true"
        if record.one("MatchLocationNonZero") == "true" else "requires_location: false")
    signatures = record.descriptor_signatures
    match_parts.append("descriptor_signatures: &[" + ", ".join(byte_slice(sig) for sig in signatures) + "]")
    shapes = record.shapes
    match_parts.append("shapes: &[" + ", ".join(
        "ReportShape { report_id: %s, main_tag: %d, payload_length: %d }" % (hex_literal(i), t, n)
        for i, t, n in shapes) + "]")

    lines = ["        DeviceRecord { " + ", ".join(identity) + ","]
    lines.append("            " + ", ".join(parameters) + ",")
    lines.append("            match_spec: MatchSpec { " + ", ".join(match_parts) + " } },")
    return "\n".join(lines)


def hex_literal(value: int) -> str:
    return f"0x{value:04x}" if value > 0xFF else f"0x{value:02x}"


def rustfmt(text: str) -> str:
    """Hand the emitted file to rustfmt, so `cargo fmt --check` and this script agree.

    rustfmt is not a build dependency: without it the file is still valid Rust, just
    formatted the way this script wrote it, and `cargo fmt` fixes it.
    """
    rustfmt_bin = shutil.which("rustfmt")
    if rustfmt_bin is None:
        return text
    result = subprocess.run(
        [rustfmt_bin, "--edition", "2024", "--emit", "stdout", "--quiet"],
        input=text, capture_output=True, text=True, check=False,
    )
    return result.stdout if result.returncode == 0 and result.stdout else text


def emit(records: list[Record]) -> str:
    # Sort by specificity so `decide` can take the first match; ties keep file order then
    # declaration order, which is how hwdb resolves the same situation.
    ordered = sorted(records, key=lambda r: (-r.specificity, r.source, records.index(r)))
    body = "\n".join(emit_record(record) for record in ordered if record.one("Disabled") != "true")
    return rustfmt(f'''// Generated by scripts/device_registry.py from data/devices/*.devices -- do not edit.
// Run `./scripts/device_registry.py` after changing the data; CI fails on drift.

use crate::receiver_table::Protocol;
use crate::registry::{{DeviceRecord, MatchSpec, ReportShape, Role}};

/// One entry per match rule, most specific first. `decide()` walks this list.
pub static RECORDS: &[DeviceRecord] = &[
{body}
];
''')


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true",
                        help="validate and fail if the generated file is stale")
    args = parser.parse_args()

    if not DEVICES.is_dir():
        print(f"missing {DEVICES}", file=sys.stderr)
        return 1
    records: list[Record] = []
    for path in sorted(DEVICES.glob("*.devices")):
        records.extend(parse_file(path))
    if not records:
        print("no records found", file=sys.stderr)
        return 1
    try:
        validate(records)
    except RegistryError as failure:
        print(f"error: {failure}", file=sys.stderr)
        return 1

    text = emit(records)
    with_test = sum(1 for r in records if "test:" in (r.one("Verified") or ""))
    current = OUTPUT.read_text(encoding="utf-8") if OUTPUT.exists() else ""
    if args.check:
        if current != text:
            print(f"error: {OUTPUT.relative_to(ROOT)} is stale; run ./scripts/device_registry.py",
                  file=sys.stderr)
            return 1
        print(f"{len(records)} records valid, generated file up to date "
              f"({with_test}/{len(records)} cite a test; the rest cite code: or model:)")
        return 0

    OUTPUT.parent.mkdir(parents=True, exist_ok=True)
    OUTPUT.write_text(text, encoding="utf-8")
    print(f"{len(records)} records -> {OUTPUT.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
