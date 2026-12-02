import CoreBluetooth
import XCTest
@testable import BatteryHarborCore

final class BluetoothScanStateTests: XCTestCase {
    func testPermissionIsIndependentOfTheAdapterState() {
        XCTAssertEqual(BluetoothScanState.resolve(authorization: .notDetermined, state: nil), .notDetermined)
        XCTAssertEqual(BluetoothScanState.resolve(authorization: .denied, state: .poweredOn), .denied)
        XCTAssertEqual(BluetoothScanState.resolve(authorization: .restricted, state: .poweredOn), .restricted)
    }

    func testAuthorizedScanningWaitsForAnAvailableAdapter() {
        XCTAssertEqual(BluetoothScanState.resolve(authorization: .allowedAlways, state: nil), .initializing)
        XCTAssertEqual(BluetoothScanState.resolve(authorization: .allowedAlways, state: .resetting), .initializing)
        XCTAssertEqual(BluetoothScanState.resolve(authorization: .allowedAlways, state: .poweredOff), .poweredOff)
        XCTAssertEqual(BluetoothScanState.resolve(authorization: .allowedAlways, state: .unsupported), .unsupported)
        XCTAssertEqual(BluetoothScanState.resolve(authorization: .allowedAlways, state: .poweredOn), .ready)
        XCTAssertEqual(BluetoothScanState.resolve(authorization: .allowedAlways, state: .unauthorized), .denied)
    }
}
