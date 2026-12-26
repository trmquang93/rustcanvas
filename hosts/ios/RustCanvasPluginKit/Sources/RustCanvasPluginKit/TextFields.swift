import Foundation

/// One Rust text field the host shows as a real platform view (Rust `HostField`), in points: the field
/// (`x/y/w/h`; the text starts `padX`, `padY` inside it) and the part of it on screen (`vx/vy/vw/vh`).
public struct RustCanvasField: Equatable {
    public var id: String
    public var text: String
    /// The accessibility label.
    public var label: String
    public var x: Double, y: Double, w: Double, h: Double
    public var vx: Double, vy: Double, vw: Double, vh: Double
    public var padX: Double, padY: Double
    public var size: Double, lineHeight: Double
    /// ARGB.
    public var color: UInt32, accent: UInt32
    public var multiline: Bool
    /// False: the canvas keeps the touches.
    public var interactive: Bool
    public var autocorrect: Bool, capitalize: Bool, smartPunctuation: Bool

    public init(id: String, text: String, label: String, x: Double, y: Double, w: Double, h: Double,
                vx: Double, vy: Double, vw: Double, vh: Double, padX: Double, padY: Double,
                size: Double, lineHeight: Double, color: UInt32, accent: UInt32, multiline: Bool, interactive: Bool,
                autocorrect: Bool, capitalize: Bool, smartPunctuation: Bool) {
        self.id = id; self.text = text; self.label = label
        self.x = x; self.y = y; self.w = w; self.h = h
        self.vx = vx; self.vy = vy; self.vw = vw; self.vh = vh
        self.padX = padX; self.padY = padY; self.size = size; self.lineHeight = lineHeight
        self.color = color; self.accent = accent; self.multiline = multiline; self.interactive = interactive
        self.autocorrect = autocorrect; self.capitalize = capitalize; self.smartPunctuation = smartPunctuation
    }
}

/// What a field view and Rust last agreed on. Only what one side changed since then goes to the other, so a
/// repaint never takes back what the keyboard has typed and not reported yet.
public struct RustCanvasFieldSync: Equatable {
    public private(set) var text: String
    public private(set) var selection: NSRange?

    public init(text: String = "") { self.text = text }

    /// The view holds this now. True: Rust has to hear it.
    public mutating func fromView(_ new: String, _ selected: NSRange) -> Bool {
        // `==` on String treats composed and decomposed Vietnamese alike, and Rust counts bytes: compare units.
        if (new as NSString).isEqual(to: text), selected == selection { return false }
        text = new
        selection = selected
        return true
    }

    /// Rust holds this now: what the view has to take (nil: nothing).
    public mutating func fromRust(_ new: String, _ selected: NSRange? = nil) -> (text: String?, selection: NSRange?) {
        var out: (text: String?, selection: NSRange?) = (nil, nil)
        if !(new as NSString).isEqual(to: text) {
            text = new
            out.text = new
            out.selection = selected
            selection = selected
        } else if let selected, selected != selection {
            selection = selected
            out.selection = selected
        }
        return out
    }

    /// Where `old` and `new` differ, as one insertion into `old` (nil: the change is more than that).
    public static func insertion(from old: String, to new: String) -> (at: Int, text: String)? {
        let (a, b) = (old as NSString, new as NSString)
        guard b.length > a.length else { return nil }
        var head = 0
        while head < a.length, a.character(at: head) == b.character(at: head) { head += 1 }
        // never between the two units of one character
        if head > 0, UTF16.isLeadSurrogate(a.character(at: head - 1)) { head -= 1 }
        let count = b.length - a.length
        guard a.substring(from: head) == b.substring(from: head + count) else { return nil }
        return (head, b.substring(with: NSRange(location: head, length: count)))
    }
}

#if canImport(UIKit)
import UIKit
import UniformTypeIdentifiers

/// The platform text views of the fields, above the canvas: a `UITextView` for a multi-line field, a
/// `UITextField` for a single line. The system does everything a text view does (QuickType and autocorrect,
/// input methods, the loupe and cursor drag, the space-bar trackpad, selection handles, the edit menu,
/// dictation, scrolling); Rust still owns the text and the layout. The host mounts it above the canvas, calls
/// `place` with each frame's fields, `adopt` when `editorRev` moves and `focus` when it syncs.
public final class RustCanvasFieldLayer: UIView {
    /// The canvas's font at a size, so the view's text sits where Rust measured it.
    public var font: (CGFloat) -> UIFont = { .systemFont(ofSize: $0) }
    /// A view took the keyboard / gave it up on its own.
    public var onFocus: (String) -> Void = { _ in }
    public var onBlur: (String) -> Void = { _ in }
    /// The user changed the text or the selection; answers with what Rust holds now.
    public var onEdit: (RustCanvasEditor) -> RustCanvasEditor? = { _ in nil }
    /// The Return key.
    public var onReturn: () -> Void = {}
    /// The multi-line fields whose Paste also takes pictures from the pasteboard (the edit menu, the keyboard, ⌘V).
    public var takesImages: (String) -> Bool = { _ in false }
    /// Pictures pasted into such a field: they come here, not into its text.
    public var onPasteImages: (String, [UIImage]) -> Void = { _, _ in }

    private var cells: [String: Cell] = [:]
    private var wanted: String?
    private var returnKey: UIReturnKeyType = .default

    public override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .clear
        isOpaque = false
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    /// Empty space belongs to the canvas below: only the fields themselves take touches.
    public override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        let v = super.hitTest(point, with: event)
        return v === self ? nil : v
    }

    /// Is field `id` one of these views?
    public func shows(_ id: String) -> Bool { cells[id] != nil }

    public func place(_ fields: [RustCanvasField]) {
        var seen = Set<String>()
        var new = false
        for f in fields {
            var cell = cells[f.id]
            if let c = cell, c.multiline != f.multiline { drop(f.id); cell = nil }
            let c = cell ?? make(f)
            if cell == nil { new = true }
            seen.insert(f.id)
            c.update(f, font: font(CGFloat(f.size)), returnKey: returnKey)
        }
        for (id, c) in cells where !seen.contains(id) {
            // Covered or leaving: the canvas paints it. A view that has the keyboard keeps it, unseen.
            if c.input.isFirstResponder {
                c.clip.alpha = 0
                c.clip.isUserInteractionEnabled = false
                c.last = nil
            } else {
                drop(id)
            }
        }
        if new { settle() }
    }

    /// Rust's focus is now `id` (nil: none). Its view takes the keyboard, now or when it is placed.
    public func focus(_ id: String?, returnKey: UIReturnKeyType) {
        if returnKey != self.returnKey {
            self.returnKey = returnKey
            for c in cells.values { c.setReturnKey(returnKey) }
        }
        if id != wanted {
            wanted = id
            settle()
        }
    }

    /// The focused field as Rust holds it.
    public func adopt(_ editor: RustCanvasEditor?) {
        guard let editor, let c = cells[editor.field] else { return }
        c.take(editor.text, editor.selection)
    }

    /// Moves the keyboard to where Rust wants it, outside the current layout or draw pass.
    private func settle() {
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            if let id = self.wanted, let c = self.cells[id] {
                if !c.input.isFirstResponder { _ = c.input.becomeFirstResponder() }
            } else if self.wanted == nil {
                for c in self.cells.values where c.input.isFirstResponder {
                    c.silent = true
                    _ = c.input.resignFirstResponder()
                    c.silent = false
                }
            }
        }
    }

    private func make(_ f: RustCanvasField) -> Cell {
        let c = Cell(id: f.id, multiline: f.multiline, layer: self)
        cells[f.id] = c
        addSubview(c.clip)
        return c
    }

    private func drop(_ id: String) {
        guard let c = cells.removeValue(forKey: id) else { return }
        c.silent = true
        c.clip.removeFromSuperview()
    }

    private final class Cell: NSObject, UITextViewDelegate, UITextFieldDelegate {
        let id: String
        let multiline: Bool
        let clip = UIView()
        let input: UIView & UITextInput
        weak var layer: RustCanvasFieldLayer?
        var last: RustCanvasField?
        /// No blur report: Rust itself takes the keyboard away.
        var silent = false
        private var sync = RustCanvasFieldSync()
        private var editing = false
        /// Set while this code changes the view, which reports it like a keystroke.
        private var applying = false
        private var attributes: [NSAttributedString.Key: Any] = [:]

        init(id: String, multiline: Bool, layer: RustCanvasFieldLayer) {
            self.id = id
            self.multiline = multiline
            self.layer = layer
            input = multiline ? RustCanvasTextArea() : RustCanvasLineField()
            super.init()
            (input as? RustCanvasTextArea)?.pictures = { [weak layer] in
                guard let layer, layer.takesImages(id) else { return nil }
                return { layer.onPasteImages(id, $0) }
            }
            clip.clipsToBounds = true
            clip.addSubview(input)
            input.accessibilityIdentifier = id
            if let v = input as? UITextView {
                v.delegate = self
                v.backgroundColor = .clear
                v.textContainer.lineFragmentPadding = 0
                v.contentInsetAdjustmentBehavior = .never
                v.scrollsToTop = false
            } else if let v = input as? RustCanvasLineField {
                v.delegate = self
                v.borderStyle = .none
                v.addTarget(self, action: #selector(changed), for: .editingChanged)
            }
        }

        private var text: String { (input as? UITextView)?.text ?? (input as? UITextField)?.text ?? "" }

        private var selection: NSRange {
            guard let r = input.selectedTextRange else { return NSRange(location: (text as NSString).length, length: 0) }
            return NSRange(location: input.offset(from: input.beginningOfDocument, to: r.start), length: input.offset(from: r.start, to: r.end))
        }

        private func range(_ r: NSRange) -> UITextRange? {
            guard let a = input.position(from: input.beginningOfDocument, offset: r.location),
                  let b = input.position(from: a, offset: r.length) else { return nil }
            return input.textRange(from: a, to: b)
        }

        func update(_ f: RustCanvasField, font: UIFont, returnKey: UIReturnKeyType) {
            let before = last
            guard before != f else { return }
            last = f
            // Off screen it is see-through, not hidden: a hidden view may not take the keyboard.
            clip.alpha = f.vw <= 0 || f.vh <= 0 ? 0 : 1
            input.accessibilityLabel = f.label
            clip.isUserInteractionEnabled = f.interactive
            clip.frame = CGRect(x: f.vx, y: f.vy, width: f.vw, height: f.vh)
            let frame = CGRect(x: f.x - f.vx, y: f.y - f.vy, width: f.w, height: f.h)
            let resized = input.frame.size != frame.size
            input.frame = frame
            if before == nil || before?.size != f.size || before?.lineHeight != f.lineHeight || before?.color != f.color
                || before?.accent != f.accent || before?.padX != f.padX || before?.padY != f.padY {
                style(f, font)
            }
            if before == nil || before?.autocorrect != f.autocorrect || before?.capitalize != f.capitalize
                || before?.smartPunctuation != f.smartPunctuation {
                traits(f)
                if before != nil, input.isFirstResponder { input.reloadInputViews() }
            }
            if before == nil { setReturnKey(returnKey) }
            take(f.text, nil)
            if resized, let v = input as? UITextView { keepCaretShown(v) }
        }

        private func style(_ f: RustCanvasField, _ font: UIFont) {
            let color = UIColor(rustCanvas: f.color)
            input.tintColor = UIColor(rustCanvas: f.accent)
            if let v = input as? UITextView {
                let lines = NSMutableParagraphStyle()
                lines.minimumLineHeight = f.lineHeight
                lines.maximumLineHeight = f.lineHeight
                // TextKit puts the extra height of a tall line above the text; centre it, as the canvas does.
                attributes = [.font: font, .foregroundColor: color, .paragraphStyle: lines,
                              .baselineOffset: (f.lineHeight - font.lineHeight) / 2]
                v.textContainerInset = UIEdgeInsets(top: f.padY, left: f.padX, bottom: f.padY, right: f.padX)
                applying = true
                let at = v.selectedRange
                if v.markedTextRange == nil {
                    v.attributedText = NSAttributedString(string: v.text, attributes: attributes)
                    v.selectedRange = at
                }
                v.typingAttributes = attributes
                applying = false
            } else if let v = input as? RustCanvasLineField {
                v.font = font
                v.textColor = color
                v.padding = f.padX
                v.setNeedsLayout()
            }
        }

        private func traits(_ f: RustCanvasField) {
            let correct: UITextAutocorrectionType = f.autocorrect ? .default : .no
            let spell: UITextSpellCheckingType = f.autocorrect ? .default : .no
            let caps: UITextAutocapitalizationType = f.capitalize ? .sentences : .none
            let quotes: UITextSmartQuotesType = f.smartPunctuation ? .default : .no
            let dashes: UITextSmartDashesType = f.smartPunctuation ? .default : .no
            // Spaces around a pasted or deleted word are not punctuation: off only for text taken as typed.
            let spacing: UITextSmartInsertDeleteType = f.autocorrect ? .default : .no
            if let v = input as? UITextView {
                v.autocorrectionType = correct
                v.spellCheckingType = spell
                v.autocapitalizationType = caps
                v.smartQuotesType = quotes
                v.smartDashesType = dashes
                v.smartInsertDeleteType = spacing
                if #available(iOS 17.0, *) { v.inlinePredictionType = f.autocorrect ? .default : .no }
            } else if let v = input as? UITextField {
                v.autocorrectionType = correct
                v.spellCheckingType = spell
                v.autocapitalizationType = caps
                v.smartQuotesType = quotes
                v.smartDashesType = dashes
                v.smartInsertDeleteType = spacing
                if #available(iOS 17.0, *) { v.inlinePredictionType = f.autocorrect ? .default : .no }
            }
        }

        func setReturnKey(_ key: UIReturnKeyType) {
            if let v = input as? UITextView { v.returnKeyType = key } else if let v = input as? UITextField { v.returnKeyType = key }
            if input.isFirstResponder { input.reloadInputViews() }
        }

        /// What Rust holds: the view takes what changed there.
        func take(_ new: String, _ selected: NSRange?) {
            let old = sync.text
            let change = sync.fromRust(new, selected)
            guard change.text != nil || change.selection != nil else { return }
            applying = true
            defer { applying = false }
            if let new = change.text, !(new as NSString).isEqual(to: text) {
                if input.markedTextRange != nil { input.unmarkText() }
                // A line break from Return goes in as typing does, so undo still works.
                if input.isFirstResponder, (old as NSString).isEqual(to: text),
                   let add = RustCanvasFieldSync.insertion(from: old, to: new), let at = range(NSRange(location: add.at, length: 0)) {
                    input.replace(at, withText: add.text)
                } else if let v = input as? UITextView {
                    v.attributedText = NSAttributedString(string: new, attributes: attributes)
                    v.typingAttributes = attributes
                } else if let v = input as? UITextField {
                    v.text = new
                }
            }
            if let selected = change.selection, selected != selection, let r = range(selected) {
                input.selectedTextRange = r
            }
            if change.text != nil, let v = input as? UITextView { keepCaretShown(v) }
        }

        private func keepCaretShown(_ v: UITextView) {
            v.layoutIfNeeded()
            let end = max(0, v.contentSize.height - v.bounds.height)
            if v.contentOffset.y > end { v.contentOffset.y = end }
            if v.isFirstResponder { v.scrollRangeToVisible(v.selectedRange) }
        }

        /// The keyboard or a gesture changed the view.
        @objc private func changed() {
            guard editing, !applying, let layer else { return }
            guard sync.fromView(text, selection) else { return }
            if let now = layer.onEdit(RustCanvasEditor(field: id, text: sync.text, selection: sync.selection ?? selection)), now.field == id {
                take(now.text, now.selection)
            }
        }

        private func began() {
            layer?.wanted = id
            layer?.onFocus(id)
            editing = true
            changed()
        }

        private func ended() {
            editing = false
            guard !silent, let layer else { return }
            if layer.wanted == id { layer.wanted = nil }
            layer.onBlur(id)
        }

        func textViewDidBeginEditing(_ v: UITextView) { began() }
        func textViewDidEndEditing(_ v: UITextView) { ended() }
        func textViewDidChange(_ v: UITextView) { changed() }
        func textViewDidChangeSelection(_ v: UITextView) { changed() }
        func textView(_ v: UITextView, shouldChangeTextIn range: NSRange, replacementText text: String) -> Bool {
            guard text == "\n" else { return true }
            changed()
            layer?.onReturn()
            return false
        }

        func textFieldDidBeginEditing(_ v: UITextField) { began() }
        func textFieldDidEndEditing(_ v: UITextField) { ended() }
        func textFieldDidChangeSelection(_ v: UITextField) { changed() }
        func textFieldShouldReturn(_ v: UITextField) -> Bool {
            changed()
            layer?.onReturn()
            return false
        }
    }
}

/// A `UITextView` whose Paste can also take pictures: a plain one offers no Paste for them.
final class RustCanvasTextArea: UITextView {
    /// Where pasted pictures go; nil: this field takes text only.
    var pictures: () -> (([UIImage]) -> Void)? = { nil }
    var pasteboard: UIPasteboard = .general

    override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
        if action == #selector(paste(_:)), isEditable, pictures() != nil, !split().pictures.isEmpty { return true }
        return super.canPerformAction(action, withSender: sender)
    }

    override func paste(_ sender: Any?) {
        guard let take = pictures() else { return super.paste(sender) }
        let items = split()
        let images = items.pictures.compactMap { item -> UIImage? in
            let set = IndexSet(integer: item.index)
            return pasteboard.data(forPasteboardType: item.type, inItemSet: set)?.first.flatMap(UIImage.init(data:))
        }
        guard !images.isEmpty else { return super.paste(sender) }
        take(images)
        if items.text { super.paste(sender) }  // words copied along with them, as items of their own
    }

    /// The pasteboard's items that are pictures (with the type to read), and whether another one is text. An item
    /// with plain text is text, whatever else it carries: a copy from a document often has a rendering of itself.
    /// Only the types are read, so this never asks the user for the pasteboard.
    private func split() -> (pictures: [(index: Int, type: String)], text: Bool) {
        var out: (pictures: [(index: Int, type: String)], text: Bool) = ([], false)
        for (index, types) in (pasteboard.types(forItemSet: nil) ?? []).enumerated() {
            if types.contains(where: { UTType($0)?.conforms(to: .plainText) == true }) {
                out.text = true
            } else if let type = types.first(where: { UTType($0)?.conforms(to: .image) == true }) {
                out.pictures.append((index, type))
            }
        }
        return out
    }
}

/// A borderless text field whose text starts `padding` inside it.
private final class RustCanvasLineField: UITextField {
    var padding: CGFloat = 0
    override func textRect(forBounds bounds: CGRect) -> CGRect { bounds.insetBy(dx: padding, dy: 0) }
    override func editingRect(forBounds bounds: CGRect) -> CGRect { bounds.insetBy(dx: padding, dy: 0) }
}

private extension UIColor {
    convenience init(rustCanvas argb: UInt32) {
        self.init(red: CGFloat((argb >> 16) & 0xFF) / 255, green: CGFloat((argb >> 8) & 0xFF) / 255,
                  blue: CGFloat(argb & 0xFF) / 255, alpha: CGFloat((argb >> 24) & 0xFF) / 255)
    }
}
#endif
