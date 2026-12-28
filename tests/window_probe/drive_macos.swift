// Presses, types, and clicks at the probe window on a real macOS desktop, and
// checks what the probe says it heard. Pictures and output go to a folder.
//
//     swift drive_macos.swift PROBE FOLDER

import CoreGraphics
import Foundation

let probePath = CommandLine.arguments[1]
let folder = CommandLine.arguments[2]
var failures: [String] = []

// The numbers of the keys used, by what they type or are called.
let keys: [String: CGKeyCode] = [
    "h": 4, "e": 14, "l": 37, "o": 31, " ": 49, "1": 18, "a": 0, "c": 8, "v": 9, "q": 12, "j": 38,
    "enter": 36, "down": 125, "end": 119, "escape": 53, "f1": 122, "f2": 120, "f3": 99,
]

func rest(_ seconds: Double) { Thread.sleep(forTimeInterval: seconds) }

func press(_ key: String, _ flags: CGEventFlags = []) {
    for isDown in [true, false] {
        let event = CGEvent(keyboardEventSource: nil, virtualKey: keys[key]!, keyDown: isDown)!
        event.flags = flags
        event.post(tap: .cghidEventTap)
        rest(0.05)
    }
}

func type(_ text: String) {
    for c in text { press(c.lowercased(), c.isUppercase ? .maskShift : []) }
}

func mouse(_ kind: CGEventType, _ at: CGPoint, _ button: CGMouseButton = .left) {
    let event = CGEvent(
        mouseEventSource: nil, mouseType: kind, mouseCursorPosition: at, mouseButton: button)!
    event.setIntegerValueField(.mouseEventClickState, value: 1)
    event.post(tap: .cghidEventTap)
    rest(0.08)
}

func click(_ at: CGPoint, right: Bool = false) {
    mouse(.mouseMoved, at)
    mouse(right ? .rightMouseDown : .leftMouseDown, at, right ? .right : .left)
    mouse(right ? .rightMouseUp : .leftMouseUp, at, right ? .right : .left)
    rest(0.5)
}

func drag(_ from: CGPoint, by x: CGFloat, _ y: CGFloat) {
    mouse(.mouseMoved, from)
    mouse(.leftMouseDown, from)
    for step in 1...10 {
        let part = CGFloat(step) / 10
        mouse(.leftMouseDragged, CGPoint(x: from.x + x * part, y: from.y + y * part))
    }
    mouse(.leftMouseUp, CGPoint(x: from.x + x, y: from.y + y))
    rest(1)
}

/// One run of the probe.
final class Run {
    let name: String
    let process = Process()
    let outputPath: String

    init(_ name: String, _ arguments: [String]) {
        self.name = name
        outputPath = "\(folder)/\(name).log"
        FileManager.default.createFile(atPath: outputPath, contents: nil)
        let output = FileHandle(forWritingAtPath: outputPath)!
        process.executableURL = URL(fileURLWithPath: probePath)
        process.arguments = arguments
        process.standardOutput = output
        process.standardError = output
        try! process.run()
    }

    var output: String { (try? String(contentsOfFile: outputPath, encoding: .utf8)) ?? "" }

    /// Waits until the probe said `line`, after what it had said at `since`.
    func expect(_ line: String, since: Int = 0, within seconds: Double = 5) {
        let end = Date().addingTimeInterval(seconds)
        while Date() < end {
            if output.dropFirst(since).contains(line) {
                print("ok   \(name): \(line)")
                return
            }
            rest(0.1)
        }
        fail("never said \"\(line)\"")
    }

    func check(_ what: String, _ holds: Bool) {
        if holds { print("ok   \(name): \(what)") } else { fail(what) }
    }

    func fail(_ why: String) {
        print("FAIL \(name): \(why)")
        failures.append("\(name): \(why)")
    }

    func picture(_ of: String) {
        let shot = Process()
        shot.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
        shot.arguments = ["-x", "\(folder)/\(name)-\(of).png"]
        try? shot.run()
        shot.waitUntilExit()
    }

    /// Where the probe's windows are, the front one first.
    var windows: [CGRect] {
        let all = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID)
        return (all as? [[String: Any]] ?? []).filter {
            $0[kCGWindowOwnerPID as String] as? Int32 == process.processIdentifier
                && $0[kCGWindowLayer as String] as? Int == 0
        }.compactMap {
            CGRect(dictionaryRepresentation: $0[kCGWindowBounds as String] as! CFDictionary)
        }
    }

    /// Where the probe's one window is.
    var frame: CGRect { windows.first ?? .zero }

    /// `x` and `y` of the content, 200 points tall at start.
    func at(_ x: CGFloat, _ y: CGFloat, title: CGFloat) -> CGPoint {
        CGPoint(x: frame.minX + x, y: frame.minY + title + y)
    }

    func end() {
        press("q", .maskCommand)
        expect("asked to close")
        expect("ended")
        rest(1)
        if process.isRunning {
            process.terminate()
            fail("did not end")
        } else {
            check("ended well (\(process.terminationStatus))", process.terminationStatus == 0)
        }
    }
}

func tryFramed() {
    let run = Run("framed", [])
    run.expect("drawn 360x200", within: 30)
    rest(2)
    run.picture("1-open")
    print("windows \(run.windows)")
    let title = run.frame.height - 200
    run.check("has a title bar (\(title))", title > 15 && title < 60)
    run.expect("input FocusGained")

    click(run.at(100, 34, title: title))
    type("Hello 1")
    run.expect("text Hello 1")
    press("a", .maskCommand)
    press("c", .maskCommand)
    press("end")
    press("v", .maskCommand)
    run.expect("text Hello 1Hello 1")
    run.picture("2-typed")

    let wheel = CGEvent(
        scrollWheelEvent2Source: nil, units: .line, wheelCount: 1, wheel1: -3, wheel2: 0, wheel3: 0)!
    wheel.post(tap: .cghidEventTap)
    run.expect("input Wheel")

    click(run.at(200, 60, title: title), right: true)
    run.picture("3-menu")
    print("windows \(run.windows)")
    run.check("the menu has a window", run.windows.count == 2)
    let window = run.windows.last ?? .zero
    let below = CGPoint(x: window.minX + 220, y: window.minY + title + 260)
    mouse(.mouseMoved, below)
    rest(0.3)
    run.picture("4-menu-below")
    click(below)
    run.expect("chose ")
    click(run.at(200, 60, title: title), right: true)
    click(CGPoint(x: run.windows.last!.midX, y: run.windows.last!.minY + title / 2))
    run.expect("menu closed")

    // The Probe menu comes after the apple and the app's own.
    click(CGPoint(x: 185, y: 15))
    rest(0.5)
    run.picture("4-menu-bar")
    press("down")
    press("enter")
    run.expect("command probe.greet")
    let told = run.output.count
    press("j", .maskCommand)
    run.expect("input Key(Key { code: Char('j')", since: told)
    run.check(
        "its key is the window's", !run.output.dropFirst(told).contains("command probe.greet"))

    let before = run.frame
    drag(run.at(100, 150, title: title), by: 80, 50)
    let after = run.frame
    run.check(
        "moved from \(before.origin) to \(after.origin)",
        abs(after.minX - before.minX - 80) < 12 && abs(after.minY - before.minY - 50) < 12)
    let said = run.output.count
    click(run.at(100, 34, title: title))
    run.expect("pressed: false", since: said)

    let small = run.frame
    drag(CGPoint(x: small.maxX - 1, y: small.maxY - 1), by: 90, 60)
    run.picture("5-resized")
    run.check(
        "sized from \(small.size) to \(run.frame.size)",
        run.frame.width > small.width + 60 && run.frame.height > small.height + 30)
    let size = run.frame.size
    run.expect("drawn \(Int(size.width))x\(Int(size.height - title))")

    press("f1")
    rest(2)
    run.picture("6-maximized")
    let screen = CGDisplayBounds(CGMainDisplayID())
    run.check("fills the desktop \(run.frame)", run.frame.width > screen.width - 20)
    press("f1")
    rest(2)
    run.check("back from it \(run.frame)", run.frame.width == size.width)

    press("f2")
    rest(4)
    run.picture("7-fullscreen")
    run.expect("drawn \(Int(screen.width))x")
    press("f2")
    rest(4)
    run.check("back from full screen \(run.frame)", run.frame.width == size.width)

    press("f3")
    rest(2)
    run.picture("8-second")
    run.check("has two windows", run.windows.count == 2)
    run.end()
}

func tryFrameless() {
    let run = Run("frameless", ["frameless"])
    run.expect("drawn 360x200", within: 30)
    rest(2)
    run.picture("1-open")
    run.check("has no title bar (\(run.frame.height))", run.frame.height == 200)
    type("Hello")
    run.expect("text Hello")
    let before = run.frame
    drag(run.at(100, 150, title: 0), by: 80, 50)
    run.check("moved by its content \(run.frame)", abs(run.frame.minX - before.minX - 80) < 12)
    let small = run.frame
    drag(CGPoint(x: small.maxX - 1, y: small.midY), by: 90, 0)
    run.picture("2-resized")
    run.check("sized by its edge \(run.frame)", run.frame.width > small.width + 60)
    run.end()
}

try? FileManager.default.createDirectory(atPath: folder, withIntermediateDirectories: true)
tryFramed()
tryFrameless()
print(failures.isEmpty ? "all well" : "\(failures.count) failed")
exit(failures.isEmpty ? 0 : 1)
