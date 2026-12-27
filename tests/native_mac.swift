// For the disposable, hosted Mac only. Never request Accessibility
// permission or fall back to system-wide event delivery.
import AppKit
import CoreGraphics
import Foundation

func stop(_ text: String) -> Never {
    fputs(text + "\n", stderr)
    exit(2)
}

let pid = pid_t(CommandLine.arguments[1])!
let action = CommandLine.arguments[2]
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
    event.postToPid(pid)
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
case "enter": key(36)
case "escape": key(53)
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
case "confirm": key(36, [.maskCommand])
default: stop("Unknown action")
}
