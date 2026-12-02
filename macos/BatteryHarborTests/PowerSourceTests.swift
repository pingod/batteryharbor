import XCTest
@testable import BatteryHarborCore

/// The power-source SPI is reached through `dlopen`, so a typo in how a symbol is resolved
/// fails silently instead of failing to build. `IOPSReleasePowerSource` used to be looked up
/// with `dlsym(nil, …)`, which cannot see IOKit on macOS: every published accessory would then
/// stay in the system battery menu for the rest of the session, because nothing could release
/// or withdraw it.
final class PowerSourceTests: XCTestCase {
    func testEveryPowerSourceSymbolResolves() {
        let publisher = PowerSourcePublisher()
        XCTAssertTrue(publisher.canRelease, "IOPSReleasePowerSource must resolve through the IOKit handle")
        XCTAssertEqual(publisher.liveSourceCount, 0, "a fresh publisher holds no handles")
    }

    func testReadingWithoutALevelIsNotPublished() throws {
        // Exercise the real publisher only after opt-in, even if validation regresses.
        try MacOSIntegrationTest.requireOptIn()
        let publisher = PowerSourcePublisher()
        // Cable mode: charging with no percentage. Publishing 0 % would look like an empty battery.
        XCTAssertFalse(publisher.publish(identity: "test:no-level", name: "Unit Test", category: "Mouse",
                                         reading: BatteryReading(percent: nil, charging: true)))
        XCTAssertEqual(publisher.liveSourceCount, 0)
    }

    func testWithdrawDropsTheHandle() throws {
        try MacOSIntegrationTest.requireOptIn()
        let publisher = PowerSourcePublisher()
        let published = publisher.publish(identity: "test:unit-battery", name: "Unit Test",
                                          category: "Mouse", reading: BatteryReading(percent: 42))
        guard published else {
            throw XCTSkip("macOS declined to publish a power source from the test process.")
        }
        defer { publisher.withdraw(identity: "test:unit-battery") }

        XCTAssertEqual(publisher.liveSourceCount, 1)
        publisher.withdraw(identity: "test:unit-battery")
        XCTAssertEqual(publisher.liveSourceCount, 0, "withdraw must forget the handle")
        XCTAssertEqual(publisher.publish(identity: "test:unit-battery", name: "Unit Test",
                                         category: "Mouse", reading: BatteryReading(percent: 41)), true,
                       "a withdrawn identity can be published again")
    }
}