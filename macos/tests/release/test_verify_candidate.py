"""Offline checks for the verifier shared by normal CI and DMG packaging."""

from pathlib import Path
import plistlib
import tempfile
import unittest
from unittest.mock import patch

from scripts import release_candidate as rc


class VerifyCandidateTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        work = Path(temp.name)
        self.app = work / rc.APP_NAME
        self.assets = work / "Assets"
        self.wallpapers = work / "Sources" / "BatteryHarbor" / "Resources"
        self.info = {
            "CFBundleIdentifier": "io.github.caigg188.batteryharbor",
            "CFBundleExecutable": "BatteryHarbor",
            "CFBundlePackageType": "APPL",
            "CFBundleShortVersionString": "0.9.0",
            "CFBundleVersion": "28",
            "LSMinimumSystemVersion": "14.0",
            "LSUIElement": True,
        }
        self.architectures = "x86_64 arm64"
        self.minimums = {"arm64": "14.0", "x86_64": "14.0"}
        self.signatures = {"arm64": "Signature=adhoc", "x86_64": "Signature=adhoc"}
        self.executable_version = "0.9.0"
        self.architectures_checked = []
        self.version_reads = 0
        binary = self.app / rc.EXECUTABLE
        binary.parent.mkdir(parents=True)
        binary.write_bytes(b"synthetic binary; never executed")
        # Wallpapers moved into the executable target's SwiftPM resources, so the verifier
        # reads them from there while the bundle keeps the flat Contents/Resources layout.
        for name in ("AppIcon.icns", "MenuBarIcon.png", "DeviceIcons/mouse.png"):
            for resource in (self.assets / name, self.app / "Contents/Resources" / name):
                resource.parent.mkdir(parents=True, exist_ok=True)
                resource.write_bytes(name.encode())
        for name in ("Wallpapers/wallpaper-dawn.heic", "Wallpapers/wallpaper-dawn-thumb.heic"):
            for root in (self.wallpapers, self.app / "Contents/Resources"):
                resource = root / name
                resource.parent.mkdir(parents=True, exist_ok=True)
                resource.write_bytes(name.encode())
        with (self.app / "Contents/Info.plist").open("wb") as stream:
            plistlib.dump(self.info, stream)
        for stub in (patch.object(rc, "ASSETS", self.assets),
                     patch.object(rc, "WALLPAPERS", self.wallpapers),
                     patch.object(rc, "command", side_effect=self.command)):
            stub.start()
            self.addCleanup(stub.stop)

    def command(self, *args, capture=False, include_stderr=False, cwd=None):
        if args[:2] == ("/usr/bin/codesign", "--verify"):
            self.assertIn("--all-architectures", args)
            return ""
        if args[:2] == ("/usr/bin/codesign", "--display"):
            return self.signatures[args[args.index("--arch") + 1]] + "\n"
        if args[:2] == ("/usr/bin/xcrun", "lipo"):
            return self.architectures + "\n"
        if args[:2] == ("/usr/bin/xcrun", "vtool"):
            arch = args[args.index("-arch") + 1]
            self.architectures_checked.append(arch)
            return f"  platform MACOS\n  minos {self.minimums[arch]}\n  sdk 26.0\n"
        if args == (self.app / rc.EXECUTABLE, "--version"):
            self.version_reads += 1
            return self.executable_version + "\n"
        self.fail(f"Unexpected command: {args}")

    def testValidatesAllSlicesAndReturnsMetadataWithoutLaunchingGUI(self):
        meta = rc.verify_bundle(self.app, require_ad_hoc=True)
        self.assertEqual(meta, rc.BundleInfo("0.9.0", "28", ("arm64", "x86_64")))
        self.assertEqual(self.architectures_checked, ["arm64", "x86_64"])
        self.assertEqual(self.version_reads, 1)

    def testChecksNonNativeSliceMinimumBeforeRunningVersion(self):
        self.minimums["x86_64"] = "15.0"
        with self.assertRaisesRegex(rc.ReleaseError, "x86_64.*14.0"):
            rc.verify_bundle(self.app, require_ad_hoc=True)
        self.assertEqual(self.version_reads, 0)

    def testRejectsRealCertificateOnAnySliceBeforeRunningVersion(self):
        self.signatures["x86_64"] = "Authority=Developer ID Application: Fixture"
        with self.assertRaisesRegex(rc.ReleaseError, "x86_64.*ad hoc"):
            rc.verify_bundle(self.app, require_ad_hoc=True)
        self.assertEqual(self.version_reads, 0)

    def testRejectsDifferentBundledResourceEvenWhenSignatureCheckPasses(self):
        (self.app / "Contents/Resources/MenuBarIcon.png").write_bytes(b"unexpected icon bytes")
        with self.assertRaisesRegex(rc.ReleaseError, "different bundled resource.*MenuBarIcon"):
            rc.verify_bundle(self.app, require_ad_hoc=True)
        self.assertEqual(self.version_reads, 0)

    def testRejectsVersionMismatch(self):
        self.executable_version = "0.8.0"
        with self.assertRaisesRegex(rc.ReleaseError, "does not agree"):
            rc.verify_bundle(self.app, require_ad_hoc=True)
        self.assertEqual(self.version_reads, 1)


if __name__ == "__main__":
    unittest.main()
