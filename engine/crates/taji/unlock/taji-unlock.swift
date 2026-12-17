// taji-unlock: the macOS half of the vault's device slot, spawned by the
// kernel (engine/crates/taji/src/entitlements/device.rs). A Secure Enclave
// P-256 key gated by Touch ID agrees with a public peer key; SHA-256 of the
// shared secret is the slot's 32-byte secret. Hex lowercase on stdout,
// nothing on stderr.
//
//   check     exit 0 iff a Secure Enclave and Touch ID
//   enroll    stdout: credential, salt, secret
//   derive    stdin: credential, salt (never argv, which `ps` shows);
//             stdout: secret
//
// Exit codes by class: 2 the user or the system cancelled, 4 the device or
// LocalAuthentication cannot ask, 3 derive's handle will not load or agree,
// 1 anything else, malformed input included, which never prompts.

import CryptoKit
import Darwin
import Foundation
import LocalAuthentication

let reason = "unlock your Taji vault"

func hex(_ bytes: some Sequence<UInt8>) -> String {
    bytes.map { String(format: "%02x", $0) }.joined()
}

func unhex(_ text: String) -> Data? {
    let digits = Array(text.utf8)
    guard digits.count % 2 == 0 else { return nil }
    var out = Data(capacity: digits.count / 2)
    for at in stride(from: 0, to: digits.count, by: 2) {
        guard let byte = UInt8(String(decoding: digits[at..<at + 2], as: UTF8.self), radix: 16)
        else { return nil }
        out.append(byte)
    }
    return out
}

/// A LocalAuthentication refusal's class; `other` for any other error.
func refused(_ error: Error, other: Int32) -> Int32 {
    let error = error as NSError
    guard error.domain == LAError.errorDomain else { return other }
    switch LAError.Code(rawValue: error.code) {
    case .userCancel, .systemCancel, .appCancel: return 2
    default: return 4
    }
}

func secret(_ key: SecureEnclave.P256.KeyAgreement.PrivateKey, _ peer: P256.KeyAgreement.PublicKey)
    throws -> String
{
    let shared = try key.sharedSecretFromKeyAgreement(with: peer)
    return shared.withUnsafeBytes { hex(SHA256.hash(data: $0)) }
}

func context() -> LAContext {
    let context = LAContext()
    context.localizedReason = reason
    return context
}

/// The secret is never printed to a terminal.
func asking() {
    if isatty(1) != 0 { exit(1) }
    if !SecureEnclave.isAvailable { exit(4) }
}

func enroll() -> Int32 {
    asking()
    guard
        let access = SecAccessControlCreateWithFlags(
            nil, kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
            [.privateKeyUsage, .biometryCurrentSet], nil)
    else { return 1 }
    do {
        let key = try SecureEnclave.P256.KeyAgreement.PrivateKey(
            compactRepresentable: false, accessControl: access, authenticationContext: context())
        let credential = key.dataRepresentation
        if credential.count > 1023 { return 1 }
        // Only the public half is kept: it is the slot's salt.
        let peer = P256.KeyAgreement.PrivateKey(compactRepresentable: true).publicKey
        guard let salt = peer.compactRepresentation else { return 1 }
        // The agreement is the one touch, and proves the slot derives.
        print(hex(credential))
        print(hex(salt))
        print(try secret(key, peer))
        return 0
    } catch {
        return refused(error, other: 1)
    }
}

func derive() -> Int32 {
    asking()
    // The salt is a peer key: checked in software, before the enclave is asked.
    guard let credential = readLine().flatMap(unhex), !credential.isEmpty,
        let salt = readLine().flatMap(unhex),
        let peer = try? P256.KeyAgreement.PublicKey(compactRepresentation: salt)
    else { return 1 }
    do {
        let key = try SecureEnclave.P256.KeyAgreement.PrivateKey(
            dataRepresentation: credential, authenticationContext: context())
        print(try secret(key, peer))
        return 0
    } catch {
        return refused(error, other: 3)
    }
}

let args = CommandLine.arguments.dropFirst()
switch Array(args) {
case ["check"]:
    let biometric = LAContext().canEvaluatePolicy(
        .deviceOwnerAuthenticationWithBiometrics, error: nil)
    exit(SecureEnclave.isAvailable && biometric ? 0 : 4)
case ["enroll"]:
    exit(enroll())
case ["derive"]:
    exit(derive())
default:
    exit(1)
}
