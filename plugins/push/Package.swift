// swift-tools-version:5.9
import PackageDescription

// Swift half of rustcanvas-plugin-push. SwiftPM needs this file at the repo root; the sources live in ios/.
// Two products: the plugin (app only) and RustCanvasPushSealed, which the notification service extension also links.
// The app overrides the RustCanvasPluginKit dependency with its own copy (`rustcanvas plugin add` wires that up).
let package = Package(
    name: "RustCanvasPush",
    platforms: [.iOS(.v15), .macOS(.v13)],
    products: [
        .library(name: "RustCanvasPush", targets: ["RustCanvasPush"]),
        .library(name: "RustCanvasPushSealed", targets: ["RustCanvasPushSealed"]),
    ],
    dependencies: [.package(url: "https://github.com/trmquang93/RustCanvasPluginKit.git", from: "0.1.0")],
    targets: [
        .target(name: "RustCanvasPushSealed", path: "ios/Sources/RustCanvasPushSealed"),
        .target(
            name: "RustCanvasPush",
            dependencies: ["RustCanvasPushSealed", .product(name: "RustCanvasPluginKit", package: "RustCanvasPluginKit")],
            path: "ios/Sources/RustCanvasPush"
        ),
        .testTarget(name: "RustCanvasPushSealedTests", dependencies: ["RustCanvasPushSealed"], path: "ios/Tests/RustCanvasPushSealedTests"),
    ]
)
