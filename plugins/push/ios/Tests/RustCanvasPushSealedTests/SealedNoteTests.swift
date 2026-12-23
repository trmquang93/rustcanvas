import XCTest
@testable import RustCanvasPushSealed

/// The vector was sealed with Node's `chacha20-poly1305` (an independent implementation, the kind a server uses).
final class SealedNoteTests: XCTestCase {
    private let sealed = "CQkJCQkJCQkJCQkJh1uPvpBi4IfnSn1Qr5eJsA5+auNdYinrfNVR4z9yI7n2tUQ7opM8yX8ab0UJsw0XufPVeEt7t/49mIGdwIhOAOzpsZ4DeYkZn90GeL8ODHz+chzxKTYApavZUZ1tSnjJwb0XFmGH5nJ4Q3a1stVO/Su5H+7gR+cN"
    private let key = Data(base64Encoded: "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=")!

    func testOpensWhatAServerSealed() throws {
        let note = try XCTUnwrap(SealedNote.open(sealed, key: key))
        XCTAssertEqual(note["title"] as? String, "shop-app needs you")
        XCTAssertEqual(note["body"] as? String, "publish-build đang chờ 👋")
        XCTAssertEqual((note["data"] as? [String: Any])?["worker"] as? String, "publish-build")
    }

    func testRefusesAWrongKeyAndATamperedNote() {
        XCTAssertNil(SealedNote.open(sealed, key: Data(repeating: 8, count: 32)))
        var bytes = Data(base64Encoded: sealed)!
        bytes[20] ^= 1
        XCTAssertNil(SealedNote.open(bytes.base64EncodedString(), key: key))
        XCTAssertNil(SealedNote.open("not base64", key: key))
        XCTAssertNil(SealedNote.open(sealed, key: Data()))
    }
}
