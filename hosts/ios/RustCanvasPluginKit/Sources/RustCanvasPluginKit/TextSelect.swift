import Foundation
#if canImport(UIKit)
import UIKit
#endif

/// One painted piece of the block being selected in (Rust `HostRun`), `x` its left edge, in points.
public struct RustCanvasRun: Equatable {
    public var text: String
    public var x: Double, y: Double, w: Double, h: Double
    public var size: Double
    public var bold: Bool, mono: Bool
    /// ARGB.
    public var color: UInt32
    public var line: Int
    /// What stands before it in copied text.
    public var join: String

    public init(text: String, x: Double, y: Double, w: Double, h: Double, size: Double, bold: Bool, mono: Bool,
                color: UInt32, line: Int, join: String) {
        self.text = text; self.x = x; self.y = y; self.w = w; self.h = h
        self.size = size; self.bold = bold; self.mono = mono; self.color = color; self.line = line; self.join = join
    }
}

/// The block a long press picked (Rust `HostText`): its place, the part on screen (`v*`), its runs in reading
/// order, and where the press was from its top left.
public struct RustCanvasText: Equatable {
    public var id: String
    public var x: Double, y: Double, w: Double, h: Double
    public var vx: Double, vy: Double, vw: Double, vh: Double
    public var atX: Double, atY: Double
    /// ARGB.
    public var accent: UInt32
    public var runs: [RustCanvasRun]

    public init(id: String, x: Double, y: Double, w: Double, h: Double, vx: Double, vy: Double, vw: Double, vh: Double,
                atX: Double, atY: Double, accent: UInt32, runs: [RustCanvasRun]) {
        self.id = id; self.x = x; self.y = y; self.w = w; self.h = h
        self.vx = vx; self.vy = vy; self.vw = vw; self.vh = vh
        self.atX = atX; self.atY = atY; self.accent = accent; self.runs = runs
    }
}

/// The text the view holds (a new line for each painted line) and what each of its breaks and spaces stands for
/// in a copy: a wrapped line copies as a space, a table's columns as a tab.
public struct RustCanvasCopy: Equatable {
    public struct Join: Equatable {
        public var at: NSRange
        public var copies: String
    }
    public private(set) var shown = ""
    public private(set) var joins: [Join] = []
    /// Where each run starts in `shown` (UTF-16 units).
    public private(set) var starts: [Int] = []

    public init(_ runs: [RustCanvasRun]) {
        var line: Int?
        for run in runs {
            if let line {
                let mark = line != run.line ? "\n" : run.join.isEmpty ? "" : " "
                joins.append(Join(at: NSRange(location: (shown as NSString).length, length: (mark as NSString).length), copies: run.join))
                shown += mark
            }
            line = run.line
            starts.append((shown as NSString).length)
            shown += run.text
        }
    }

    /// What a copy of `range` of `shown` puts on the clipboard.
    public func text(_ range: NSRange) -> String {
        let all = shown as NSString
        var out = ""
        var from = range.location
        for j in joins where j.at.length > 0 && j.at.location >= range.location && NSMaxRange(j.at) <= NSMaxRange(range) {
            out += all.substring(with: NSRange(location: from, length: j.at.location - from)) + j.copies
            from = NSMaxRange(j.at)
        }
        return out + all.substring(with: NSRange(location: from, length: NSMaxRange(range) - from))
    }
}

#if canImport(UIKit)
/// Selection in text the canvas painted: a real, read-only text view over the block, holding the same lines at the
/// same places, so the handles, the loupe and the edit menu are the system's own. Lay it over the canvas, the size
/// of the canvas; touches beside the block fall through to it.
public final class RustCanvasTextLayer: UIView {
    public var font: (_ size: CGFloat, _ bold: Bool, _ mono: Bool) -> UIFont = { size, bold, mono in
        mono ? .monospacedSystemFont(ofSize: size, weight: bold ? .bold : .regular) : .systemFont(ofSize: size, weight: bold ? .bold : .regular)
    }
    /// The selection is over (a tap inside it, another view took the keyboard): tell Rust.
    public var onEnd: () -> Void = {}

    /// Room around the text for the selection handles.
    private static let room: CGFloat = 16

    private var reader: Reader?
    private var shown: RustCanvasText?

    public override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .clear
        isOpaque = false
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    public override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        let v = super.hitTest(point, with: event)
        return v === self ? nil : v
    }

    public func place(_ text: RustCanvasText?) {
        guard let text, !text.runs.isEmpty else { return drop() }
        if reader?.id != text.id { drop() }
        let new = reader == nil
        let view = reader ?? make(text)
        let left = CGFloat(text.runs.map(\.x).min() ?? text.x), top = CGFloat(text.runs.map(\.y).min() ?? text.y)
        let right = CGFloat(text.runs.map { $0.x + $0.w }.max() ?? 0), bottom = CGFloat(text.runs.map { $0.y + $0.h }.max() ?? 0)
        // The clip is the part on screen, with room for the handles; the text view moves inside it.
        let visible = CGRect(x: text.vx, y: text.vy, width: text.vw, height: text.vh).insetBy(dx: -Self.room, dy: -Self.room)
        view.clip.frame = visible
        view.clip.isHidden = text.vw <= 0 || text.vh <= 0
        let frame = CGRect(x: left - Self.room, y: top - Self.room, width: right - left + 2 * Self.room + 24, height: bottom - top + 2 * Self.room)
        view.frame = frame.offsetBy(dx: -visible.minX, dy: -visible.minY)
        view.tintColor = UIColor(rustCanvasText: text.accent)
        if shown?.runs.map(\.text) != text.runs.map(\.text) || new || shown?.runs.first?.color != text.runs.first?.color {
            fill(view, text.runs, left: left, top: top)
        }
        shown = text
        if new {
            let press = CGPoint(x: CGFloat(text.x + text.atX) - frame.minX, y: CGFloat(text.y + text.atY) - frame.minY)
            // Outside the current layout or draw pass: becoming first responder moves the keyboard.
            DispatchQueue.main.async { [weak view] in view?.begin(at: press) }
        }
    }

    private func make(_ text: RustCanvasText) -> Reader {
        let view = Reader(id: text.id)
        view.onEnd = { [weak self] in
            DispatchQueue.main.async {
                guard let self, self.reader === view else { return }
                self.drop()
                self.onEnd()
            }
        }
        reader = view
        addSubview(view.clip)
        view.clip.addSubview(view)
        return view
    }

    private func drop() {
        guard let view = reader else { return }
        reader = nil
        shown = nil
        view.onEnd = {}
        view.clip.removeFromSuperview()
    }

    /// Lays each painted line out as a paragraph at its height, and each run at its left edge.
    private func fill(_ view: Reader, _ runs: [RustCanvasRun], left: CGFloat, top: CGFloat) {
        let copy = RustCanvasCopy(runs)
        view.copied = copy
        let out = NSMutableAttributedString(string: copy.shown)
        var i = 0
        var boxes: [(start: Int, top: CGFloat, height: CGFloat, baseline: CGFloat)] = []
        while i < runs.count {
            var end = i
            while end < runs.count, runs[end].line == runs[i].line { end += 1 }
            let line = runs[i..<end]
            let y = CGFloat(line.map(\.y).min() ?? 0), height = CGFloat(line.map(\.h).max() ?? 0)
            let style = NSMutableParagraphStyle()
            style.lineBreakMode = .byClipping
            style.firstLineHeadIndent = CGFloat(runs[i].x) - left
            let first = font(CGFloat(runs[i].size), runs[i].bold, runs[i].mono)
            boxes.append((copy.starts[i], y - top, height, (height - first.lineHeight) / 2 + first.ascender))
            var x = CGFloat(runs[i].x) - left
            for n in i..<end {
                let run = runs[n]
                let font = font(CGFloat(run.size), run.bold, run.mono)
                let attributes: [NSAttributedString.Key: Any] = [
                    .font: font, .foregroundColor: UIColor(rustCanvasText: run.color), .paragraphStyle: style,
                ]
                let at = copy.starts[n]
                let length = (run.text as NSString).length
                // the space or line break before the run goes with it
                let before = n == 0 ? at : copy.joins[n - 1].at.location
                out.setAttributes(attributes, range: NSRange(location: before, length: at + length - before))
                if n > i {
                    // what is left between the last run and this one's left edge
                    var gap = CGFloat(run.x) - left - x
                    if at > before { gap -= (" " as NSString).size(withAttributes: [.font: font]).width }
                    if at > before || before > 0 { out.addAttribute(.kern, value: gap, range: NSRange(location: at - 1, length: 1)) }
                    x = CGFloat(run.x) - left
                }
                x += (run.text as NSString).size(withAttributes: [.font: font]).width
            }
            i = end
        }
        let selected = view.selectedRange
        view.lines = boxes
        view.attributedText = out
        if NSMaxRange(selected) <= out.length { view.selectedRange = selected }
    }

    private final class Reader: UITextView, UITextViewDelegate, NSLayoutManagerDelegate {
        /// Where each painted line goes: its first character, top, height and baseline from that top.
        var lines: [(start: Int, top: CGFloat, height: CGFloat, baseline: CGFloat)] = []
        let id: String
        let clip = Clip()
        var copied = RustCanvasCopy([])
        var onEnd: () -> Void = {}
        private var begun = false
        /// The edit menu to show over the word selected at first (iOS 16; before, a tap on it shows it).
        private var menu: Any?

        init(id: String) {
            self.id = id
            // TextKit 1, whose delegate puts every line where it was painted
            let storage = NSTextStorage(), layout = NSLayoutManager()
            let container = NSTextContainer(size: CGSize(width: 0, height: CGFloat.greatestFiniteMagnitude))
            container.widthTracksTextView = true
            storage.addLayoutManager(layout)
            layout.addTextContainer(container)
            super.init(frame: .zero, textContainer: container)
            layout.delegate = self
            isEditable = false
            isSelectable = true
            isScrollEnabled = false
            backgroundColor = .clear
            // nothing in it opens: a link is text here
            dataDetectorTypes = []
            textContainerInset = UIEdgeInsets(top: RustCanvasTextLayer.room, left: RustCanvasTextLayer.room,
                                              bottom: RustCanvasTextLayer.room, right: RustCanvasTextLayer.room)
            textContainer.lineFragmentPadding = 0
            delegate = self
            if #available(iOS 16.0, *) {
                let menu = UIEditMenuInteraction(delegate: nil)
                addInteraction(menu)
                self.menu = menu
            }
            clip.clipsToBounds = true
        }

        required init?(coder: NSCoder) { fatalError("not used") }

        func layoutManager(_ layoutManager: NSLayoutManager, shouldSetLineFragmentRect rect: UnsafeMutablePointer<CGRect>,
                           lineFragmentUsedRect used: UnsafeMutablePointer<CGRect>, baselineOffset: UnsafeMutablePointer<CGFloat>,
                           in textContainer: NSTextContainer, forGlyphRange glyphs: NSRange) -> Bool {
            let at = layoutManager.characterIndexForGlyph(at: glyphs.location)
            guard let line = lines.last(where: { $0.start <= at }) else { return false }
            rect.pointee.origin.y = line.top
            rect.pointee.size.height = line.height
            used.pointee.origin.y = line.top
            used.pointee.size.height = line.height
            baselineOffset.pointee = line.baseline
            return true
        }

        /// Selects the word at `point` and offers the menu, as a long press in a text view does.
        func begin(at point: CGPoint) {
            guard window != nil, becomeFirstResponder() else { return }
            var range: UITextRange?
            if let at = closestPosition(to: point) {
                // on a space or past a line's end there is no word: take the nearest one
                for step in [0, -1, -2, 1, 2] where range == nil {
                    guard let near = position(from: at, offset: step) else { continue }
                    range = tokenizer.rangeEnclosingPosition(near, with: .word, inDirection: .storage(.forward))
                        ?? tokenizer.rangeEnclosingPosition(near, with: .word, inDirection: .storage(.backward))
                }
            }
            selectedTextRange = range ?? textRange(from: beginningOfDocument, to: endOfDocument)
            begun = true
            if #available(iOS 16.0, *), let menu = menu as? UIEditMenuInteraction, let selected = selectedTextRange {
                let first = firstRect(for: selected)
                menu.presentEditMenu(with: UIEditMenuConfiguration(identifier: nil, sourcePoint: CGPoint(x: first.midX, y: first.minY)))
            }
        }

        /// A text view that cannot be edited drops "Select All" once a word is selected: offered until all is.
        override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
            if action == #selector(selectAll(_:)) { return selectedRange.length < textStorage.length }
            return super.canPerformAction(action, withSender: sender)
        }

        override func copy(_ sender: Any?) {
            UIPasteboard.general.string = copied.text(selectedRange)
        }

        override func resignFirstResponder() -> Bool {
            let did = super.resignFirstResponder()
            if did, begun { onEnd() }
            return did
        }

        func textViewDidChangeSelection(_ view: UITextView) {
            if begun, selectedRange.length == 0 { onEnd() }
        }
    }

    /// Cuts the text view to the part of the block on screen; its own empty space takes no touch.
    private final class Clip: UIView {
        override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
            let v = super.hitTest(point, with: event)
            return v === self ? nil : v
        }
    }
}

private extension UIColor {
    convenience init(rustCanvasText argb: UInt32) {
        self.init(red: CGFloat((argb >> 16) & 0xFF) / 255, green: CGFloat((argb >> 8) & 0xFF) / 255,
                  blue: CGFloat(argb & 0xFF) / 255, alpha: CGFloat((argb >> 24) & 0xFF) / 255)
    }
}
#endif
