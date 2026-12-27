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
    guard status == "open", ["save", "cancel", "upload", "downloads", "all", "copy"].contains(action)
        else { stop("No file panel for this action") }

    // The system can host the picker in a different process. Traverse only
    // windows belonging to our app, and only press a named panel button.
    let titles: [String: Set<String>] = [
        "cancel": ["Cancel", "取消"], "save": ["Save", "保存"],
        "upload": ["Upload", "上传", "Open", "打开"],
    ]
    var pending = list
    var seen = Set<CFHashCode>()
    var roles: [String: Int] = [:]
    var matches: [AXUIElement] = []
    var hosts = Set<pid_t>()
    while let element = pending.popLast(), seen.count < 600 {
        guard seen.insert(CFHash(element)).inserted else { continue }
        let role = attribute(element, "AXRole") as? String ?? "-"
        roles[role, default: 0] += 1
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
    if let button = matches.first {
        let result = AXUIElementPerformAction(button, "AXPress" as CFString)
        guard result == .success else { stop("AXPress failed: \(result.rawValue)") }
        print("Pressed", action)
        exit(0)
    }
    if let host = hosts.first { recipient = host }

}
if action == "selection" {
    // Only return a match for the complete set of known, disposable files.
    let board = NSPasteboard.general
    let selected = board.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true])
        as? [URL] ?? []
    let expected = Set(CommandLine.arguments.dropFirst(3))
    guard !expected.isEmpty, selected.count == expected.count,
          Set(selected.map({ $0.standardizedFileURL.path })) == expected else {
        print("unexpected-\(selected.count)")
        exit(0)
    }
    print("verified")
    exit(0)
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
case "enter", "save", "upload": key(36)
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
