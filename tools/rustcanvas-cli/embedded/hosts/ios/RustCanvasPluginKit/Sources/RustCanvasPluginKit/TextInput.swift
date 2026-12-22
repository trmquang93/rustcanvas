import Foundation

/// The focused Rust text field as the keyboard sees it. `selection` counts UTF-16 units; length 0 is a caret.
public struct RustCanvasEditor: Equatable {
    public var field: String
    public var text: String
    public var selection: NSRange

    public init(field: String, text: String, selection: NSRange) {
        self.field = field
        self.text = text
        self.selection = selection
    }
}

/// The copy of the focused field that the keyboard edits. An input method rewrites text it has already put in the
/// field (Telex: "duoc" + "w" + "j" is "được"), so it needs the text, the selection and the part it is still composing
/// (`marked`). Rust owns the text: every edit goes to `onEdit`, which answers with what the field holds now.
public final class RustCanvasTextModel {
    public private(set) var editor = RustCanvasEditor(field: "", text: "", selection: NSRange(location: 0, length: 0))
    /// The text being composed. It is in `editor.text` (and in Rust) like any other text.
    public private(set) var marked: NSRange?
    /// Sends an edit to Rust and returns the field afterwards (nil: it lost the focus).
    public var onEdit: (RustCanvasEditor) -> RustCanvasEditor? = { $0 }
    /// The Return key.
    public var onReturn: () -> Void = {}
    /// Around a change the keyboard did not make (a tap moved the caret, the app cleared the field): the view tells the keyboard.
    public var willChange: () -> Void = {}
    public var didChange: () -> Void = {}

    public init() {}

    private var text: NSString { editor.text as NSString }
    public var length: Int { text.length }

    public func substring(_ range: NSRange) -> String { text.substring(with: clamp(range)) }

    /// What the field holds now, from Rust. A change the keyboard did not make ends the composition.
    public func adopt(_ now: RustCanvasEditor?) {
        let now = now ?? RustCanvasEditor(field: "", text: "", selection: NSRange(location: 0, length: 0))
        guard now != editor else { return }
        willChange()
        editor = now
        marked = nil
        didChange()
    }

    public func insert(_ new: String) {
        if new == "\n" {
            marked = nil
            onReturn()
        } else {
            replace(marked ?? editor.selection, with: new)
        }
    }

    /// `selected` is inside `new`. An empty `new` removes the composed text.
    public func setMarked(_ new: String, selected: NSRange) {
        let at = clamp(marked ?? editor.selection)
        let count = (new as NSString).length
        let start = min(selected.location, count)
        edit(at, new, select: NSRange(location: at.location + start, length: min(selected.length, count - start)),
             mark: count == 0 ? nil : NSRange(location: at.location, length: count))
    }

    public func unmark() { marked = nil }

    public func replace(_ range: NSRange, with new: String) {
        let range = clamp(range)
        edit(range, new, select: NSRange(location: range.location + (new as NSString).length, length: 0), mark: nil)
    }

    public func deleteBackward() {
        var range = editor.selection
        if range.length == 0 {
            guard range.location > 0 else { return }
            range = text.rangeOfComposedCharacterSequence(at: range.location - 1)
        }
        // Inside the composed text the composition goes on with one character less.
        var rest: NSRange?
        if let m = marked, NSIntersectionRange(m, range) == range, m.length > range.length {
            rest = NSRange(location: m.location, length: m.length - range.length)
        }
        edit(range, "", select: NSRange(location: range.location, length: 0), mark: rest)
    }

    public func select(_ range: NSRange) {
        let range = clamp(range)
        guard range != editor.selection else { return }
        send(RustCanvasEditor(field: editor.field, text: editor.text, selection: range), mark: marked)
    }

    private func edit(_ range: NSRange, _ new: String, select: NSRange, mark: NSRange?) {
        send(RustCanvasEditor(field: editor.field, text: text.replacingCharacters(in: range, with: new), selection: select), mark: mark)
    }

    private func send(_ next: RustCanvasEditor, mark: NSRange?) {
        editor = next
        marked = mark
        adopt(onEdit(next))  // nothing to do unless the app kept something else
    }

    private func clamp(_ r: NSRange) -> NSRange {
        let start = min(max(r.location, 0), length)
        return NSRange(location: start, length: min(max(r.length, 0), length - start))
    }
}

#if canImport(UIKit)
import UIKit

/// An invisible view that is first responder while a Rust text field has focus: the system keyboard (Telex, VNI, Pinyin,
/// dictation, hardware keys) edits `model`. It draws nothing: Rust paints the text, the caret and the selection.
public final class RustCanvasTextInputView: UIView, UITextInput {
    public let model: RustCanvasTextModel

    public init(model: RustCanvasTextModel) {
        self.model = model
        super.init(frame: .zero)
        model.willChange = { [weak self] in self?.inputDelegate?.textWillChange(self); self?.inputDelegate?.selectionWillChange(self) }
        model.didChange = { [weak self] in self?.inputDelegate?.selectionDidChange(self); self?.inputDelegate?.textDidChange(self) }
    }

    @available(*, unavailable) required init?(coder: NSCoder) { fatalError("init(coder:)") }

    public override var canBecomeFirstResponder: Bool { true }

    // The keyboard styling is plain: Rust draws the text, so corrections underlined by the system would have no place.
    public var autocorrectionType: UITextAutocorrectionType = .no
    public var autocapitalizationType: UITextAutocapitalizationType = .sentences
    public var spellCheckingType: UITextSpellCheckingType = .no
    public var smartQuotesType: UITextSmartQuotesType = .no
    public var smartDashesType: UITextSmartDashesType = .no
    public var keyboardType: UIKeyboardType = .default
    public var returnKeyType: UIReturnKeyType = .default

    // UIKeyInput
    public var hasText: Bool { model.length > 0 }
    public func insertText(_ text: String) { model.insert(text) }
    public func deleteBackward() { model.deleteBackward() }

    // Text and selection
    private final class Position: UITextPosition {
        let at: Int
        init(_ at: Int) { self.at = at }
    }

    private final class Span: UITextRange {
        let range: NSRange
        init(_ range: NSRange) { self.range = range }
        override var start: UITextPosition { Position(range.location) }
        override var end: UITextPosition { Position(range.location + range.length) }
        override var isEmpty: Bool { range.length == 0 }
    }

    private func at(_ p: UITextPosition) -> Int { (p as? Position)?.at ?? 0 }
    private func range(_ r: UITextRange) -> NSRange { (r as? Span)?.range ?? NSRange(location: 0, length: 0) }

    public func text(in range: UITextRange) -> String? { model.substring(self.range(range)) }
    public func replace(_ range: UITextRange, withText text: String) { model.replace(self.range(range), with: text) }

    public var selectedTextRange: UITextRange? {
        get { Span(model.editor.selection) }
        set { if let newValue { model.select(range(newValue)) } }
    }

    public var markedTextRange: UITextRange? { model.marked.map(Span.init) }
    public var markedTextStyle: [NSAttributedString.Key: Any]?
    public func setMarkedText(_ markedText: String?, selectedRange: NSRange) { model.setMarked(markedText ?? "", selected: selectedRange) }
    public func unmarkText() { model.unmark() }

    public var beginningOfDocument: UITextPosition { Position(0) }
    public var endOfDocument: UITextPosition { Position(model.length) }

    public func textRange(from: UITextPosition, to: UITextPosition) -> UITextRange? {
        let (a, b) = (min(at(from), at(to)), max(at(from), at(to)))
        return Span(NSRange(location: a, length: b - a))
    }

    public func position(from position: UITextPosition, offset: Int) -> UITextPosition? {
        let to = at(position) + offset
        return (0...model.length).contains(to) ? Position(to) : nil
    }

    public func position(from position: UITextPosition, in direction: UITextLayoutDirection, offset: Int) -> UITextPosition? {
        self.position(from: position, offset: direction == .left || direction == .up ? -offset : offset)
    }

    public func compare(_ position: UITextPosition, to other: UITextPosition) -> ComparisonResult {
        at(position) == at(other) ? .orderedSame : at(position) < at(other) ? .orderedAscending : .orderedDescending
    }

    public func offset(from: UITextPosition, to: UITextPosition) -> Int { at(to) - at(from) }

    public weak var inputDelegate: UITextInputDelegate?
    public private(set) lazy var tokenizer: UITextInputTokenizer = UITextInputStringTokenizer(textInput: self)

    // Geometry: the text is on the canvas, not in this view. Rust handles taps, so the system only asks for these to place its own panels.
    public func position(within range: UITextRange, farthestIn direction: UITextLayoutDirection) -> UITextPosition? {
        direction == .left || direction == .up ? range.start : range.end
    }

    public func characterRange(byExtending position: UITextPosition, in direction: UITextLayoutDirection) -> UITextRange? {
        direction == .left || direction == .up ? textRange(from: beginningOfDocument, to: position) : textRange(from: position, to: endOfDocument)
    }

    public func baseWritingDirection(for position: UITextPosition, in direction: UITextStorageDirection) -> NSWritingDirection { .natural }
    public func setBaseWritingDirection(_ writingDirection: NSWritingDirection, for range: UITextRange) {}
    public func firstRect(for range: UITextRange) -> CGRect { bounds }
    public func caretRect(for position: UITextPosition) -> CGRect { bounds }
    public func selectionRects(for range: UITextRange) -> [UITextSelectionRect] { [] }
    public func closestPosition(to point: CGPoint) -> UITextPosition? { Position(model.editor.selection.location) }
    public func closestPosition(to point: CGPoint, within range: UITextRange) -> UITextPosition? { closestPosition(to: point) }
    public func characterRange(at point: CGPoint) -> UITextRange? { nil }
}
#endif
