import AppKit

/// The application main menu. A menu bar utility without one leaves every standard
/// shortcut orphaned: ⌘W/⌘Q/⌘, never match, and text fields (the rename sheet) lose
/// ⌘X/⌘C/⌘V/⌘A/undo because those keys are resolved through the Edit menu's items
/// down the responder chain to the field editor. Installed once at launch; hidden
/// while the app is an accessory, visible whenever the main window makes it regular.
@MainActor
enum AppMenus {
    static func install(target: AppDelegate) {
        let main = NSMenu()

        // MARK: App menu
        let appItem = NSMenuItem()
        main.addItem(appItem)
        let app = NSMenu(title: "BatteryHarbor")
        appItem.submenu = app
        app.addItem(withTitle: "关于 BatteryHarbor",
                    action: #selector(NSApplication.orderFrontStandardAboutPanel(_:)),
                    keyEquivalent: "")
        let checkUpdates = app.addItem(withTitle: "检查更新…",
                                       action: #selector(AppDelegate.checkForUpdates),
                                       keyEquivalent: "")
        checkUpdates.target = target
        app.addItem(.separator())
        let settings = app.addItem(withTitle: "设置…",
                                   action: #selector(AppDelegate.showSettings),
                                   keyEquivalent: ",")
        settings.target = target
        app.addItem(.separator())
        let services = NSMenu(title: "服务")
        let servicesItem = app.addItem(withTitle: "服务", action: nil, keyEquivalent: "")
        servicesItem.submenu = services
        NSApp.servicesMenu = services
        app.addItem(.separator())
        app.addItem(withTitle: "隐藏 BatteryHarbor",
                    action: #selector(NSApplication.hide(_:)),
                    keyEquivalent: "h")
        let hideOthers = app.addItem(withTitle: "隐藏其他",
                                     action: #selector(NSApplication.hideOtherApplications(_:)),
                                     keyEquivalent: "h")
        hideOthers.keyEquivalentModifierMask = [.command, .option]
        app.addItem(withTitle: "全部显示",
                    action: #selector(NSApplication.unhideAllApplications(_:)),
                    keyEquivalent: "")
        app.addItem(.separator())
        app.addItem(withTitle: "退出 BatteryHarbor",
                    action: #selector(NSApplication.terminate(_:)),
                    keyEquivalent: "q")

        // MARK: Edit menu — target stays nil so items validate and act through the
        // responder chain (first responder = the field editor of a focused text field).
        let edit = NSMenu(title: "编辑")
        main.addItem(withTitle: "编辑", action: nil, keyEquivalent: "").submenu = edit
        edit.addItem(withTitle: "撤销", action: Selector(("undo:")), keyEquivalent: "z")
        let redo = edit.addItem(withTitle: "重做", action: Selector(("redo:")), keyEquivalent: "Z")
        redo.keyEquivalentModifierMask = [.command, .shift]
        edit.addItem(.separator())
        edit.addItem(withTitle: "剪切", action: #selector(NSText.cut(_:)), keyEquivalent: "x")
        edit.addItem(withTitle: "拷贝", action: #selector(NSText.copy(_:)), keyEquivalent: "c")
        edit.addItem(withTitle: "粘贴", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
        edit.addItem(withTitle: "全选", action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")

        // MARK: Window menu — AppKit fills in the window list from windowsMenu.
        let window = NSMenu(title: "窗口")
        main.addItem(withTitle: "窗口", action: nil, keyEquivalent: "").submenu = window
        window.addItem(withTitle: "关闭", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
        window.addItem(withTitle: "最小化", action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m")
        window.addItem(withTitle: "缩放", action: #selector(NSWindow.performZoom(_:)), keyEquivalent: "")
        window.addItem(.separator())
        window.addItem(withTitle: "前置全部窗口",
                       action: #selector(NSApplication.arrangeInFront(_:)),
                       keyEquivalent: "")
        NSApp.windowsMenu = window

        NSApp.mainMenu = main
    }
}
