#if canImport(UIKit)
import UIKit
import XCTest
@testable import RustCanvasPluginKit

/// Paste of a picture into a field's text view, on a pasteboard of the test's own.
@MainActor
final class PasteImageTests: XCTestCase {
    private let board = UIPasteboard.withUniqueName()
    private let layer = RustCanvasFieldLayer(frame: CGRect(x: 0, y: 0, width: 300, height: 100))
    private var got: [(String, [UIImage])] = []
    private let paste = #selector(UIResponderStandardEditActions.paste(_:))

    override func tearDown() {
        UIPasteboard.remove(withName: board.name)
        super.tearDown()
    }

    /// The text view the layer makes for a multi-line field `id`.
    private func view(_ id: String) throws -> RustCanvasTextArea {
        layer.takesImages = { $0 == "composer" }
        layer.onPasteImages = { [unowned self] in got.append(($0, $1)) }
        layer.place([RustCanvasField(id: id, text: "", label: "", x: 0, y: 0, w: 300, h: 100, vx: 0, vy: 0, vw: 300, vh: 100,
                                     padX: 0, padY: 0, size: 16, lineHeight: 20, color: 0xFF000000, accent: 0xFF000000,
                                     multiline: true, interactive: true, autocorrect: true, capitalize: true, smartPunctuation: true)])
        let v = try XCTUnwrap(layer.subviews.first?.subviews.first as? RustCanvasTextArea)
        v.pasteboard = board
        return v
    }

    private func picture() -> UIImage {
        UIGraphicsImageRenderer(size: CGSize(width: 8, height: 6)).image { c in
            UIColor.red.setFill()
            c.fill(CGRect(x: 0, y: 0, width: 8, height: 6))
        }
    }

    func testAPictureIsOfferedAndHandedOverNotTyped() throws {
        let v = try view("composer")
        board.image = picture()
        XCTAssertTrue(v.canPerformAction(paste, withSender: nil), "the edit menu offers Paste for a picture")
        v.paste(nil)
        XCTAssertEqual(got.map(\.0), ["composer"])
        XCTAssertEqual(got.first?.1.count, 1)
        XCTAssertEqual(v.text, "")
    }

    func testAFieldThatTakesTextOnlyGetsNoPictures() throws {
        let v = try view("note")
        board.image = picture()
        v.paste(nil)
        XCTAssertTrue(got.isEmpty)
    }

    func testAnItemWithWordsIsText() throws {
        let v = try view("composer")
        board.items = [["public.utf8-plain-text": "a cell", "public.png": picture().pngData()!]]
        v.paste(nil)
        XCTAssertTrue(got.isEmpty, "the rendering a document adds to its words is not a photo")
    }
}
#endif
