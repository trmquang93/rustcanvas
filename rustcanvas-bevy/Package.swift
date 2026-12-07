// swift-tools-version:5.9
import PackageDescription

// Swift half of rustcanvas-bevy. SwiftPM needs this file at the repo root of the plugin; the sources live in ios/.
// The app overrides the RustCanvasPluginKit dependency with its own copy (`rustcanvas plugin add` wires that up).
let package = Package(
    name: "RustCanvasBevy",
    platforms: [.iOS(.v15), .macOS(.v13)],
    products: [.library(name: "RustCanvasBevy", targets: ["RustCanvasBevy"])],
    dependencies: [.package(url: "https://github.com/rustcanvas-rs/RustCanvasPluginKit.git", from: "0.1.0")],
    targets: [
        .target(
            name: "RustCanvasBevy",
            dependencies: [.product(name: "RustCanvasPluginKit", package: "RustCanvasPluginKit")],
            path: "ios/Sources/RustCanvasBevy"
        )
    ]
)
