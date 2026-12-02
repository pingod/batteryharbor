import XCTest
import CryptoKit
@testable import BatteryHarbor
import BatteryHarborCore

final class UpdateManifestTests: XCTestCase {
    func testBuildNumberIsTheComparisonKey() throws {
        let data = Data(#"""
        {
          "schema": 1,
          "channel": "preview",
          "version": "0.9.2",
          "build": 31,
          "minMacOS": "14.0"
        }
        """#.utf8)
        let manifest = try UpdateManifestDecoder.decode(data)
        XCTAssertTrue(manifest.isNewer(thanBuild: 29))
        XCTAssertFalse(manifest.isNewer(thanBuild: 31))
        XCTAssertFalse(manifest.isNewer(thanBuild: 32))
        XCTAssertTrue(manifest.supportsCurrentMacOS(OperatingSystemVersion(majorVersion: 14, minorVersion: 0, patchVersion: 0)))
        XCTAssertFalse(manifest.supportsCurrentMacOS(OperatingSystemVersion(majorVersion: 13, minorVersion: 6, patchVersion: 0)))
    }

    func testPreviewVersionStillComparesByBuild() throws {
        let data = Data(#"""
        {"schema":1,"channel":"preview","version":"0.9.2-preview","build":31}
        """#.utf8)
        let manifest = try UpdateManifestDecoder.decode(data)
        XCTAssertTrue(manifest.isPreview)
        XCTAssertTrue(manifest.isNewer(thanBuild: 29))
    }

    func testBadSchemaAndMalformedJSONAreRejected() {
        XCTAssertThrowsError(try UpdateManifestDecoder.decode(Data(#"{"schema":2,"channel":"preview","version":"1","build":2}"#.utf8)))
        XCTAssertThrowsError(try UpdateManifestDecoder.decode(Data("not json".utf8)))
    }

    func testEd25519SignatureVerification() throws {
        let key = Curve25519.Signing.PrivateKey()
        let manifest = Data(#"{"schema":1,"channel":"preview","version":"0.9.2","build":31}"#.utf8)
        let signature = try key.signature(for: manifest)
        let publicKey = key.publicKey.rawRepresentation.base64EncodedString()
        XCTAssertTrue(UpdateSignatureVerifier.verify(manifestData: manifest, signature: signature,
                                                     publicKeyBase64: publicKey))
        XCTAssertFalse(UpdateSignatureVerifier.verify(manifestData: manifest + Data([0]),
                                                      signature: signature,
                                                      publicKeyBase64: publicKey))
    }

    func testBundledPreviewManifestHasAValidSignature() throws {
        let root = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .deletingLastPathComponent()
        let manifestURL = root.appendingPathComponent("updates/preview.json")
        let signatureURL = root.appendingPathComponent("updates/preview.json.sig")
        let manifestData = try Data(contentsOf: manifestURL)
        let signature = try UpdateSignatureVerifier.decodeSignature(Data(contentsOf: signatureURL))
        XCTAssertNotNil(signature)
        XCTAssertTrue(UpdateSignatureVerifier.verify(manifestData: manifestData, signature: signature!,
                                                     publicKeyBase64: UpdateConfiguration.publicKeyBase64))
    }
}

@MainActor
final class UpdateStoreTests: XCTestCase {
    func testLocalSignedFeedReportsAnAvailableUpdate() async throws {
        let root = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .deletingLastPathComponent()
        let manifest = root.appendingPathComponent("tests/BatteryHarborTests/Fixtures/update-available.json")
        setenv("BATTERYHARBOR_UPDATE_FEED", manifest.absoluteString, 1)
        defer { unsetenv("BATTERYHARBOR_UPDATE_FEED") }

        let store = UpdateStore()
        await store.checkForUpdates(manual: true)
        XCTAssertEqual(store.phase, .available)
        XCTAssertEqual(store.manifest?.version, "0.9.2")
        XCTAssertTrue(store.hasUpdateBadge)
        XCTAssertTrue(store.promptVisible)
    }

    func testLocalSignedFeedReportsUpToDate() async throws {
        let root = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .deletingLastPathComponent()
        let manifest = root.appendingPathComponent("updates/preview.json")
        setenv("BATTERYHARBOR_UPDATE_FEED", manifest.absoluteString, 1)
        defer { unsetenv("BATTERYHARBOR_UPDATE_FEED") }

        let store = UpdateStore()
        await store.checkForUpdates(manual: true)
        XCTAssertEqual(store.phase, .upToDate)
        XCTAssertNotNil(store.lastCheck)
    }
}
