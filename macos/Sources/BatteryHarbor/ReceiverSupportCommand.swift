import BatteryHarborCore
import Darwin
import Foundation

/// The terminal is the approval surface: export shows and then saves this exact preview.
enum ReceiverSupportCommand {
    private static let usage = """
    用法：
      BatteryHarbor --receiver-support list
      BatteryHarbor --receiver-support preview VID:PID [槽号]
      BatteryHarbor --receiver-support export 新文件.json VID:PID [槽号]

    不指定槽号时只预览元数据，不打开设备。要尝试读取电量：Logitech 指定 1–6，其余接收器指定 0。
    export 必须在交互式终端确认，只保存本地新文件，不上传。
    """

    static func run(_ arguments: [String], appVersion: String) -> Int32 {
        if arguments == ["--help"] { print(usage); return 0 }
        if arguments == ["list"] {
            for model in ReceiverSupport.list() {
                print("\(model.vidPid)  (\(model.count))")
            }
            return 0
        }

        let saving = arguments.first == "export"
        guard (arguments.first == "preview" || saving),
              ((saving ? 3 : 2)...(saving ? 4 : 3)).contains(arguments.count) else {
            stderr(usage)
            return 2
        }
        let modelIndex = saving ? 2 : 1
        var slot: UInt8?
        if arguments.count > modelIndex + 1 {
            guard let value = UInt8(arguments[modelIndex + 1]), (0...6).contains(value) else {
                stderr("槽号必须是 0–6 的整数。")
                return 2
            }
            slot = value
        }

        var destination: URL?
        if saving {
            guard isatty(STDIN_FILENO) == 1, isatty(STDOUT_FILENO) == 1 else {
                stderr("导出需要在交互式终端查看 JSON 并确认；只查看请用 preview。")
                return 2
            }
            let url = URL(fileURLWithPath: arguments[1], isDirectory: false)
            guard url.pathExtension.lowercased() == "json" else {
                stderr("请指定新的 .json 文件。")
                return 2
            }
            destination = url
        }

        do {
            let preview = try ReceiverSupport.preview(vidPid: arguments[modelIndex], slot: slot, appVersion: appVersion)
            FileHandle.standardOutput.write(preview.json)
            if let destination {
                // Do not accept a pasted or queued answer from before the preview.
                guard tcflush(STDIN_FILENO, TCIFLUSH) == 0 else {
                    stderr("无法确认终端输入，未写文件。")
                    return 1
                }
                stderr("以上是将写入的完整内容。请输入 yes 保存到指定的新文件；其他输入取消：")
                guard readLine() == "yes" else { stderr("已取消，未写文件。"); return 0 }
                do {
                    try preview.writeNewFile(to: destination)
                } catch {
                    stderr("无法写入新文件；请确认目录可写且文件名未被占用。")
                    return 1
                }
                stderr("已保存到你指定的本地文件，未上传。")
            }
            return 0
        } catch {
            stderr(error.localizedDescription)
            return 1
        }
    }

    private static func stderr(_ message: String) {
        FileHandle.standardError.write(Data((message + "\n").utf8))
    }
}
