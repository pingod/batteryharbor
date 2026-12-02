"""Exercise the release transaction without a real app, subprocess, or disk mount."""

from __future__ import annotations

import hashlib
import os
from pathlib import Path
import plistlib
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

from scripts import release_candidate as rc


_APP = "BatteryHarbor.app"
_EXECUTABLE = Path("Contents/MacOS/BatteryHarbor")
_APP_BYTES = b"offline BatteryHarbor executable\x00"
_DMG_BYTES = b"offline BatteryHarbor disk image\x00\xff"
_CANDIDATE = "BatteryHarbor-0.9.0-build28-macos-arm64-candidate"
_DMG = f"{_CANDIDATE}.dmg"
_PREVIOUS_CANDIDATE = "BatteryHarbor-0.9.0-build27-macos-arm64-candidate"
_HDIUTIL = "/usr/bin/hdiutil"
_DISK = "/dev/disk999"


def _checksum_line(data: bytes, name: str) -> str:
    return f"{hashlib.sha256(data).hexdigest()}  {name}\n"


class _OfflineRun:
    def __init__(self, test: unittest.TestCase, root: Path, fault: str | None):
        self.test = test
        self.root = root.resolve()
        self.fault = fault
        self.info = rc.BundleInfo(version="0.9.0", build="28", architectures=("arm64",))
        self.bundle = self.root / "built app" / _APP
        self.output = self.root / "release"
        self.staging = self.root / "staging root"
        self.image_temp = self.root / "image temp"
        self.candidate = self.output / _CANDIDATE
        self.preview = self.output / "BatteryHarbor-0.9.0-preview.dmg"
        self.previous = self.output / _PREVIOUS_CANDIDATE
        self.output.mkdir()
        self.previous.mkdir()
        self.staging.mkdir()
        self.image_temp.mkdir()
        previous_dmg = f"{_PREVIOUS_CANDIDATE}.dmg"
        previous_data = b"published candidate image\x00"
        self.previous_files = {
            self.preview: b"published preview image\xff",
            self.previous / previous_dmg: previous_data,
            self.previous / "SHA256SUMS": _checksum_line(previous_data, previous_dmg).encode("ascii"),
        }
        for path, data in self.previous_files.items():
            path.write_bytes(data)
        binary = self.bundle / _EXECUTABLE
        binary.parent.mkdir(parents=True)
        binary.write_bytes(_APP_BYTES)

        self.events: list[str] = []
        self.hdiutil_calls: list[tuple[str, ...]] = []
        self.source_folder: Path | None = None
        self.verified_image: Path | None = None
        self.mountpoint: Path | None = None
        self.attached = False
        self.created: list[Path] = []

    def package(self) -> Path:
        with mock.patch.object(rc, "command", side_effect=self.command), \
                mock.patch.object(rc, "verify_bundle", side_effect=self.verify_bundle), \
                mock.patch.object(subprocess, "Popen", side_effect=AssertionError("subprocess escaped offline mocks")):
            return rc.package_candidate(self.bundle, self.output, self.staging, image_temp_dir=self.image_temp)

    def assert_not_published(self) -> None:
        self.test.assertFalse(os.path.lexists(self.candidate), "candidate is visible before promotion")

    def assert_output(self, *new: Path) -> None:
        self.test.assertEqual(set(self.output.iterdir()), {self.preview, self.previous, *new})
        self.test.assertEqual(set(self.previous.iterdir()), set(self.previous_files) - {self.preview})
        for path, expected in self.previous_files.items():
            self.test.assertEqual(path.read_bytes(), expected, str(path))

    def assert_complete_candidate(self, directory: Path) -> None:
        self.test.assertEqual({path.name for path in directory.iterdir()}, {_DMG, "SHA256SUMS"})
        dmg = directory / _DMG
        self.test.assertEqual(dmg.read_bytes(), _DMG_BYTES)
        checksum = _checksum_line(_DMG_BYTES, dmg.name).encode("ascii")
        self.test.assertEqual((directory / "SHA256SUMS").read_bytes(), checksum)

    def significant_events(self) -> list[str]:
        return [event for event in self.events if event != "verify staged app"]

    def verify_bundle(self, bundle: Path, *, require_ad_hoc: bool = False,
                      signing_identity: str | None = None) -> rc.BundleInfo:
        self.test.assertIs(require_ad_hoc, True)
        self.test.assertIsNone(signing_identity)
        bundle = self._workspace_path(bundle)
        self.test.assertTrue((bundle / _EXECUTABLE).is_file())
        if bundle == self.bundle:
            event = "verify source app"
        elif self.mountpoint is not None and bundle == self.mountpoint / _APP:
            self.assert_not_published()
            self.test.assertTrue(self.attached)
            event = "verify mounted app"
        else:
            self.test.assertEqual(bundle.name, _APP)
            self.test.assertTrue(bundle.is_relative_to(self.staging))
            event = "verify staged app"
        self.events.append(event)
        if self.fault == event:
            raise rc.ReleaseError("injected mounted app verification failure")
        return self.info

    def command(self, *args: str | Path, capture: bool = False, include_stderr: bool = False,
                cwd: Path | None = None) -> str:
        argv = tuple(os.fspath(arg) for arg in args)
        if argv[0] == "/usr/bin/ditto":
            source, destination = map(self._workspace_path, argv[-2:])
            self.test.assertEqual(source, self.bundle)
            shutil.copytree(source, destination, symlinks=True)
        elif argv[0] == _HDIUTIL:
            self.hdiutil_calls.append(argv)
            self.assert_not_published()
            return self._hdiutil(argv)
        elif argv[0] == "/usr/bin/shasum":
            self.assert_not_published()
            self.test.assertEqual(argv[1:], ("-a", "256", "-c", "SHA256SUMS"))
            self.test.assertFalse(self.attached, "checksum checked while image is still mounted")
            directory = self._workspace_path(cwd)
            self.test.assertEqual(directory / _DMG, self.verified_image)
            self.assert_complete_candidate(directory)
            self._command_event("check checksum", argv)
        else:
            self.test.fail(f"unexpected external command: {argv!r}")
        return ""

    def _workspace_path(self, value: str | Path | None) -> Path:
        if value is None:
            self.test.fail("missing path in offline packaging step")
        path = Path(value)
        self.test.assertTrue(path.is_absolute() and path.resolve().is_relative_to(self.root), str(path))
        return path

    def _command_event(self, event: str, argv: tuple[str, ...]) -> None:
        self.events.append(event)
        if self.fault == event or (self.fault == "both detaches" and event in ("detach", "force detach")):
            raise subprocess.CalledProcessError(1, argv, stderr=f"injected {event} failure")

    def _hdiutil(self, argv: tuple[str, ...]) -> str:
        action = argv[1]
        if action == "create":
            self.source_folder = self._workspace_path(argv[argv.index("-srcfolder") + 1])
            self.test.assertEqual((self.source_folder / _APP / _EXECUTABLE).read_bytes(), _APP_BYTES)
            image = self._workspace_path(argv[-1])
            self.test.assertTrue(image.is_relative_to(self.image_temp))
            self.test.assertEqual(image.suffix, ".dmg")
            self.created.append(image)
            if self.fault == "busy once" and len(self.created) == 1:
                image.write_bytes(b"partial image from failed create")
                self.events.append("create busy")
                raise subprocess.CalledProcessError(1, argv, output="hdiutil: create failed - Resource busy\n")
            image.write_bytes(b"partial image from failed create" if self.fault == "create" else _DMG_BYTES)
            self._command_event("create", argv)
        elif action in ("verify", "attach"):
            images = [arg for arg in argv[2:] if arg.endswith(".dmg")]
            self.test.assertEqual(len(images), 1)
            image = self._workspace_path(images[0])
            self.test.assertEqual(image.read_bytes(), _DMG_BYTES)
            if action == "verify":
                self._command_event("verify image", argv)
                self.verified_image = image
                return ""

            self.test.assertEqual(image, self.verified_image)
            self.test.assertIn("-readonly", argv)
            self.test.assertIn("-plist", argv)
            mount = self._workspace_path(argv[argv.index("-mountpoint") + 1])
            self.test.assertTrue(mount.is_relative_to(self.staging))
            self.test.assertNotEqual(mount, self.staging)
            self.test.assertTrue(mount.is_dir() and not mount.is_symlink())
            self.test.assertEqual(list(mount.iterdir()), [])
            self.test.assertIsNone(self.mountpoint)
            self.mountpoint = mount
            self._command_event("attach", argv)
            if self.fault in ("partial attach", "interrupted attach"):
                # Simulate an image device created without any mounted partition.
                self.attached = True
                if self.fault == "interrupted attach":
                    raise KeyboardInterrupt
                raise subprocess.CalledProcessError(1, argv)
            source = self._workspace_path(self.source_folder)
            shutil.copytree(source, mount, dirs_exist_ok=True, symlinks=True)
            self.attached = True
            if self.fault == "different mounted binary":
                # Keep the original length and timestamps so a shallow comparison cannot pass.
                binary = mount / _APP / _EXECUTABLE
                original_stat = binary.stat()
                binary.write_bytes(_APP_BYTES[:-1] + b"\x01")
                os.utime(binary, ns=(original_stat.st_atime_ns, original_stat.st_mtime_ns))
            return plistlib.dumps({"system-entities": [
                {"dev-entry": _DISK}, {"dev-entry": _DISK + "s1", "mount-point": str(mount)},
            ]}).decode()
        elif action == "info":
            self.events.append("lookup attachment")
            reports = [{"image-path": str(self.root / "unrelated" / _DMG),
                        "system-entities": [{"dev-entry": "/dev/disk988"}]}]
            if self.attached:
                reports.append({"image-path": str(self.verified_image), "system-entities": [{"dev-entry": _DISK}]})
            return plistlib.dumps({"images": reports}).decode()
        elif action == "detach":
            self.test.assertTrue(self.attached)
            mount = self._workspace_path(self.mountpoint)
            self.test.assertEqual(argv[2], _DISK, "Must detach this image, never the unrelated disk")
            self._command_event("force detach" if "-force" in argv else "detach", argv)
            for child in mount.iterdir():
                if child.is_symlink() or not child.is_dir():
                    child.unlink()
                else:
                    shutil.rmtree(child)
            self.attached = False
            if self.fault == "detach already complete":
                # A failure after the device is gone must not force a reused disk number.
                raise subprocess.CalledProcessError(1, argv)
        else:
            self.test.fail(f"unexpected hdiutil action: {argv!r}")
        return ""


class ReleaseCandidateTests(unittest.TestCase):
    def _offline_run(self, fault: str | None = None) -> _OfflineRun:
        scratch = tempfile.TemporaryDirectory(prefix="batteryharbor-offline-test.")
        self.addCleanup(scratch.cleanup)
        return _OfflineRun(self, Path(scratch.name), fault)

    @unittest.skipUnless(sys.platform == "darwin", "production promotion uses Darwin renamex_np")
    def test_publishes_verified_image_and_checksum_together_after_detach(self) -> None:
        for first_detach_fails in (False, True):
            with self.subTest(first_detach_fails=first_detach_fails):
                run = self._offline_run("detach" if first_detach_fails else None)
                self.assertEqual(run.info.name, _CANDIDATE)
                real_promote = rc.promote

                def observe_promotion(pending: Path, candidate: Path) -> None:
                    self.assertEqual(candidate, run.candidate)
                    run.assert_not_published()
                    self.assertFalse(run.attached)
                    self.assertEqual(run.events[-1], "check checksum")
                    self.assertEqual(pending / _DMG, run.verified_image)
                    run.assert_complete_candidate(pending)
                    real_promote(pending, candidate)
                    self.assertFalse(os.path.lexists(pending))
                    run.assert_complete_candidate(candidate)
                    run.events.append("promote")

                with mock.patch.object(rc, "promote", side_effect=observe_promotion) as promotion:
                    self.assertEqual(run.package(), run.candidate)
                promotion.assert_called_once()
                run.assert_output(run.candidate)
                expected_detach = ["detach", "lookup attachment", "force detach"] if first_detach_fails else ["detach"]
                self.assertEqual(run.significant_events(), [
                    "verify source app", "create", "verify image", "attach", "verify mounted app",
                    *expected_detach, "check checksum", "promote",
                ])

    def test_faults_never_publish_or_change_previous_packages(self) -> None:
        mounted = ("create", "verify image", "attach")
        cases = (
            ("create", ("create",)),
            ("verify image", ("create", "verify image")),
            ("attach", (*mounted, "lookup attachment")),
            ("partial attach", (*mounted, "lookup attachment", "detach")),
            ("interrupted attach", (*mounted, "lookup attachment", "detach")),
            ("verify mounted app", (*mounted, "verify mounted app", "detach")),
            ("both detaches", (*mounted, "verify mounted app", "detach", "lookup attachment", "force detach")),
            ("different mounted binary", (*mounted, "detach")),
            ("check checksum", (*mounted, "verify mounted app", "detach", "check checksum")),
        )
        for fault, expected in cases:
            with self.subTest(fault=fault):
                run = self._offline_run(fault)
                with mock.patch.object(rc, "promote", side_effect=AssertionError("promotion after failure")), \
                        self.assertRaises((rc.ReleaseError, subprocess.CalledProcessError, KeyboardInterrupt)):
                    run.package()
                self.assertEqual(run.significant_events(), ["verify source app", *expected])
                run.assert_not_published()
                run.assert_output()
                if fault == "both detaches":
                    self.assertTrue(run.attached)
                    self.assertTrue((run.mountpoint / _APP / _EXECUTABLE).exists(), "Never traverse an attached volume")
                else:
                    self.assertFalse(run.attached)
                    self.assertEqual(list(run.staging.iterdir()), [])

    @unittest.skipUnless(sys.platform == "darwin", "production promotion uses Darwin renamex_np")
    def test_busy_create_retries_once_into_a_fresh_image(self) -> None:
        run = self._offline_run("busy once")
        with mock.patch.object(rc.time, "sleep") as backoff:
            self.assertEqual(run.package(), run.candidate)
        backoff.assert_called_once()
        self.assertEqual(len(set(run.created)), 2)
        self.assertEqual(run.significant_events()[1:3], ["create busy", "create"])
        run.assert_complete_candidate(run.candidate)
        run.assert_output(run.candidate)

    @unittest.skipUnless(sys.platform == "darwin", "production promotion uses Darwin renamex_np")
    def test_does_not_force_a_disk_after_detach_already_finished(self) -> None:
        run = self._offline_run("detach already complete")
        self.assertEqual(run.package(), run.candidate)
        self.assertEqual(run.significant_events()[-3:], ["detach", "lookup attachment", "check checksum"])
        run.assert_output(run.candidate)

    def test_existing_candidate_conflicts_stop_before_hdiutil(self) -> None:
        for kind in ("directory", "file", "symlink", "dangling symlink"):
            with self.subTest(kind=kind):
                run = self._offline_run()
                conflict = run.candidate
                if kind == "directory":
                    conflict.mkdir()
                elif kind == "file":
                    conflict.write_bytes(b"existing candidate entry")
                else:
                    link_target = run.previous if kind == "symlink" else run.root / "missing"
                    conflict.symlink_to(link_target, target_is_directory=True)
                original = conflict.lstat()

                with mock.patch.object(rc, "promote", side_effect=AssertionError("promotion despite conflict")), \
                        self.assertRaises(rc.ReleaseError):
                    run.package()
                self.assertEqual(run.hdiutil_calls, [])
                current = conflict.lstat()
                self.assertEqual((current.st_ino, current.st_mode), (original.st_ino, original.st_mode))
                if kind == "directory":
                    self.assertEqual(list(conflict.iterdir()), [])
                elif kind == "file":
                    self.assertEqual(conflict.read_bytes(), b"existing candidate entry")
                else:
                    self.assertEqual(conflict.readlink(), link_target)
                    self.assertEqual(link_target.exists(), kind == "symlink")
                run.assert_output(conflict)

    @unittest.skipUnless(sys.platform == "darwin", "production promotion uses Darwin renamex_np")
    def test_late_empty_directory_conflict_is_not_overwritten(self) -> None:
        run = self._offline_run()
        real_promote = rc.promote
        competing_inode = None

        def occupy_then_promote(pending: Path, candidate: Path) -> None:
            nonlocal competing_inode
            self.assertEqual(candidate, run.candidate)
            run.assert_not_published()
            run.assert_complete_candidate(pending)
            # An ordinary rename can replace an empty directory. Inject the collision after preflight.
            candidate.mkdir()
            competing_inode = candidate.stat().st_ino
            real_promote(pending, candidate)

        with mock.patch.object(rc, "promote", side_effect=occupy_then_promote) as promotion, \
                self.assertRaises((rc.ReleaseError, FileExistsError)):
            run.package()
        promotion.assert_called_once()
        self.assertEqual(run.candidate.stat().st_ino, competing_inode)
        self.assertEqual(list(run.candidate.iterdir()), [])
        run.assert_output(run.candidate)
