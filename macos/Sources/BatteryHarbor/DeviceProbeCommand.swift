import Foundation
import BatteryHarborCore

/// Diagnostics for the device table. The registry is data, so "why was my device not
/// recognised" must be answerable without a debugger — the same reason libinput ships
/// `quirks list --verbose`. Output is plain text or JSON so a report can paste it verbatim.
enum DeviceProbeCommand {
    static func run(_ arguments: [String], appVersion: String) -> Int32 {
        guard let mode = arguments.first else {
            printUsage()
            return 2
        }
        switch mode {
        case "list":
            return list(Array(arguments.dropFirst()), appVersion: appVersion)
        case "explain":
            return explain(Array(arguments.dropFirst()), appVersion: appVersion)
        case "decide":
            return decide(Array(arguments.dropFirst()), appVersion: appVersion)
        default:
            printUsage()
            return 2
        }
    }

    private static func printUsage() {
        let text = """
        用法:
          BatteryHarbor --probe list [--protocol <kind>] [--json]
              列出编译进二进制的设备表，按匹配特异度排序。
          BatteryHarbor --probe explain --record <id>
              打印一条记录的全部匹配条件，以及它的来源与验证信息。
          BatteryHarbor --probe decide [--json]
              枚举本机 HID 接口，逐台说明命中了哪条记录、没命中的第一条缺失条件。
              这条命令不打开设备、不发任何查询帧。
        """
        FileHandle.standardError.write((text + "\n").data(using: .utf8)!)
    }

    private static func value(_ flag: String, in arguments: [String]) -> String? {
        guard let index = arguments.firstIndex(of: flag), index + 1 < arguments.count else { return nil }
        return arguments[index + 1]
    }

    // MARK: list

    private static func list(_ arguments: [String], appVersion: String) -> Int32 {
        let filter = value("--protocol", in: arguments).flatMap(ReceiverKind.init(rawValue:))
        let records = DeviceRegistry.records.filter { filter == nil || $0.protocolID == filter }
        if arguments.contains("--json") {
            let rows = records.map { record -> [String: Any] in
                var row: [String: Any] = [
                    "id": record.id,
                    "protocol": record.protocolID.rawValue,
                    "role": record.role.rawValue,
                    "verified": record.verified
                ]
                if let name = record.name { row["name"] = name }
                if let category = record.category { row["category"] = category }
                if !record.inputReports.isEmpty { row["inputReports"] = record.inputReports }
                return row
            }
            print(json(["version": appVersion, "records": rows]))
            return 0
        }
        print("\(records.count) records (battery: \(records.filter { $0.role == .battery }.count), peer: \(records.filter { $0.role == .peer }.count))")
        for record in records {
            let role = record.role == .peer ? " (peer)" : ""
            print("  \(record.id)\(role)  protocol=\(record.protocolID.rawValue)  \(record.name ?? "")")
            print("      \(describe(record.match))")
        }
        return 0
    }

    // MARK: explain

    private static func explain(_ arguments: [String], appVersion: String) -> Int32 {
        guard let id = value("--record", in: arguments) else {
            FileHandle.standardError.write("需要 --record <id>\n".data(using: .utf8)!)
            return 2
        }
        guard let record = DeviceRegistry.record(id: id) else {
            FileHandle.standardError.write("没有叫 \(id) 的记录；用 --probe list 查看全部\n".data(using: .utf8)!)
            return 1
        }
        var lines = ["record: \(record.id)",
                     "protocol: \(record.protocolID.rawValue)",
                     "role: \(record.role.rawValue)"]
        if let name = record.name { lines.append("name: \(name)") }
        if let category = record.category { lines.append("category: \(category)") }
        if let transaction = record.transaction { lines.append("transaction: \(String(format: "0x%02x", transaction))") }
        if let reportID = record.reportID { lines.append("reportID: \(String(format: "0x%02x", reportID))") }
        if let payload = record.payloadLength { lines.append("payloadLength: \(payload)") }
        if let slots = record.slots { lines.append("slots: \(slots)") }
        if !record.inputReports.isEmpty {
            lines.append("inputReports: \(record.inputReports.map { String(format: "0x%02x", $0) }.joined(separator: ", "))")
        }
        if let peer = record.peer { lines.append("peer: \(peer)") }
        lines.append("verified: \(record.verified)")
        if let note = record.note { lines.append("note: \(note)") }
        lines.append("match: \(describe(record.match))")
        if let peer = DeviceRegistry.peerRecord(for: record) {
            lines.append("peer match: \(describe(peer.match))")
        }
        print(lines.joined(separator: "\n"))
        return 0
    }

    // MARK: decide

    private static func decide(_ arguments: [String], appVersion: String) -> Int32 {
        var rows: [[String: Any]] = []
        // Enumerating HID is read-only: no device is opened and no frames are sent.
        for result in DeviceRegistry.probeDevices() {
            let info = result.info
            let decision = result.decision
            var row: [String: Any] = [
                "usb": String(format: "%04x:%04x", info.vendorID, info.productID),
                "transport": info.transport,
                "usagePage": String(format: "0x%04x", info.usagePage),
                "usage": String(format: "0x%04x", info.usage)
            ]
            if let product = info.product, !product.isEmpty { row["product"] = product }
            if let interface = info.interfaceNumber { row["interface"] = interface }
            if let record = decision.record {
                row["record"] = record.id
                row["protocol"] = record.protocolID.rawValue
                if let profile = decision.profile { row["name"] = profile.name }
            }
            row["rejected"] = decision.evaluated.compactMap { entry -> [String: String]? in
                guard let unmet = entry.unmet, entry.id != decision.record?.id,
                      !unmet.hasPrefix("MatchUsb: vendor") else { return nil }
                return ["record": entry.id, "missing": unmet]
            }
            if !arguments.contains("--json") {
                row["_text"] = decision.record.map { "\($0.id) → \($0.protocolID.rawValue)" }
                    ?? "no match (fallback: \(result.profile?.kind.rawValue ?? "none"))"
            }
            rows.append(row)
        }
        if arguments.contains("--json") {
            print(json(["version": appVersion, "devices": rows]))
            return 0
        }
        if rows.isEmpty { print("no HID interfaces matched the enumerator") }
        for row in rows {
            let usb = row["usb"] as? String ?? "?"
            let usage = "\(row["usagePage"] as? String ?? "?")/\(row["usage"] as? String ?? "?")"
            let interface = row["interface"].map { " if\($0)" } ?? ""
            let product = row["product"].map { " \"\($0)\"" } ?? ""
            print("\(usb)\(interface) usage=\(usage)\(product)")
            print("    \(row["_text"] as? String ?? "")")
            if row["record"] == nil,
               let rejected = row["rejected"] as? [[String: String]], !rejected.isEmpty {
                let first = rejected.prefix(3).map { "\($0["record"] ?? "?"): \($0["missing"] ?? "?")" }
                print("    rejected by: " + first.joined(separator: "; "))
            }
        }
        return 0
    }

    // MARK: helpers

    private static func hex(_ value: UInt16) -> String {
        value > 0xFF ? String(format: "0x%04x", value) : String(format: "0x%02x", value)
    }

    private static func describe(_ match: BatteryHarborCore.MatchSpec) -> String {
        var parts: [String] = []
        if !match.vids.isEmpty {
            let vids = match.vids.map { String(format: "%04x", $0) }.joined(separator: ",")
            let pids = match.anyPID ? "*" : match.pids.map { String(format: "%04x", $0) }.joined(separator: ",")
            parts.append("usb \(vids):\(pids)")
        }
        if let page = match.usagePage { parts.append("usagePage \(hex(page))") }
        if let usage = match.usage { parts.append("usage \(hex(usage))") }
        if let interface = match.interfaceNumber { parts.append("interface \(interface)") }
        if let glob = match.productGlob { parts.append("product ~ \(glob)") }
        if match.requiresVendorCollection { parts.append("vendor collection") }
        if match.requiresLocation { parts.append("location != 0") }
        for signature in match.descriptorSignatures {
            parts.append("descriptor \(signature.map { String(format: "%02x", $0) }.joined())")
        }
        for shape in match.shapes {
            parts.append(String(format: "report 0x%02x:%u:%d", shape.reportID, shape.mainTag, shape.payloadLength))
        }
        return parts.isEmpty ? "(matches anything)" : parts.joined(separator: " · ")
    }

    private static func json(_ object: [String: Any]) -> String {
        guard let data = try? JSONSerialization.data(withJSONObject: object,
                                                     options: [.prettyPrinted, .sortedKeys]),
              let text = String(data: data, encoding: .utf8) else { return "{}" }
        return text
    }
}