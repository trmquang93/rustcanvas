// swift-tools-version:5.9
import PackageDescription

// Swift half of rustcanvas-plugin-biometric. SwiftPM needs this file at the repo root; the sources live in ios/.
// The app overrides the RustCanvasPluginKit dependency with its own copy (`rustcanvas plugin add` wires that up).
let package = Package(
    name: "RustCanvasBiometric",
    platforms: [.iOS(.v15), .macOS(.v13)],
    products: [.library(name: "RustCanvasBiometric", targets: ["RustCanvasBiometric"])],
    dependencies: [.package(url: "https://github.com/trmquang93/RustCanvasPluginKit.git", from: "0.1.0")],
    targets: [
        .target(
            name: "RustCanvasBiometric",
            dependencies: [.product(name: "RustCanvasPluginKit", package: "RustCanvasPluginKit")],
            path: "ios/Sources/RustCanvasBiometric"
        )
    ]
)
