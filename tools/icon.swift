// Draws muman's app icon: swift tools/icon.swift assets/icon.png   (1024 x 1024)
// A warm glowing orb (the human) crossed by a voice waveform (the machine), on a dark tile.
import AppKit

let size: CGFloat = 1024
let image = NSImage(size: NSSize(width: size, height: size))
image.lockFocus()
let context = NSGraphicsContext.current!.cgContext
let space = CGColorSpaceCreateDeviceRGB()
func colour(_ r: CGFloat, _ g: CGFloat, _ b: CGFloat, _ a: CGFloat = 1) -> CGColor {
    CGColor(colorSpace: space, components: [r, g, b, a])!
}

// the tile: macOS leaves a margin around icons, with softly rounded corners
let tile = CGRect(x: 100, y: 100, width: 824, height: 824)
let shape = CGPath(roundedRect: tile, cornerWidth: 186, cornerHeight: 186, transform: nil)
context.saveGState()
context.setShadow(offset: CGSize(width: 0, height: -14), blur: 36, color: colour(0, 0, 0, 0.45))
context.addPath(shape); context.setFillColor(colour(0.07, 0.06, 0.10)); context.fillPath()
context.restoreGState()
context.saveGState()
context.addPath(shape); context.clip()
let night = CGGradient(colorsSpace: space, colors: [colour(0.17, 0.13, 0.24), colour(0.05, 0.045, 0.08)] as CFArray, locations: [0, 1])!
context.drawLinearGradient(night, start: CGPoint(x: 512, y: 924), end: CGPoint(x: 512, y: 100), options: [])

// the orb
let centre = CGPoint(x: 512, y: 540)
let glow = CGGradient(colorsSpace: space, colors: [colour(1.0, 0.55, 0.40, 0.55), colour(1.0, 0.55, 0.40, 0)] as CFArray, locations: [0, 1])!
context.drawRadialGradient(glow, startCenter: centre, startRadius: 40, endCenter: centre, endRadius: 400, options: [])
let orb = CGGradient(colorsSpace: space, colors: [colour(1.0, 0.80, 0.62), colour(0.97, 0.45, 0.45), colour(0.55, 0.28, 0.62)] as CFArray, locations: [0, 0.55, 1])!
context.saveGState()
context.addEllipse(in: CGRect(x: centre.x - 215, y: centre.y - 215, width: 430, height: 430)); context.clip()
context.drawRadialGradient(orb, startCenter: CGPoint(x: centre.x - 60, y: centre.y + 80), startRadius: 10,
                           endCenter: centre, endRadius: 250, options: [.drawsAfterEndLocation])
context.restoreGState()

// the voice: a row of rounded bars across the orb
let heights: [CGFloat] = [70, 130, 200, 290, 200, 130, 70]
let bar: CGFloat = 34, gap: CGFloat = 22
let start = 512 - (CGFloat(heights.count) * bar + CGFloat(heights.count - 1) * gap) / 2
for (i, h) in heights.enumerated() {
    let rect = CGRect(x: start + CGFloat(i) * (bar + gap), y: centre.y - h / 2, width: bar, height: h)
    context.saveGState()
    context.setShadow(offset: CGSize(width: 0, height: -6), blur: 14, color: colour(0.25, 0.05, 0.2, 0.35))
    context.addPath(CGPath(roundedRect: rect, cornerWidth: bar / 2, cornerHeight: bar / 2, transform: nil))
    context.setFillColor(colour(1, 0.98, 0.96)); context.fillPath()
    context.restoreGState()
}
context.restoreGState()
image.unlockFocus()

let bitmap = NSBitmapImageRep(data: image.tiffRepresentation!)!
try! bitmap.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: CommandLine.arguments[1]))
