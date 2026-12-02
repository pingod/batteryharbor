import XCTest
@testable import BatteryHarbor

final class PresentationStateTests: XCTestCase {
    func testOnlyOnlineRevealDoesNotChangeTheSavedScope() async {
        await MainActor.run {
            let store = DeviceStore(demo: .offlinePanel)
            let initial = PanelMetrics(store: store)
            XCTAssertTrue(initial.isEmpty)
            XCTAssertEqual(initial.onlineCount, 0)
            XCTAssertEqual(initial.totalCount, 3)
            XCTAssertEqual(initial.hiddenCount, 3)
            XCTAssertNil(store.batteryCoverage.average)
            XCTAssertFalse(initial.includesUnconfirmedRecords)

            store.setPanelOfflineRecordsVisible(true)
            let revealed = PanelMetrics(store: store)
            XCTAssertFalse(revealed.isEmpty)
            XCTAssertEqual(revealed.onlineCount, initial.onlineCount)
            XCTAssertEqual(revealed.totalCount, initial.totalCount)
            XCTAssertNotEqual(revealed.height, initial.height)
            XCTAssertEqual(store.panelScope, .online)

            store.setPanelOfflineRecordsVisible(false)
            XCTAssertEqual(store.effectivePanelScope, .online)
            XCTAssertTrue(PanelMetrics(store: store).isEmpty)
        }
    }

    func testDisplayAndHistoricalLowLevelsDoNotEnterTheBatteryCoverage() async {
        await MainActor.run {
            let store = DeviceStore(demo: .partial)
            XCTAssertEqual(store.all.count, 3)
            let coverage = store.batteryCoverage
            XCTAssertEqual(coverage.deviceCount, 2)
            XCTAssertEqual(coverage.readingCount, 1)
            XCTAssertEqual(coverage.lowest, 81)
            XCTAssertEqual(coverage.average, 81)
            XCTAssertEqual(coverage.lowCount, 0)
            XCTAssertTrue(coverage.isPartial)
            XCTAssertTrue(PanelMetrics(store: store).includesUnconfirmedRecords)
            let record = store.wireless.last!
            XCTAssertFalse(DeviceOrder.isOnline(record))
            XCTAssertNil(record.currentBatteryPercent)
            XCTAssertEqual(record.percent, 12)
            XCTAssertEqual(DeviceOrder.offlineState(record)?.status, "接收器在位 · 外设状态未确认")
        }
    }

    func testDisplayWithNoDDCIsConnectedAndDoesNotAskForAccessibility() async {
        await MainActor.run {
            let store = DeviceStore(demo: .ddcPanel)
            let unavailable = store.displays[0]
            let partial = store.displays[1]
            XCTAssertTrue(DeviceOrder.isOnline(unavailable))
            XCTAssertEqual(unavailable.ddcStatus, "已连接 · DDC 不可用")
            XCTAssertNil(unavailable.brightness)
            XCTAssertNil(unavailable.volume)
            XCTAssertTrue(partial.brightnessEnabled)
            XCTAssertFalse(partial.volumeEnabled)
            XCTAssertFalse(store.needsShortcutAuthorization)
            XCTAssertEqual(PanelMetrics(store: store).onlineCount, 3)
        }
    }
}
