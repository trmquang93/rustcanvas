import XCTest
@testable import RustCanvasPluginKit

/// What lands on the clipboard from a block the canvas painted: the lines it wrapped must not become line breaks.
final class TextSelectTests: XCTestCase {
    private func run(_ text: String, line: Int, join: String) -> RustCanvasRun {
        RustCanvasRun(text: text, x: 0, y: Double(line) * 20, w: 10, h: 20, size: 16, bold: false, mono: false,
                      color: 0xFF000000, line: line, join: join)
    }

    private lazy var copy = RustCanvasCopy([
        run("Run cargo", line: 0, join: ""), run("test now", line: 1, join: " "), run("and report", line: 2, join: "\n"),
    ])

    func testAWrappedLineCopiesAsASpaceAndARealOneAsALineBreak() {
        XCTAssertEqual(copy.shown, "Run cargo\ntest now\nand report")
        XCTAssertEqual(copy.text(NSRange(location: 0, length: (copy.shown as NSString).length)), "Run cargo test now\nand report")
    }

    func testPartOfItKeepsOnlyTheBreaksInside() {
        XCTAssertEqual(copy.text((copy.shown as NSString).range(of: "cargo\ntest")), "cargo test")
        XCTAssertEqual(copy.text((copy.shown as NSString).range(of: "now")), "now")
    }

    func testARunOnTheSameLineAndAWordCutInTwo() {
        let cut = RustCanvasCopy([run("tiế", line: 0, join: ""), run("ng", line: 1, join: ""), run("việt", line: 1, join: " ")])
        XCTAssertEqual(cut.text(NSRange(location: 0, length: (cut.shown as NSString).length)), "tiếng việt")
    }
}
