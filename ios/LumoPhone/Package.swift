// swift-tools-version: 6.2

import PackageDescription

let package = Package(
    name: "LumoPhone",
    platforms: [
        .iOS("26.1"),
        .macOS(.v26),
    ],
    products: [
        .library(name: "LumoPhone", targets: ["LumoPhone"]),
    ],
    targets: [
        .target(name: "LumoPhone"),
    ]
)
