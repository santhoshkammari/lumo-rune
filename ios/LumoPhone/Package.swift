// swift-tools-version: 6.0

import PackageDescription

let package = Package(
    name: "LumoPhone",
    platforms: [
        .iOS(.v17),
        .macOS(.v14),
    ],
    products: [
        .library(name: "LumoPhone", targets: ["LumoPhone"]),
    ],
    targets: [
        .target(name: "LumoPhone"),
    ]
)
