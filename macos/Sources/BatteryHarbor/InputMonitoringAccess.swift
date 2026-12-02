import Foundation
import Security

/// The parts of the Input Monitoring grant that live outside this process: which signature
/// the system currently has a record for, and the one destructive repair the app can offer.
enum InputMonitoringAccess {
    static let bundleID = Bundle.main.bundleIdentifier ?? "io.github.caigg188.batteryharbor"

    /// A `CODE_SIGN_IDENTITY=-` build is signed ad hoc, and its signature changes whenever the
    /// binary does. Every grant taken on such a build therefore stops applying at the next
    /// build, which is worth saying out loud in diagnostics.
    static var isAdHocSigned: Bool {
        var code: SecStaticCode?
        guard SecStaticCodeCreateWithPath(Bundle.main.bundleURL as CFURL, [], &code) == errSecSuccess,
              let code else { return false }
        var information: CFDictionary?
        guard SecCodeCopySigningInformation(code, SecCSFlags(rawValue: UInt32(kSecCSSigningInformation)),
                                             &information) == errSecSuccess,
              let flags = (information as? [String: Any])?[kSecCodeInfoFlags as String] as? NSNumber
        else { return false }
        return SecCodeSignatureFlags(rawValue: flags.uint32Value).contains(.adhoc)
    }

    /// Drops this bundle's Input Monitoring record so the next request describes the build
    /// that is running now. Scoped to our own identifier — never another app's grant.
    @discardableResult
    static func reset(identifier: String = bundleID) -> Bool {
        let tool = Process()
        tool.executableURL = URL(fileURLWithPath: "/usr/bin/tccutil")
        tool.arguments = ["reset", "ListenEvent", identifier]
        tool.standardOutput = FileHandle.nullDevice
        tool.standardError = FileHandle.nullDevice
        do { try tool.run() } catch { return false }
        tool.waitUntilExit()
        return tool.terminationStatus == 0
    }
}