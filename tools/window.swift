// muman's window: shows the face page served by the Rust program.
// Quits when the window is closed, or when stdin closes (muman ended).
// `window URL picture.png` saves what the window shows and quits, for checking.
import AppKit
import WebKit

let args = CommandLine.arguments
guard args.count >= 2, let url = URL(string: args[1]) else { print("usage: window URL"); exit(2) }

final class App: NSObject, NSApplicationDelegate {
    func applicationShouldTerminateAfterLastWindowClosed(_: NSApplication) -> Bool { true }
}

let app = NSApplication.shared
let delegate = App()
app.delegate = delegate
app.setActivationPolicy(.regular)

// A menu, so that Cmd+Q works.
let menu = NSMenu(), item = NSMenuItem(), items = NSMenu()
items.addItem(withTitle: "Quit muman", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
item.submenu = items
menu.addItem(item)
app.mainMenu = menu

let size = NSRect(x: 0, y: 0, width: 600, height: 720)
let window = NSWindow(contentRect: size, styleMask: [.titled, .closable, .miniaturizable, .resizable],
                      backing: .buffered, defer: false)
window.title = "muman"
window.backgroundColor = NSColor(red: 0.08, green: 0.075, blue: 0.10, alpha: 1)
let page = WKWebView(frame: size)
window.contentView = page
window.makeFirstResponder(page) // so keys reach the page
window.center()
window.makeKeyAndOrderFront(nil)
app.activate(ignoringOtherApps: true)
page.load(URLRequest(url: url))

if args.count > 2 {
    DispatchQueue.main.asyncAfter(deadline: .now() + 6) {
        page.takeSnapshot(with: nil) { image, _ in
            if let tiff = image?.tiffRepresentation, let bitmap = NSBitmapImageRep(data: tiff) {
                try? bitmap.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: args[2]))
            }
            exit(0)
        }
    }
} else {
    DispatchQueue.global().async {
        while readLine() != nil {}
        exit(0)
    }
}
app.run()
