import XCTest
@testable import RustCanvasPluginKit

final class TextFieldsTests: XCTestCase {
    /// A repaint hands the view Rust's old text while the keyboard holds a newer one: nothing may be undone.
    func testARepaintDoesNotTakeBackWhatIsNotReported() {
        var sync = RustCanvasFieldSync(text: "Vie")
        let change = sync.fromRust("Vie")
        XCTAssertNil(change.text)
        XCTAssertNil(change.selection)
    }

    func testOnlyWhatTheViewChangedGoesToRust() {
        var sync = RustCanvasFieldSync()
        XCTAssertTrue(sync.fromView("a", NSRange(location: 1, length: 0)))
        XCTAssertFalse(sync.fromView("a", NSRange(location: 1, length: 0)))
        XCTAssertTrue(sync.fromView("a", NSRange(location: 0, length: 0)), "the cursor moved")
    }

    func testDecomposedVietnameseIsAChange() {
        var sync = RustCanvasFieldSync(text: "\u{1EC7}")
        XCTAssertTrue(sync.fromView("e\u{323}\u{302}", NSRange(location: 3, length: 0)), "Rust counts bytes")
    }

    func testWhatRustChangedGoesToTheView() {
        var sync = RustCanvasFieldSync(text: "hello")
        let sent = sync.fromRust("", NSRange(location: 0, length: 0))
        XCTAssertEqual(sent.text, "")
        XCTAssertEqual(sent.selection, NSRange(location: 0, length: 0))
    }

    func testALineBreakIsAnInsertion() {
        let add = RustCanvasFieldSync.insertion(from: "ab", to: "a\nb")
        XCTAssertEqual(add?.at, 1)
        XCTAssertEqual(add?.text, "\n")
        XCTAssertNil(RustCanvasFieldSync.insertion(from: "ab", to: ""))
        XCTAssertNil(RustCanvasFieldSync.insertion(from: "ab", to: "xyz"))
    }

    func testAnInsertionNeverSplitsAnEmoji() {
        // the two share their first UTF-16 unit
        let add = RustCanvasFieldSync.insertion(from: "😀", to: "😁😀")
        XCTAssertEqual(add?.at, 0)
        XCTAssertEqual(add?.text, "😁")
    }
}
