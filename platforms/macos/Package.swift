// swift-tools-version: 5.10

import PackageDescription

// Generated/ is created by `make bindings` and `make framework` from the Rust code.
let package = Package(
    name: "macDraft",
    platforms: [.macOS(.v14)],
    targets: [
        .binaryTarget(name: "MacDraftFFI", path: "Generated/MacDraftFFI.xcframework"),
        .target(
            name: "MacDraftCore",
            dependencies: ["MacDraftFFI"],
            path: "Generated/MacDraftCore",
            linkerSettings: [
                // What the Rust library needs from the system.
                .linkedFramework("CoreFoundation"),
                .linkedFramework("CoreGraphics"),
                .linkedFramework("Foundation"),
                .linkedFramework("Metal"),
                .linkedFramework("QuartzCore"),
                .linkedLibrary("iconv"),
            ]
        ),
        .executableTarget(name: "macDraft", dependencies: ["MacDraftCore"]),
    ]
)
