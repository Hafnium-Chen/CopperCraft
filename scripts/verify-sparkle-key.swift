import CryptoKit
import Foundation

struct SparkleKeyMismatch: Error {}

let args = CommandLine.arguments
let encodedKey = try String(contentsOfFile: args[1], encoding: .utf8)
if let seed = Data(base64Encoded: encodedKey.trimmingCharacters(in: .whitespacesAndNewlines)) {
    let signingKey = try Curve25519.Signing.PrivateKey(rawRepresentation: seed)
    if signingKey.publicKey.rawRepresentation.base64EncodedString() == args[2] {
        exit(EXIT_SUCCESS)
    }
}
throw SparkleKeyMismatch()
