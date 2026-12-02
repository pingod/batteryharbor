#!/usr/bin/env swift
// Signs a channel manifest with the Ed25519 key used by BatteryHarbor's updater.
//
//   swift scripts/sign_update_manifest.swift updates/preview.json /secure/preview.ed25519
//
// The private key file contains only the base64 raw 32-byte key. Never commit it.
import CryptoKit
import Foundation

let args = CommandLine.arguments
guard args.count == 3 else {
    fputs("usage: sign_update_manifest <manifest.json> <private-key-base64-file>\n", stderr)
    exit(64)
}
let manifestURL = URL(fileURLWithPath: args[1])
let keyURL = URL(fileURLWithPath: args[2])
do {
    let data = try Data(contentsOf: manifestURL)
    let keyText = try String(contentsOf: keyURL, encoding: .utf8)
        .trimmingCharacters(in: .whitespacesAndNewlines)
    guard let keyData = Data(base64Encoded: keyText) else {
        fputs("private key is not base64\n", stderr)
        exit(65)
    }
    let key = try Curve25519.Signing.PrivateKey(rawRepresentation: keyData)
    let signature = try key.signature(for: data)
    let output = manifestURL.appendingPathExtension("sig")
    try (signature.base64EncodedString() + "\n").write(to: output, atomically: true, encoding: .utf8)
    print("signed \(manifestURL.path) -> \(output.path)")
} catch {
    fputs("signing failed: \(error.localizedDescription)\n", stderr)
    exit(1)
}
