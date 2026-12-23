import Foundation

/// One native view the frame places (Rust `NativeSlot`, in points): where it goes and what the user can see.
/// `x/y/w/h` is the layout rectangle, `vx/vy/vw/vh` the part of it that is on screen (scroll clips applied).
public struct RustCanvasSlot: Equatable {
    public var id: String
    public var ns: String
    public var kind: String
    public var x: Double, y: Double, w: Double, h: Double
    public var vx: Double, vy: Double, vw: Double, vh: Double
    public var radius: Double
    public var alpha: Double
    /// False while the view must be hidden (an outgoing screen): the placeholder shows instead.
    public var live: Bool
    /// False: the canvas keeps the touches.
    public var interactive: Bool

    public init(id: String, ns: String, kind: String, x: Double, y: Double, w: Double, h: Double,
                vx: Double, vy: Double, vw: Double, vh: Double, radius: Double, alpha: Double, live: Bool, interactive: Bool) {
        self.id = id; self.ns = ns; self.kind = kind
        self.x = x; self.y = y; self.w = w; self.h = h
        self.vx = vx; self.vy = vy; self.vw = vw; self.vh = vh
        self.radius = radius; self.alpha = alpha; self.live = live; self.interactive = interactive
    }
}

/// Where a slot's two wrapper views go: `outer` is the visible part (it clips), `inner` the whole view inside
/// it (it rounds the corners). Pure arithmetic, so it is tested without UIKit.
public struct RustCanvasGeometry: Equatable {
    public var hidden: Bool
    public var outer: (x: Double, y: Double, w: Double, h: Double)
    public var inner: (x: Double, y: Double, w: Double, h: Double)

    public init(_ s: RustCanvasSlot) {
        hidden = !s.live || s.vw <= 0 || s.vh <= 0 || s.alpha <= 0
        outer = (s.vx, s.vy, s.vw, s.vh)
        inner = (s.x - s.vx, s.y - s.vy, s.w, s.h)
    }

    public static func == (a: RustCanvasGeometry, b: RustCanvasGeometry) -> Bool {
        a.hidden == b.hidden && a.outer == b.outer && a.inner == b.inner
    }
}

#if canImport(UIKit)
import UIKit

/// The view half of a widget plugin: one platform view for one slot id.
public protocol RustCanvasWidget: AnyObject {
    /// The real platform view. The layer positions and clips it; the widget never sets its frame.
    var view: UIView { get }
    /// Runs on the main thread with the props of the first `native.props` and after every change.
    func update(_ props: [String: Any])
    /// `native.cmd`: an imperative command (`fit`, `seek`). Unknown commands are ignored.
    func command(_ name: String, _ args: [String: Any])
    /// The slot is gone for good (`native.destroy`): stop work, drop observers.
    func destroy()
}

public extension RustCanvasWidget {
    func command(_ name: String, _ args: [String: Any]) {}
    func destroy() {}
}

/// Tells Rust what the view did: `emit("moved", ["lat": 1.0])` arrives as a `native.event`. Any thread.
public typealias RustCanvasWidgetEmit = (_ event: String, _ data: Any) -> Void

/// A plugin whose native half provides views. Rust sends `native.props` / `native.cmd` / `native.destroy`;
/// `RustCanvasPluginHost` creates the widget on the first props, so the plugin's own `call` never sees those ops.
public protocol RustCanvasWidgetProvider: RustCanvasPlugin {
    /// Main thread. Nil = this plugin has no such `kind` (Rust shows the placeholder and says why).
    func makeWidget(kind: String, id: String, emit: @escaping RustCanvasWidgetEmit) -> RustCanvasWidget?
}

/// The views of every widget plugin, above the canvas. The host view mounts it once (`RustCanvasPluginHost.native`)
/// and hands it each frame's slots (`RustCanvasPluginHost.place`), so views follow what the canvas paints in the same
/// frame: scroll, a navigation slide, rotation and the keyboard all arrive as new slots, nothing animates here.
public final class RustCanvasNativeLayer: UIView {
    /// Looks a created widget up by slot id (the host's registry).
    var widgetFor: (String) -> RustCanvasWidget? = { _ in nil }
    private var cells: [String: Cell] = [:]
    private var order = ""

    private final class Cell {
        let outer = UIView()
        let inner = UIView()
        let widget: RustCanvasWidget
        var last: RustCanvasSlot?

        init(_ widget: RustCanvasWidget) {
            self.widget = widget
            outer.clipsToBounds = true
            inner.layer.masksToBounds = true
            widget.view.frame = inner.bounds  // a view that comes with its own size (an ad banner) must not keep the difference
            widget.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
            inner.addSubview(widget.view)
            outer.addSubview(inner)
        }
    }

    public override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .clear
        isOpaque = false
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    /// Empty space belongs to the canvas below: only the views themselves take touches.
    public override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        let v = super.hitTest(point, with: event)
        return v === self ? nil : v
    }

    /// Puts every view at its slot. Slots whose widget is not created yet wait for the next frame.
    public func place(_ slots: [RustCanvasSlot]) {
        if slots.isEmpty && cells.isEmpty { return }
        var seen = Set<String>()
        var views: [UIView] = []
        for s in slots {
            guard let w = widgetFor(s.id) else { continue }
            var cell = cells[s.id]
            if let c = cell, c.widget !== w { c.outer.removeFromSuperview(); cell = nil }
            let c = cell ?? Cell(w)
            if cell == nil { cells[s.id] = c; addSubview(c.outer) }
            seen.insert(s.id)
            views.append(c.outer)
            guard c.last != s else { continue }
            c.last = s
            let g = RustCanvasGeometry(s)
            c.outer.isHidden = g.hidden
            if g.hidden { continue }
            c.outer.frame = CGRect(x: g.outer.x, y: g.outer.y, width: g.outer.w, height: g.outer.h)
            c.inner.frame = CGRect(x: g.inner.x, y: g.inner.y, width: g.inner.w, height: g.inner.h)
            c.inner.layer.cornerRadius = s.radius
            c.outer.alpha = s.alpha
            c.outer.isUserInteractionEnabled = s.interactive
        }
        for (id, c) in cells where !seen.contains(id) && !c.outer.isHidden {
            c.outer.isHidden = true
            c.last = nil
        }
        let key = slots.map(\.id).joined(separator: "\u{1}")
        if key != order {
            order = key
            for v in views { bringSubviewToFront(v) }
        }
    }

    /// The widget is destroyed: its wrapper goes too.
    func remove(_ id: String) {
        cells.removeValue(forKey: id)?.outer.removeFromSuperview()
    }
}

extension RustCanvasPluginHost {
    /// `native.props` / `native.cmd` / `native.destroy` for a widget plugin (main thread).
    func handleNative(_ c: RustCanvasCall, provider: RustCanvasWidgetProvider) {
        let args = c.args
        let id = args["id"] as? String ?? ""
        guard !id.isEmpty, let ctx = contexts[c.ns] else { return }
        switch c.op {
        case "native.props":
            let props = args["props"] as? [String: Any] ?? [:]
            if let w = widgets[id] {
                w.update(props)
                return
            }
            let kind = args["kind"] as? String ?? ""
            let emit: RustCanvasWidgetEmit = { event, data in ctx.emit("native.event", ["id": id, "event": event, "data": data]) }
            guard let w = provider.makeWidget(kind: kind, id: id, emit: emit) else {
                ctx.emit("native.error", ["id": id, "event": "error", "error": "no view kind '\(kind)' in '\(c.ns)'"])
                return
            }
            widgets[id] = w
            w.update(props)
        case "native.cmd":
            widgets[id]?.command(args["name"] as? String ?? "", args)
        case "native.destroy":
            if let w = widgets.removeValue(forKey: id) {
                w.destroy()
                native.remove(id)
            }
        default:
            ctx.fail(c.token, "unknown op '\(c.op)'")
        }
    }
}
#endif
