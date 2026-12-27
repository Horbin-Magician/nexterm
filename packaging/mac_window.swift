// Run only on a disposable macOS runner. Confirm the packaged app owns a
// full-size window without reading window titles, pixels, or other apps' data.
import AppKit
import CoreGraphics
import Foundation

let pid = pid_t(CommandLine.arguments[1])!
let deadline = Date().addingTimeInterval(30)
while Date() < deadline {
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements],
                                          kCGNullWindowID) as? [[String: Any]] ?? []
    for item in list {
        guard (item[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == pid,
              (item[kCGWindowLayer as String] as? NSNumber)?.intValue == 0,
              let size = item[kCGWindowBounds as String] as? [String: Any],
              let width = size["Width"] as? NSNumber,
              let height = size["Height"] as? NSNumber,
              width.intValue >= 600, height.intValue >= 400 else { continue }
        print("Observed Nexterm window \(width)x\(height)")
        Thread.sleep(forTimeInterval: 1)
        guard let app = NSRunningApplication(processIdentifier: pid), app.terminate() else {
            fputs("Could not request a normal exit\n", stderr)
            exit(2)
        }
        exit(0)
    }
    Thread.sleep(forTimeInterval: 0.15)
}
fputs("Packaged app did not show its window\n", stderr)
exit(1)
