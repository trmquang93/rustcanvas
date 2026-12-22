import XCTest
@testable import RustCanvasPluginKit

/// What iOS keyboards do to a field, replayed on the model behind `RustCanvasTextInputView`. `rust` stands for the field in Rust.
final class TextInputTests: XCTestCase {
    private var rust = RustCanvasEditor(field: "note", text: "", selection: NSRange(location: 0, length: 0))
    private var model = RustCanvasTextModel()
    private var notified = 0
    private var returns = 0

    override func setUp() {
        rust = RustCanvasEditor(field: "note", text: "", selection: NSRange(location: 0, length: 0))
        (notified, returns) = (0, 0)
        model = RustCanvasTextModel()
        model.onEdit = { [unowned self] in rust = $0; return rust }
        model.onReturn = { [unowned self] in returns += 1 }
        model.adopt(rust)
        model.didChange = { [unowned self] in notified += 1 }
    }

    private func start(_ text: String, caret: Int) {
        rust = RustCanvasEditor(field: "note", text: text, selection: NSRange(location: caret, length: 0))
        model.adopt(rust)
        notified = 0
    }

    /// A keyboard that shows each state of the word as marked text and confirms it at the end.
    private func compose(_ states: [String]) {
        for s in states { model.setMarked(s, selected: NSRange(location: (s as NSString).length, length: 0)) }
        model.unmark()
    }

    func testMarkedTelexWordsAtTheEndAndInTheMiddle() {
        compose(["d", "du", "duo", "duoc", "đuoc", "đươc", "được"])
        XCTAssertEqual(rust.text, "được")
        start("Đi  nhé 👍🏽", caret: 3)
        compose(["n", "ng", "ngh", "nghi", "nghie", "nghiê", "nghiên", "nghiêng"])
        XCTAssertEqual(rust.text, "Đi nghiêng nhé 👍🏽")
        XCTAssertEqual(rust.selection, NSRange(location: 10, length: 0))
        XCTAssertNil(model.marked)
        XCTAssertEqual(notified, 0, "the keyboard is not told about its own edits")
    }

    /// The other style: read what is before the caret, delete it, insert the new form.
    func testDeleteAndInsertStyleTouchesOnlyTheWord() {
        start("Đi duong nhé", caret: 8)
        for _ in 0..<5 { model.deleteBackward() }
        model.insert("đường")
        XCTAssertEqual(rust.text, "Đi đường nhé")
        XCTAssertEqual(rust.selection.location, 8)
    }

    func testReplaceRangeStyle() {
        start("Đi duoc nhé", caret: 7)
        model.replace(NSRange(location: 3, length: 4), with: "được")
        XCTAssertEqual(rust.text, "Đi được nhé")
    }

    func testBackspaceTakesOneWholeCharacter() {
        start("e\u{302}\u{301}👍🏽", caret: 7)
        model.deleteBackward()
        XCTAssertEqual(rust.text, "e\u{302}\u{301}")
        model.deleteBackward()
        XCTAssertEqual(rust.text, "")
        model.deleteBackward()
        XCTAssertEqual(rust.text, "")
    }

    func testBackspaceInsideAWordBeingComposedKeepsComposing() {
        model.setMarked("đươ", selected: NSRange(location: 3, length: 0))
        model.deleteBackward()
        XCTAssertEqual(model.marked, NSRange(location: 0, length: 2))
        model.setMarked("đi", selected: NSRange(location: 2, length: 0))
        XCTAssertEqual(rust.text, "đi")
    }

    func testAChangeFromTheAppEndsTheCompositionAndTellsTheKeyboard() {
        model.setMarked("duo", selected: NSRange(location: 3, length: 0))
        rust = RustCanvasEditor(field: "note", text: "", selection: NSRange(location: 0, length: 0))  // the message was sent
        model.adopt(rust)
        XCTAssertNil(model.marked)
        XCTAssertEqual(notified, 1)
        model.insert("c")
        XCTAssertEqual(rust.text, "c", "nothing of the old word comes back")
    }

    func testTheAppHasTheLastWord() {
        model.onEdit = { [unowned self] in rust = $0; rust.text = String($0.text.prefix(3)); rust.selection.location = min(3, $0.selection.location); return rust }
        for c in ["a", "b", "c", "d"] { model.insert(c) }
        XCTAssertEqual(model.editor.text, "abc")
        XCTAssertEqual(notified, 1)
    }

    func testReturnIsAKeyAndEndsTheComposition() {
        model.setMarked("đi", selected: NSRange(location: 2, length: 0))
        model.insert("\n")
        XCTAssertEqual(returns, 1)
        XCTAssertNil(model.marked)
        XCTAssertEqual(rust.text, "đi")
    }
}
