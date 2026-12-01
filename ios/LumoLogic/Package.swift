// swift-tools-version: 6.0
// Tests the app's pure logic on Linux. Sources/LumoLogic/SlackLogic.swift is a symlink into
// the app, so this package always tests the shipped code. Run: swift test
import PackageDescription

let package = Package(
    name: "LumoLogic",
    targets: [
        .target(name: "LumoLogic"),
        .testTarget(name: "LumoLogicTests", dependencies: ["LumoLogic"]),
    ]
)
