// swift-tools-version:6.0
import PackageDescription

let package = Package(
    name: "BatteryHarbor",
    platforms: [.macOS(.v14)],
    products: [
        .executable(name: "BatteryHarbor", targets: ["BatteryHarbor"]),
        .library(name: "BatteryHarborCore", targets: ["BatteryHarborCore"]),
    ],
    targets: [
        .target(name: "BatteryHarborCore", path: "Sources/BatteryHarborCore"),
        .executableTarget(name: "BatteryHarbor", dependencies: ["BatteryHarborCore"], path: "Sources/BatteryHarbor",
                      resources: [.copy("Resources/Wallpapers")]),
        .testTarget(name: "BatteryHarborTests", dependencies: ["BatteryHarborCore", "BatteryHarbor"], path: "tests/BatteryHarborTests", exclude: ["Fixtures"]),
    ]
)