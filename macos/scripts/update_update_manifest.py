#!/usr/bin/env python3
"""Update a BatteryHarbor update manifest from a built ZIP, then sign it.

This is the one repeatable step that is easy to get wrong by hand: the ZIP's
size/SHA-256, the release tag URL, and the detached Ed25519 signature must agree.
It intentionally does not create the GitHub release or edit the Homebrew cask;
those remain explicit steps in docs/RELEASE.md.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import subprocess
import sys
from datetime import datetime, timezone
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[1]
VERSION_RE = re.compile(r"^[0-9]+\.[0-9]+\.[0-9]+$")


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--channel", choices=("preview", "stable"), default="preview")
    parser.add_argument("--version", required=True, help="CFBundleShortVersionString, e.g. 0.9.3")
    parser.add_argument("--build", required=True, type=int, help="CFBundleVersion, e.g. 31")
    parser.add_argument("--zip", required=True, type=Path, help="built update ZIP")
    parser.add_argument("--tag", help="release tag; defaults to v<version>-preview or v<version>")
    parser.add_argument("--download-url", help="override the GitHub Release asset URL")
    parser.add_argument("--published-at", help="ISO-8601 timestamp; defaults to now UTC")
    parser.add_argument("--notes-title", help="optional new notes title")
    parser.add_argument("--note", action="append", default=[], help="optional highlight; repeatable")
    parser.add_argument("--private-key", type=Path,
                        help="base64 Ed25519 private key; if omitted, only the JSON is written")
    parser.add_argument("--manifest", type=Path, help="manifest path; defaults to updates/<channel>.json")
    args = parser.parse_args()

    if not VERSION_RE.fullmatch(args.version):
        parser.error("version must contain three numeric components, e.g. 0.9.3")
    if args.build <= 0:
        parser.error("build must be a positive integer")
    if not args.zip.is_file():
        parser.error(f"ZIP not found: {args.zip}")

    manifest_path = args.manifest or REPO_ROOT / "updates" / f"{args.channel}.json"
    try:
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        parser.error(f"cannot read {manifest_path}: {error}")

    tag = args.tag or (f"v{args.version}-preview" if args.channel == "preview" else f"v{args.version}")
    download_url = args.download_url or (
        f"https://github.com/caigg188/batteryharbor/releases/download/{tag}/{args.zip.name}"
    )
    notes = manifest.get("notes", {})
    if args.notes_title:
        notes["title"] = args.notes_title
    if args.note:
        notes["highlights"] = args.note
    if notes and "url" not in notes:
        notes["url"] = f"https://github.com/caigg188/batteryharbor/releases/tag/{tag}"

    manifest.update({
        "schema": 1,
        "channel": args.channel,
        "version": args.version,
        "build": args.build,
        "minMacOS": manifest.get("minMacOS", "14.0"),
        "publishedAt": args.published_at or datetime.now(timezone.utc).replace(
            microsecond=0).isoformat().replace("+00:00", "Z"),
        "download": {
            "url": download_url,
            "size": args.zip.stat().st_size,
            "sha256": sha256(args.zip),
        },
        "notes": notes,
    })
    manifest_path.write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"wrote {manifest_path}")
    print(f"download {download_url} size={manifest['download']['size']} sha256={manifest['download']['sha256']}")

    if args.private_key:
        subprocess.run(
            ["swift", "scripts/sign_update_manifest.swift", str(manifest_path), str(args.private_key)],
            cwd=REPO_ROOT, check=True,
        )
    else:
        print("not signed (pass --private-key to generate the .sig file)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
