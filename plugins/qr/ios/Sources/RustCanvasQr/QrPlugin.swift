#if canImport(UIKit)
import AVFoundation
import CoreImage
import RustCanvasPluginKit
import UIKit

/// Swift half of the `qr` plugin: `scan {title, hints}` shows a full-screen camera and replies `{text}`, or fails with
/// `cancelled`, `denied` or `no camera`.
public final class QrPlugin: RustCanvasPlugin {
    public let ns = "qr"
    public let api: UInt32 = 1
    private var ctx: RustCanvasContext?

    public init() {}

    public func start(_ ctx: RustCanvasContext) { self.ctx = ctx }

    public func call(_ call: RustCanvasCall) {
        guard call.op == "scan" else { ctx?.fail(call.token, "unknown op '\(call.op)'"); return }
        let window = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.flatMap(\.windows).first(where: \.isKeyWindow)
        guard var top = window?.rootViewController else { ctx?.fail(call.token, "no camera"); return }
        while let next = top.presentedViewController { top = next }
        guard !(top is QrScanner) else { ctx?.fail(call.token, "cancelled"); return }  // one scanner at a time
        let scanner = QrScanner(title: call.args["title"] as? String ?? "", hints: call.args["hints"] as? [String] ?? []) { [ctx] result in
            switch result {
            case let .success(text): ctx?.reply(call.token, ["text": text])
            case let .failure(why): ctx?.fail(call.token, why.rawValue)
            }
        }
        scanner.modalPresentationStyle = .fullScreen
        top.present(scanner, animated: true)
    }
}

enum QrFailure: String, Error { case cancelled, denied, noCamera = "no camera" }

final class QrScanner: UIViewController, AVCaptureVideoDataOutputSampleBufferDelegate {
    private let done: (Result<String, QrFailure>) -> Void
    private let heading: String
    private let hints: [String]
    private var finished = false
    private let session = AVCaptureSession()
    private var device: AVCaptureDevice?
    private let queue = DispatchQueue(label: "rustcanvas.qr")
    private lazy var preview = AVCaptureVideoPreviewLayer(session: session)
    private let frameLines = CAShapeLayer()
    private let torch = UIButton(type: .system)
    #if targetEnvironment(simulator)
    private var stills: Timer?
    #endif
    /// Not Vision: its barcode request cannot run on a simulator ("Could not create inference context").
    private let detector = CIDetector(ofType: CIDetectorTypeQRCode, context: nil, options: [CIDetectorAccuracy: CIDetectorAccuracyHigh])

    init(title: String, hints: [String], done: @escaping (Result<String, QrFailure>) -> Void) {
        self.heading = title
        self.hints = hints
        self.done = done
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable) required init?(coder: NSCoder) { fatalError("init(coder:)") }

    override var preferredStatusBarStyle: UIStatusBarStyle { .lightContent }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .black
        preview.videoGravity = .resizeAspectFill
        view.layer.addSublayer(preview)
        frameLines.strokeColor = UIColor.white.cgColor
        frameLines.fillColor = nil
        frameLines.lineWidth = 4
        frameLines.lineCap = .round
        frameLines.shadowOpacity = 0.6  // visible over a white wall or screen too
        frameLines.shadowRadius = 3
        frameLines.shadowOffset = .zero
        view.layer.addSublayer(frameLines)

        let close = round(systemImage: "xmark", label: "Cancel") { [weak self] in self?.finish(.failure(.cancelled)) }
        configure(torch, systemImage: "flashlight.off.fill", label: "Torch") { [weak self] in self?.toggleTorch() }
        torch.isHidden = true
        let title = UILabel()
        title.text = heading
        title.textColor = .white
        title.font = .preferredFont(forTextStyle: .headline)
        title.textAlignment = .center
        title.shadowColor = UIColor.black.withAlphaComponent(0.7)  // readable over a white wall or screen
        title.shadowOffset = CGSize(width: 0, height: 1)

        let list = UIStackView(arrangedSubviews: hints.enumerated().map { i, hint in
            let label = UILabel()
            label.text = "\(i + 1).  \(hint)"
            label.textColor = .white
            label.numberOfLines = 0
            label.font = .preferredFont(forTextStyle: .subheadline)
            return label
        })
        list.axis = .vertical
        list.spacing = 12
        list.isLayoutMarginsRelativeArrangement = true
        list.directionalLayoutMargins = NSDirectionalEdgeInsets(top: 16, leading: 20, bottom: 16, trailing: 20)
        list.backgroundColor = UIColor.black.withAlphaComponent(0.6)
        list.layer.cornerRadius = 18
        list.isHidden = hints.isEmpty

        for v in [close, torch, title, list] as [UIView] {
            v.translatesAutoresizingMaskIntoConstraints = false
            view.addSubview(v)
        }
        let safe = view.safeAreaLayoutGuide
        NSLayoutConstraint.activate([
            close.leadingAnchor.constraint(equalTo: safe.leadingAnchor, constant: 16),
            close.topAnchor.constraint(equalTo: safe.topAnchor, constant: 8),
            torch.trailingAnchor.constraint(equalTo: safe.trailingAnchor, constant: -16),
            torch.topAnchor.constraint(equalTo: close.topAnchor),
            title.centerXAnchor.constraint(equalTo: view.centerXAnchor),
            title.centerYAnchor.constraint(equalTo: close.centerYAnchor),
            title.leadingAnchor.constraint(greaterThanOrEqualTo: close.trailingAnchor, constant: 8),
            list.leadingAnchor.constraint(equalTo: safe.leadingAnchor, constant: 16),
            list.trailingAnchor.constraint(equalTo: safe.trailingAnchor, constant: -16),
            list.bottomAnchor.constraint(equalTo: safe.bottomAnchor, constant: -16),
        ])
    }

    private func configure(_ button: UIButton, systemImage: String, label: String, action: @escaping () -> Void) {
        button.setImage(UIImage(systemName: systemImage), for: .normal)
        button.accessibilityLabel = label
        button.tintColor = .white
        button.backgroundColor = UIColor.black.withAlphaComponent(0.5)
        button.layer.cornerRadius = 22
        button.widthAnchor.constraint(equalToConstant: 44).isActive = true
        button.heightAnchor.constraint(equalToConstant: 44).isActive = true
        button.addAction(UIAction { _ in action() }, for: .touchUpInside)
    }

    private func round(systemImage: String, label: String, action: @escaping () -> Void) -> UIButton {
        let button = UIButton(type: .system)
        configure(button, systemImage: systemImage, label: label, action: action)
        return button
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        preview.frame = view.bounds
        // Four corner brackets around the square the code goes in.
        let side = min(view.bounds.width, view.bounds.height) * 0.66
        let box = CGRect(x: view.bounds.midX - side / 2, y: view.bounds.midY - side / 2, width: side, height: side)
        let arm: CGFloat = 32
        let path = UIBezierPath()
        for (corner, dx, dy) in [(CGPoint(x: box.minX, y: box.minY), 1.0, 1.0), (CGPoint(x: box.maxX, y: box.minY), -1.0, 1.0),
                                 (CGPoint(x: box.minX, y: box.maxY), 1.0, -1.0), (CGPoint(x: box.maxX, y: box.maxY), -1.0, -1.0)] {
            path.move(to: CGPoint(x: corner.x, y: corner.y + arm * dy))
            path.addLine(to: corner)
            path.addLine(to: CGPoint(x: corner.x + arm * dx, y: corner.y))
        }
        frameLines.path = path.cgPath
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        #if targetEnvironment(simulator)
        // No camera here: `-qrImage <file>` stands in for its frames and goes through the same reader.
        guard let path = UserDefaults.standard.string(forKey: "qrImage"), let image = UIImage(contentsOfFile: path), let cg = image.cgImage else { return finish(.failure(.noCamera)) }
        preview.contentsGravity = .resizeAspect
        preview.contents = cg
        stills = Timer.scheduledTimer(withTimeInterval: 3, repeats: true) { [weak self] _ in
            self?.queue.async { self?.read(CIImage(cgImage: cg)) }
        }
        #else
        AVCaptureDevice.requestAccess(for: .video) { [weak self] ok in
            DispatchQueue.main.async { ok ? self?.open() : self?.finish(.failure(.denied)) }
        }
        #endif
    }

    private func open() {
        guard !finished, let camera = AVCaptureDevice.default(for: .video), let input = try? AVCaptureDeviceInput(device: camera), session.canAddInput(input) else { return finish(.failure(.noCamera)) }
        let output = AVCaptureVideoDataOutput()
        output.alwaysDiscardsLateVideoFrames = true
        output.setSampleBufferDelegate(self, queue: queue)
        session.addInput(input)
        session.addOutput(output)
        device = camera
        torch.isHidden = !camera.hasTorch
        queue.async { [session] in session.startRunning() }
    }

    private func toggleTorch() {
        guard let device, device.hasTorch, (try? device.lockForConfiguration()) != nil else { return }
        device.torchMode = device.torchMode == .on ? .off : .on
        torch.setImage(UIImage(systemName: device.torchMode == .on ? "flashlight.on.fill" : "flashlight.off.fill"), for: .normal)
        device.unlockForConfiguration()
    }

    func captureOutput(_ output: AVCaptureOutput, didOutput buffer: CMSampleBuffer, from connection: AVCaptureConnection) {
        if let pixels = CMSampleBufferGetImageBuffer(buffer) { read(CIImage(cvPixelBuffer: pixels)) }
    }

    /// One camera frame, on `queue`.
    private func read(_ frame: CIImage) {
        guard let text = detector?.features(in: frame).compactMap({ ($0 as? CIQRCodeFeature)?.messageString }).first else { return }
        DispatchQueue.main.async { self.finish(.success(text)) }
    }

    private func finish(_ result: Result<String, QrFailure>) {
        guard !finished else { return }
        finished = true
        #if targetEnvironment(simulator)
        stills?.invalidate()
        #endif
        queue.async { [session] in if session.isRunning { session.stopRunning() } }
        dismiss(animated: true) { [done] in done(result) }
    }
}
#endif
