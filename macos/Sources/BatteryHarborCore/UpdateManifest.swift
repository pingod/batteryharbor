import Foundation
import CryptoKit

/// A signed, static description of one available release. The app never talks to the
/// GitHub API; it fetches this small JSON file plus a detached Ed25519 signature, then
/// downloads the ZIP referenced here only after the signature and the ZIP hash match.
public struct UpdateManifest: Codable, Equatable, Sendable {
    public struct Download: Codable, Equatable, Sendable {
        public let url: String
        public let size: Int64
        public let sha256: String

        public init(url: String, size: Int64, sha256: String) {
            self.url = url
            self.size = size
            self.sha256 = sha256
        }
    }

    public struct Notes: Codable, Equatable, Sendable {
        public let title: String
        public let highlights: [String]
        public let url: String?

        public init(title: String, highlights: [String], url: String? = nil) {
            self.title = title
            self.highlights = highlights
            self.url = url
        }
    }

    public let schema: Int
    public let channel: String
    public let version: String
    public let build: Int
    public let minMacOS: String?
    public let publishedAt: String?
    public let download: Download?
    public let notes: Notes?

    public init(schema: Int = 1, channel: String, version: String, build: Int,
                minMacOS: String? = nil, publishedAt: String? = nil,
                download: Download? = nil, notes: Notes? = nil) {
        self.schema = schema
        self.channel = channel
        self.version = version
        self.build = build
        self.minMacOS = minMacOS
        self.publishedAt = publishedAt
        self.download = download
        self.notes = notes
    }

    public var displayVersion: String { version }
    public var isPreview: Bool { channel == "preview" || version.contains("-") }

    /// Build number is the comparison key. Version strings are for display and release tags;
    /// comparing "0.9.2-preview" with "0.9.2" as strings would produce the wrong answer.
    public func isNewer(thanBuild currentBuild: Int) -> Bool { build > currentBuild }

    public func minimumSystemVersion() -> OperatingSystemVersion? {
        guard let minMacOS else { return nil }
        let parts = minMacOS.split(separator: ".").compactMap { Int($0) }
        guard parts.count >= 2 else { return nil }
        return OperatingSystemVersion(majorVersion: parts[0], minorVersion: parts[1],
                                      patchVersion: parts.count > 2 ? parts[2] : 0)
    }

    public func supportsCurrentMacOS(_ version: OperatingSystemVersion = ProcessInfo.processInfo.operatingSystemVersion) -> Bool {
        guard let minimum = minimumSystemVersion() else { return true }
        if version.majorVersion != minimum.majorVersion { return version.majorVersion > minimum.majorVersion }
        if version.minorVersion != minimum.minorVersion { return version.minorVersion > minimum.minorVersion }
        return version.patchVersion >= minimum.patchVersion
    }
}

public enum UpdateManifestError: LocalizedError, Equatable {
    case unsupportedSchema(Int)
    case invalidBuild
    case missingDownload
    case malformedJSON

    public var errorDescription: String? {
        switch self {
        case .unsupportedSchema(let schema):
            return "更新清单版本 \(schema) 不受支持。"
        case .invalidBuild:
            return "更新清单缺少有效的 build 号。"
        case .missingDownload:
            return "更新清单中没有可下载的安装包。"
        case .malformedJSON:
            return "更新清单格式不正确。"
        }
    }
}

public enum UpdateManifestDecoder {
    public static func decode(_ data: Data) throws -> UpdateManifest {
        do {
            let manifest = try JSONDecoder().decode(UpdateManifest.self, from: data)
            guard manifest.schema == 1 else { throw UpdateManifestError.unsupportedSchema(manifest.schema) }
            guard manifest.build > 0 else { throw UpdateManifestError.invalidBuild }
            return manifest
        } catch let error as UpdateManifestError {
            throw error
        } catch {
            throw UpdateManifestError.malformedJSON
        }
    }
}

/// Ed25519 verification for the detached `.sig` published next to each channel manifest.
public enum UpdateSignatureVerifier {
    public static func verify(manifestData: Data, signature: Data,
                              publicKeyBase64: String) -> Bool {
        guard let keyData = Data(base64Encoded: publicKeyBase64,
                                 options: .ignoreUnknownCharacters),
              let key = try? Curve25519.Signing.PublicKey(rawRepresentation: keyData)
        else { return false }
        return key.isValidSignature(signature, for: manifestData)
    }

    public static func decodeSignature(_ data: Data) -> Data? {
        guard let text = String(data: data, encoding: .utf8) else { return nil }
        return Data(base64Encoded: text, options: .ignoreUnknownCharacters)
    }
}
