// For the disposable, hosted Mac only. Never request Accessibility
// permission or fall back to system-wide event delivery.
import AppKit
import ApplicationServices
import CoreGraphics
import Foundation

func stop(_ text: String) -> Never {
    fputs(text + "\n", stderr)
    exit(2)
}

let pid = pid_t(CommandLine.arguments[1])!
let requested = CommandLine.arguments[2]
let picker = requested.hasPrefix("picker-")
let action = picker ? String(requested.dropFirst("picker-".count)) : requested
var recipient = pid
guard let app = NSRunningApplication(processIdentifier: pid), !app.isTerminated else {
    stop("Nexterm process exited")
}
if action == "close" {
    guard app.terminate() else { stop("Nexterm could not close") }
    exit(0)
}

func clients() -> [CGRect] {
    var found: [CGRect] = []
    let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements],
                                             kCGNullWindowID) as? [[String: Any]] ?? []
    for window in windows {
        guard (window[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == pid,
              (window[kCGWindowLayer as String] as? NSNumber)?.intValue == 0,
              let bounds = window[kCGWindowBounds as String] as? [String: Any],
              let x = bounds["X"] as? CGFloat, let y = bounds["Y"] as? CGFloat,
              let w = bounds["Width"] as? CGFloat, let h = bounds["Height"] as? CGFloat,
              w >= 760, h >= 550 else { continue }
        let frame = CGRect(x: x, y: y, width: w, height: h)
        let rect = NSWindow.contentRect(forFrameRect: frame, styleMask: [.titled, .resizable, .closable, .miniaturizable])
        // CG uses a top-left screen origin, NSWindow a bottom-left origin.
        found.append(CGRect(x: x, y: y + h - rect.height, width: rect.width, height: rect.height))
    }
    return found
}

// Save/Open panels can be backed by an XPC service. Query only the AX
// application associated with our PID. Do not ask for new permissions.
if action == "panel" || picker {
    guard AXIsProcessTrusted() else { print("unavailable"); exit(0) }
    func attribute(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
        var value: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success else {
            return nil
        }
        return value
    }
    let target = AXUIElementCreateApplication(pid)
    let list = attribute(target, "AXWindows") as? [AXUIElement] ?? []
    // GPUI uses beginWithCompletionHandler, so a file panel may be a
    // separate non-modal AXWindow rather than an AXDialog or a sheet.
    // Do not log window titles, filenames, or any field contents.
    var shape: [String] = []
    var dialog = false
    for window in list {
        let role = attribute(window, "AXRole") as? String ?? "-"
        let kind = attribute(window, "AXSubrole") as? String ?? "-"
        let sheets = attribute(window, "AXSheets") as? [AXUIElement] ?? []
        let hasButtons = attribute(window, "AXCancelButton") != nil
            && attribute(window, "AXDefaultButton") != nil
        let modal = attribute(window, "AXModal") as? Bool == true
        shape.append("\(role)/\(kind)/buttons=\(hasButtons)/modal=\(modal)")
        if role == "AXSheet" || kind == "AXDialog" || kind == "AXSystemDialog"
            || !sheets.isEmpty || hasButtons || modal {
            dialog = true
        }
    }
    // The only additional window in this fresh one-client job can be
    // the picker requested by the preceding keystroke. The caller must
    // observe its disappearance and verify the actual filesystem effects.
    let count = clients().count
    let extra = list.count == 2 && count == 1
    let status = dialog || extra ? "open" : list.count == 1 && count == 1 ? "closed" : "unknown"
    if !picker {
        print(status, "clients=\(count)", "active=\(app.isActive)", shape.joined(separator: ","))
        exit(0)
    }
    guard status == "open", ["save", "cancel", "upload", "identity", "downloads", "all"].contains(action)
        else { stop("No file panel for this action") }

    // The system can host the picker in a different process. Traverse only
    // windows belonging to our app, and only press a named panel button.
    let titles: [String: Set<String>] = [
        "cancel": ["Cancel", "取消"], "save": ["Save", "保存"],
        "upload": ["Upload", "上传", "Open", "打开"],
        "identity": ["Choose private key", "选择私钥", "Open", "打开"],
    ]
    var pending = list
    var seen = Set<CFHashCode>()
    var roles: [String: Int] = [:]
    var matches: [AXUIElement] = []
    var hosts = Set<pid_t>()
    var lists: [AXUIElement] = []
    while let element = pending.popLast(), seen.count < 600 {
        guard seen.insert(CFHash(element)).inserted else { continue }
        let role = attribute(element, "AXRole") as? String ?? "-"
        roles[role, default: 0] += 1
        if ["AXList", "AXTable", "AXOutline", "AXColumn", "AXBrowser"].contains(role) {
            lists.append(element)
        }
        var owner: pid_t = 0
        if AXUIElementGetPid(element, &owner) == .success && owner > 0 && owner != pid,
           let host = NSRunningApplication(processIdentifier: owner),
           host.bundleIdentifier?.lowercased() == "com.apple.appkit.xpc.openandsavepanelservice" {
            hosts.insert(owner)
        }
        if role == "AXButton", let names = titles[action],
           let title = attribute(element, "AXTitle") as? String, names.contains(title) {
            matches.append(element)
        }
        let children = attribute(element, "AXChildren") as? [AXUIElement] ?? []
        pending.append(contentsOf: children)
    }
    print("Picker", action, "roles", roles, "buttons", matches.count, "hosts", hosts.count)
    guard matches.count <= 1, hosts.count <= 1 else { stop("Ambiguous picker target") }
    if action == "upload" || action == "identity" {
        // Cmd+C in an Open panel need not provide file URLs. Read back
        // the actual selection from its file list before accepting.
        let paths = CommandLine.arguments.dropFirst(3).map { URL(fileURLWithPath: $0).standardizedFileURL }
        let downloads = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Downloads")
        let names = Set(paths.map { $0.lastPathComponent })
        let expected = action == "identity" ? Set(["测试 身份.key"]) : Set(["0.txt", "中 文.bin", "a b.dat"])
        guard names == expected, paths.count == names.count,
              paths.allSatisfy({ $0.deletingLastPathComponent().path == downloads.path })
            else { stop("Invalid disposable file set") }

        func findFiles(_ node: AXUIElement, depth: Int = 0) -> Set<String> {
            var found = Set<String>()
            for key in ["AXURL", "AXFilename", "AXValue", "AXTitle", "AXDescription"] {
                guard let value = attribute(node, key) else { continue }
                if let url = value as? URL, paths.contains(url.standardizedFileURL) {
                    found.insert(url.lastPathComponent)
                }
                guard let text = value as? String else { continue }
                for path in paths where text == path.lastPathComponent || text == path.path
                    || text == path.deletingPathExtension().lastPathComponent || text == path.absoluteString {
                    found.insert(path.lastPathComponent)
                }
            }
            if depth < 4, let children = attribute(node, "AXChildren") as? [AXUIElement] {
                for child in children { found.formUnion(findFiles(child, depth: depth + 1)) }
            }
            return found
        }

        func selectionMatches() -> Bool {
            for container in lists {
                let role = attribute(container, "AXRole") as? String ?? "-"
                for (key, selected) in [("AXChildren", "AXSelectedChildren"), ("AXRows", "AXSelectedRows")] {
                    guard let rows = attribute(container, key) as? [AXUIElement], !rows.isEmpty else {
                        continue
                    }
                    let files = rows.filter { findFiles($0).count == 1 }
                    print(role, key, "rows", rows.count, "fixture matches", files.count)
                    func exact(_ items: [AXUIElement]) -> Bool {
                        let hits = items.map { findFiles($0) }
                        return hits.count == paths.count && hits.allSatisfy { $0.count == 1 }
                            && Set(hits.flatMap { $0 }) == names
                    }
                    guard exact(files) else { continue }
                    func verified() -> Bool {
                        if let values = attribute(container, selected) as? [AXUIElement] {
                            return exact(values)
                        }
                        return exact(rows.filter { attribute($0, "AXSelected") as? Bool == true })
                    }
                    if verified() { return true }
                    let result = AXUIElementSetAttributeValue(container, selected as CFString, files as CFArray)
                    print("Set", selected, result.rawValue)
                    Thread.sleep(forTimeInterval: 0.3)
                    if verified() { return true }
                    for file in files {
                        _ = AXUIElementSetAttributeValue(file, "AXSelected" as CFString, kCFBooleanTrue)
                    }
                    Thread.sleep(forTimeInterval: 0.3)
                    if verified() { return true }
                }
            }
            return false
        }
        guard selectionMatches() else { stop("NSOpenPanel did not confirm the exact file selection") }
        print("Verified", names.count, "selected files")
    }
    if let button = matches.first {
        let result = AXUIElementPerformAction(button, "AXPress" as CFString)
        guard result == .success else { stop("AXPress failed: \(result.rawValue)") }
        print("Pressed", action)
        exit(0)
    }
    if let host = hosts.first { recipient = host }

}
let deadline = Date().addingTimeInterval(20)
while clients().isEmpty && Date() < deadline {
    Thread.sleep(forTimeInterval: 0.15)
}
guard let view = clients().first else { stop("Nexterm window did not appear") }
if action == "count" {
    print(clients().count)
    exit(0)
}
let canPost = CGPreflightPostEventAccess()
if action == "inspect" {
    print(view.width, view.height, canPost)
    exit(0)
}
guard canPost else { stop("Event posting not granted") }

func post(_ event: CGEvent?) {
    guard let event = event, !app.isTerminated else { stop("Missing event or application") }
    event.postToPid(recipient)
    Thread.sleep(forTimeInterval: 0.025)
}

func key(_ code: CGKeyCode, _ flags: CGEventFlags = []) {
    for down in [true, false] {
        let event = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down)
        event?.flags = flags
        post(event)
    }
}

switch action {
case "enter", "save", "upload", "identity": key(36)
case "escape", "cancel": key(53)
case "files": key(5, [.maskCommand, .maskShift])
case "all": key(0, [.maskCommand])
case "copy": key(8, [.maskCommand])
case "paste": key(9, [.maskCommand])
case "echo":
    for code: CGKeyCode in [14, 8, 4, 31, 49, 46, 18, 27, 31, 45, 37, 16, 27, 31, 45, 8, 14] {
        key(code)
    }
case "exit":
    for code: CGKeyCode in [14, 7, 34, 17] { key(code) }
case "local": key(123)
case "remote": key(124)
case "down": key(125)
case "tab": key(48)
case "space": key(49)
case "toolbar":
    key(35, [.maskCommand, .maskShift])
    Thread.sleep(forTimeInterval: 0.4)
    for code: CGKeyCode in [17, 31, 31, 37, 11, 0, 15] { key(code) } // toolbar
    Thread.sleep(forTimeInterval: 0.25)
    key(36)
case "downloads": key(37, [.maskCommand, .maskAlternate])
case "confirm": key(36, [.maskCommand])
default: stop("Unknown action")
}
