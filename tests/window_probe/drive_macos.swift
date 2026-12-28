// Presses, types, and clicks at the probe window on a real macOS desktop, and
// checks what the probe says it heard. Pictures and output go to a folder.
//
//     swift drive_macos.swift PROBE FOLDER

import AppKit
import CoreGraphics
import Foundation

let probePath = CommandLine.arguments[1]
let folder = CommandLine.arguments[2]
var failures: [String] = []

// The numbers of the keys used, by what they type or are called.
let keys: [String: CGKeyCode] = [
    "h": 4, "e": 14, "l": 37, "o": 31, " ": 49, "1": 18, "a": 0, "c": 8, "v": 9, "q": 12, "j": 38,
    "enter": 36, "down": 125, "end": 119, "escape": 53, "f1": 122, "f2": 120, "f3": 99,
    "f4": 118, "f5": 96, "f6": 97, "f7": 98, "f8": 100, "f9": 101, "f10": 109, "f11": 103,
    "f12": 111, "pageup": 116, "pagedown": 121,
]

func rest(_ seconds: Double) { Thread.sleep(forTimeInterval: seconds) }

/// Held with the keys that the desktop has a use for on their own (F11 shows
/// it), which the probe takes with any others.
let mine: CGEventFlags = [.maskControl, .maskAlternate]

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

    /// Waits until something holds.
    func wait(_ what: String, _ holds: () -> Bool) {
        let end = Date().addingTimeInterval(5)
        while !holds() && Date() < end { rest(0.1) }
        check(what, holds())
    }

    /// Where the probe's windows are, the front one first.
    var windows: [CGRect] { windows(above: false) }

    /// Those windows, or the ones kept above all others.
    func windows(above: Bool) -> [CGRect] {
        let layer = Int(CGWindowLevelForKey(above ? .floatingWindow : .normalWindow))
        let all = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID)
        return (all as? [[String: Any]] ?? []).filter {
            $0[kCGWindowOwnerPID as String] as? Int32 == process.processIdentifier
                && $0[kCGWindowLayer as String] as? Int == layer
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

/// What the system says keeps it awake.
func assertions() -> String {
    let asked = Process()
    let answer = Pipe()
    asked.executableURL = URL(fileURLWithPath: "/usr/bin/pmset")
    asked.arguments = ["-g", "assertions"]
    asked.standardOutput = answer
    try? asked.run()
    let said = answer.fileHandleForReading.readDataToEndOfFile()
    asked.waitUntilExit()
    return String(decoding: said, as: UTF8.self)
}

/// Windows that belong to one, sizes, what is asked of the desktop, and what
/// goes to other apps and comes from them.
func tryFamily() {
    let run = Run("family", [])
    run.expect("drawn 360x200", within: 30)
    rest(2)
    let title = run.frame.height - 200
    let screen = CGDisplayBounds(CGMainDisplayID())
    press("f10")
    run.expect("display \(Int(screen.width))x\(Int(screen.height)) at 0,0")

    let before = run.frame
    press("f5")
    run.wait("sized by the app") {
        run.frame.size == CGSize(width: 420, height: 260 + title)
    }
    run.check("its top left corner stays \(run.frame)", run.frame.origin == before.origin)
    // Not its corner: that is round, and a press beside it is the desktop's.
    let edge = CGPoint(x: run.frame.maxX - 1, y: run.frame.minY + title + 50)
    press("f6")
    rest(0.5)
    drag(edge, by: 60, 0)
    run.check("not sized by the user \(run.frame)", run.frame.width == 420)
    press("f6")
    press("f9")
    run.wait("above others") { run.windows(above: true).count == 1 }
    press("f9")
    run.wait("no longer above") { run.windows(above: true).isEmpty }

    let reason = "Showing something to watch"
    press("f8")
    run.wait("keeps the screen awake") { assertions().contains(reason) }
    press("f8")
    run.wait("lets it sleep") { !assertions().contains(reason) }

    press("f4")
    run.wait("opens a modal window") { run.windows.count == 2 }
    rest(1)
    run.picture("1-modal")
    let modal = run.windows.first { $0.width == 220 } ?? .zero
    let parent = run.windows.first { $0.width == 420 } ?? .zero
    let inert = CGPoint(x: parent.minX + 20, y: parent.minY + title + 80)
    var told = run.output.count
    click(inert)
    run.check(
        "a modal window holds back a press",
        !run.output.dropFirst(told).contains("pressed: true"))
    run.check("it stays above the probe", run.windows.first?.width == 220)
    // Its close button.
    click(CGPoint(x: modal.minX + 16, y: modal.minY + title / 2))
    run.expect("closed another")
    run.wait("the modal window is gone") { run.windows.count == 1 }
    told = run.output.count
    click(inert)
    run.expect("pressed: true", since: told)

    let pasteboard = NSPasteboard.general
    press("f11", mine)
    run.expect("copied an image: Ok")
    let image = NSImage(pasteboard: pasteboard)
    run.check(
        "another app pastes the image", image?.representations.first?.pixelsWide == 300)
    press("f12", mine)
    run.expect("cut a file: Ok")
    let file = pasteboard.string(forType: .fileURL) ?? ""
    run.check("another app pastes the file \(file)", !file.isEmpty)
    press("pagedown")
    run.expect("] Cut")
    pasteboard.clearContents()
    pasteboard.writeObjects([URL(fileURLWithPath: "/usr/bin/true") as NSURL])
    press("pagedown")
    run.expect("true\"] Copy")
    let small = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: 5, pixelsHigh: 4, bitsPerSample: 8, samplesPerPixel: 4,
        hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0,
        bitsPerPixel: 0)!
    pasteboard.clearContents()
    pasteboard.setData(small.representation(using: .png, properties: [:])!, forType: .png)
    press("pagedown")
    run.expect("clipboard image 5x4")

    told = run.output.count
    press("pageup")
    drag(run.at(100, 150, title: title), by: 60, 20)
    run.expect("drags an image: true", since: told)
    run.expect("input ImageDropped(ImageInput { image: Image { height: 300", since: told)

    // What bounces cannot be asked, but asking for it must do no harm.
    press("f7")
    press("f3")
    run.wait("opens a second window") { run.windows.count == 2 }
    run.picture("2-end")
    run.end()
}

try? FileManager.default.createDirectory(atPath: folder, withIntermediateDirectories: true)
tryFramed()
tryFrameless()
tryFamily()
print(failures.isEmpty ? "all well" : "\(failures.count) failed")
exit(failures.isEmpty ? 0 : 1)
