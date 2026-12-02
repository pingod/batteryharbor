#!/usr/bin/env python3
"""Validate a local BatteryHarbor build or stage an ad hoc DMG candidate on macOS.

No credentials, notary service, GitHub API, or release tags are used here.
Only verify apps built from code you trust: the verifier runs `--version`.
"""

from __future__ import annotations

import argparse
import ctypes
from dataclasses import dataclass
import hashlib
import os
from pathlib import Path
import plistlib
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from xml.parsers.expat import ExpatError


REPO_ROOT = Path(__file__).resolve().parents[1]
ASSETS = REPO_ROOT / "Assets"
# Wallpapers are a SwiftPM resource of the executable target, so a bare `swift build` has
# them too; the packaging script copies them into Contents/Resources/Wallpapers unchanged.
WALLPAPERS = REPO_ROOT / "Sources" / "BatteryHarbor" / "Resources"
APP_NAME = "BatteryHarbor.app"
EXECUTABLE = Path("Contents/MacOS/BatteryHarbor")
MINIMUM = "14.0"


class ReleaseError(RuntimeError):
    pass


@dataclass(frozen=True)
class BundleInfo:
    version: str
    build: str
    architectures: tuple[str, ...]

    @property
    def name(self) -> str:
        arch = "_".join(self.architectures)
        return f"BatteryHarbor-{self.version}-build{self.build}-macos-{arch}-candidate"


def command(*args: str | Path, capture: bool = False, include_stderr: bool = False,
            cwd: Path | None = None) -> str:
    result = subprocess.run(tuple(str(arg) for arg in args), check=True, text=True, cwd=cwd,
                            stdout=subprocess.PIPE if capture else None,
                            stderr=subprocess.STDOUT if include_stderr else None)
    return result.stdout if capture else ""


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def verify_bundle(bundle: Path, *, require_ad_hoc: bool = False,
                  signing_identity: str | None = None) -> BundleInfo:
    plist = bundle / "Contents/Info.plist"
    binary = bundle / EXECUTABLE
    with plist.open("rb") as stream:
        metadata = plistlib.load(stream)
    if not isinstance(metadata, dict):
        raise ReleaseError(f"Invalid app metadata: {plist}")
    expected = {
        "CFBundleIdentifier": "io.github.caigg188.batteryharbor",
        "CFBundleExecutable": "BatteryHarbor",
        "CFBundlePackageType": "APPL",
        "LSMinimumSystemVersion": MINIMUM,
        "LSUIElement": True,
    }
    for key, value in expected.items():
        if metadata.get(key) != value:
            raise ReleaseError(f"Unexpected {key} in {plist}; expected {value!r}")
    version = metadata.get("CFBundleShortVersionString")
    build = metadata.get("CFBundleVersion")
    if not isinstance(version, str) or not re.fullmatch(r"[0-9]{1,5}(\.[0-9]{1,5}){2}", version):
        raise ReleaseError("CFBundleShortVersionString must contain three numeric version components")
    if not isinstance(build, str) or not re.fullmatch(r"[0-9]{1,10}", build):
        raise ReleaseError("CFBundleVersion must be a numeric build number")

    command("/usr/bin/codesign", "--verify", "--strict", "--all-architectures", bundle)
    architectures = tuple(sorted(command("/usr/bin/xcrun", "lipo", "-archs", binary, capture=True).split()))
    if not architectures or not set(architectures) <= {"arm64", "x86_64"} or len(set(architectures)) != len(architectures):
        raise ReleaseError("Expected an arm64 and/or x86_64 macOS executable")
    if require_ad_hoc and signing_identity is not None:
        raise ReleaseError("require_ad_hoc and signing_identity are mutually exclusive")
    for arch in architectures:
        if require_ad_hoc or signing_identity is not None:
            signature = command("/usr/bin/codesign", "--display", "--verbose=2", "--arch", arch, bundle,
                                capture=True, include_stderr=True)
            lines = signature.splitlines()
            if require_ad_hoc and "Signature=adhoc" not in lines:
                raise ReleaseError(f"Slice {arch} must be signed ad hoc, not with a certificate")
            # A certificate-signed candidate keeps the same designated requirement across
            # rebuilds, which is what keeps the Input Monitoring grant alive on upgrade.
            if signing_identity is not None and f"Authority={signing_identity}" not in lines:
                raise ReleaseError(f"Slice {arch} must be signed with {signing_identity!r}")
        build_info = command("/usr/bin/xcrun", "vtool", "-arch", arch, "-show-build", binary, capture=True)
        if re.findall(r"(?m)^\s*platform\s+(\S+)\s*$", build_info) != ["MACOS"] or \
                re.findall(r"(?m)^\s*minos\s+(\S+)\s*$", build_info) != [MINIMUM]:
            raise ReleaseError(f"Slice {arch} must target macOS {MINIMUM}")

    assets = [(ASSETS, ASSETS / name) for name in ("AppIcon.icns", "MenuBarIcon.png")]
    for root, pattern in ((ASSETS, "DeviceIcons/*.png"), (WALLPAPERS, "Wallpapers/*.heic")):
        matches = sorted(root.glob(pattern))
        if not matches:
            raise ReleaseError(f"Missing source assets: {pattern}")
        assets.extend((root, match) for match in matches)
    for root, asset in assets:
        relative = asset.relative_to(root)
        resource = bundle / "Contents/Resources" / relative
        if not resource.is_file() or resource.stat().st_size == 0 or sha256(resource) != sha256(asset):
            raise ReleaseError(f"Missing or different bundled resource: {relative}")
    if command(binary, "--version", capture=True).strip() != version:
        raise ReleaseError("The executable's --version does not agree with Info.plist")
    return BundleInfo(version=version, build=build, architectures=architectures)


def plist_output(*args: str | Path) -> dict:
    output = command(*args, "-plist", capture=True)
    try:
        result = plistlib.loads(output.encode("utf-8"))
    except (plistlib.InvalidFileException, ExpatError) as error:
        raise ReleaseError("Invalid disk-image property list") from error
    if not isinstance(result, dict):
        raise ReleaseError("Expected a disk-image property list")
    return result


def disk_for(report: dict) -> str | None:
    devices = set()
    for entity in report.get("system-entities", []):
        match = re.fullmatch(r"(/dev/disk[0-9]+)(?:s[0-9]+)*", entity.get("dev-entry", ""))
        if match:
            devices.add(match.group(1))
    if len(devices) > 1:
        raise ReleaseError("The candidate image unexpectedly spans multiple disks")
    return next(iter(devices), None)


def recover_disk(image: Path) -> str | None:
    # A failed or interrupted attach can leave a disk with no mounted partition. Look up
    # only this invocation's private, absolute image path, never a visible volume name.
    reports = plist_output("/usr/bin/hdiutil", "info").get("images", [])
    matches = [report for report in reports
               if (path := report.get("image-path")) and os.path.realpath(path) == str(image)]
    if len(matches) > 1:
        raise ReleaseError("Multiple attachments of the candidate image; not guessing which to detach")
    return disk_for(matches[0]) if matches else None


def verify_mounted_image(image: Path, bundle: Path, info: BundleInfo, staging_dir: Path,
                         signing_identity: str | None = None) -> None:
    # Both the image and the mountpoint belong to this invocation.
    mount = Path(tempfile.mkdtemp(prefix="batteryharbor-mount.", dir=staging_dir))
    disk = None
    try:
        report = plist_output("/usr/bin/hdiutil", "attach", "-mount", "required", "-nobrowse", "-readonly",
                              "-noautoopen", "-mountpoint", mount, image)
        disk = disk_for(report)
        mounted_at = [os.path.realpath(path) for entity in report.get("system-entities", [])
                      if (path := entity.get("mount-point"))]
        if disk is None or mounted_at != [str(mount)]:
            raise ReleaseError("The candidate image did not mount on its private path")
        mounted_app = mount / APP_NAME
        applications = mount / "Applications"
        if not applications.is_symlink() or os.readlink(applications) != "/Applications":
            raise ReleaseError("The image must contain the Applications shortcut")
        if sha256(mounted_app / EXECUTABLE) != sha256(bundle / EXECUTABLE):
            raise ReleaseError("The executable in the mounted image differs from the original")
        if verify_bundle(mounted_app, require_ad_hoc=signing_identity is None,
                         signing_identity=signing_identity) != info:
            raise ReleaseError("The mounted app metadata differs from the original")
    finally:
        if disk is None:
            try:
                disk = recover_disk(image)
            except (ReleaseError, OSError, subprocess.CalledProcessError):
                if not mount.is_mount():
                    raise
        target = disk or (str(mount) if mount.is_mount() else None)
        if target:
            try:
                command("/usr/bin/hdiutil", "detach", target, "-quiet")
            except subprocess.CalledProcessError:
                try:
                    # The first call can fail after unmounting/detaching. Reidentify the
                    # private image so a reused BSD disk number is never force-detached.
                    remaining = recover_disk(image)
                    if remaining and (disk is None or remaining == disk):
                        command("/usr/bin/hdiutil", "detach", remaining, "-quiet", "-force")
                    elif remaining or mount.is_mount():
                        raise ReleaseError("Cannot confirm the active device for this image")
                except (ReleaseError, OSError, subprocess.CalledProcessError) as error:
                    raise ReleaseError(f"Could not detach {target} ({mount}); no candidate was promoted") from error
        # Never recursively clean a mountpoint, even if attach/detach failed.
        try:
            mount.rmdir()
        except FileNotFoundError:
            pass


def promote(pending: Path, candidate: Path) -> None:
    # Both paths are in the same directory. RENAME_EXCL atomically makes the whole artifact
    # visible without overwriting even an empty folder created concurrently.
    if pending.parent != candidate.parent or not pending.is_dir() or pending.is_symlink():
        raise ReleaseError("Candidate promotion requires a staging directory in the output directory")
    rename_exclusive = ctypes.CDLL("/usr/lib/libSystem.B.dylib", use_errno=True).renamex_np
    rename_exclusive.argtypes = (ctypes.c_char_p, ctypes.c_char_p, ctypes.c_uint)
    rename_exclusive.restype = ctypes.c_int
    if rename_exclusive(os.fsencode(pending), os.fsencode(candidate), 0x4) != 0:  # RENAME_EXCL
        error = ctypes.get_errno()
        raise OSError(error, os.strerror(error), candidate)


def create_image(source: Path, scratch: Path, info: BundleInfo) -> Path:
    for attempt in range(2):
        # hdiutil can leave a partial image on failure. Never retry into that path.
        image = scratch / f"attempt-{attempt + 1}" / f"{info.name}.dmg"
        image.parent.mkdir()
        try:
            command("/usr/bin/hdiutil", "create", "-volname", f"BatteryHarbor {info.version} Candidate",
                    "-srcfolder", source, "-fs", "HFS+", "-format", "UDZO", image, capture=True, include_stderr=True)
            return image
        except subprocess.CalledProcessError as error:
            message = error.output or error.stderr or ""
            if message:
                print(message, end="" if message.endswith("\n") else "\n", file=sys.stderr)
            if attempt or "resource busy" not in message.lower():
                raise
            print("hdiutil reported a busy disk; retrying once with a fresh image", file=sys.stderr)
            time.sleep(1)
    raise AssertionError("unreachable")


def package_candidate(bundle: Path, output_dir: Path, staging_dir: Path, image_temp_dir: Path | None = None,
                      signing_identity: str | None = None) -> Path:
    bundle = bundle.resolve(strict=True)
    info = verify_bundle(bundle, require_ad_hoc=signing_identity is None, signing_identity=signing_identity)
    output_dir.mkdir(parents=True, exist_ok=True)
    staging_dir.mkdir(parents=True, exist_ok=True)
    output_dir, staging_dir = output_dir.resolve(), staging_dir.resolve()
    candidate = output_dir / info.name
    if os.path.lexists(candidate):
        raise ReleaseError(f"Candidate already exists: {candidate}. Use a new output directory.")

    with tempfile.TemporaryDirectory(prefix=".batteryharbor-pending.", dir=output_dir) as pending_path:
        pending = Path(pending_path)
        with tempfile.TemporaryDirectory(prefix="batteryharbor-source.", dir=staging_dir) as source_path, \
                tempfile.TemporaryDirectory(prefix="batteryharbor-image.", dir=image_temp_dir) as scratch:
            source = Path(source_path)
            staged_app = source / APP_NAME
            command("/usr/bin/ditto", bundle, staged_app)
            if verify_bundle(staged_app, require_ad_hoc=signing_identity is None,
                             signing_identity=signing_identity) != info:
                raise ReleaseError("The staged app metadata differs from the original")
            (source / "Applications").symlink_to("/Applications")
            temp_image = create_image(source, Path(scratch), info)
            # Verify the very copy that will be delivered, not an image on another volume.
            image = pending / temp_image.name
            shutil.copyfile(temp_image, image)
            command("/usr/bin/hdiutil", "verify", image)
            verify_mounted_image(image, bundle, info, staging_dir, signing_identity)
        checksum = sha256(image)
        (pending / "SHA256SUMS").write_text(f"{checksum}  {image.name}\n", encoding="ascii")
        command("/usr/bin/shasum", "-a", "256", "-c", "SHA256SUMS", cwd=pending)
        promote(pending, candidate)
    return candidate


def interrupt(signum: int, _frame) -> None:
    raise KeyboardInterrupt


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    actions = parser.add_subparsers(dest="action", required=True)
    verify = actions.add_parser("verify-app", help="verify a local app without launching its GUI")
    verify.add_argument("bundle", type=Path)
    verify.add_argument("--require-ad-hoc", action="store_true")
    verify.add_argument("--signing-identity", help="certificate common name the app must be signed with")
    package = actions.add_parser("package", help="stage, verify and publish an immutable local candidate directory")
    package.add_argument("bundle", type=Path)
    package.add_argument("--output-dir", required=True, type=Path)
    package.add_argument("--staging-dir", required=True, type=Path)
    package.add_argument("--image-temp-dir", type=Path)
    package.add_argument("--signing-identity",
                         help="certificate common name; omit for an ad-hoc candidate")
    args = parser.parse_args()
    try:
        if args.action == "verify-app":
            info = verify_bundle(args.bundle.resolve(strict=True), require_ad_hoc=args.require_ad_hoc,
                                 signing_identity=args.signing_identity)
            print(f"Verified app {info.version} ({info.build}), macOS {MINIMUM}+, {', '.join(info.architectures)}")
        else:
            signal.signal(signal.SIGTERM, interrupt)
            candidate = package_candidate(args.bundle, args.output_dir, args.staging_dir, args.image_temp_dir,
                                          args.signing_identity)
            signed = ("ad hoc" if args.signing_identity is None
                      else f"by {args.signing_identity}")
            print(f"Verified {signed} release candidate: {candidate}")
    except KeyboardInterrupt:
        print("BatteryHarbor: candidate operation interrupted", file=sys.stderr)
        return 130
    except (ReleaseError, OSError, plistlib.InvalidFileException, subprocess.CalledProcessError) as error:
        print(f"BatteryHarbor: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
