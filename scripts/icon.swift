// Draws the Metal app icon as a 1024x1024 PNG: a macOS-style rounded square in the brand blue
// with the "Agents" glyph (two boxes joined by an elbow line) in white.
//
// Usage: swift scripts/icon.swift <out.png>
import AppKit
import CoreGraphics

let size = 1024
guard CommandLine.arguments.count == 2 else {
    FileHandle.standardError.write(Data("usage: swift scripts/icon.swift <out.png>\n".utf8))
    exit(2)
}
let out = CommandLine.arguments[1]

let space = CGColorSpace(name: CGColorSpace.sRGB)!
guard let ctx = CGContext(
    data: nil, width: size, height: size, bitsPerComponent: 8, bytesPerRow: 0, space: space,
    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
) else {
    FileHandle.standardError.write(Data("could not create a bitmap context\n".utf8))
    exit(1)
}

func color(_ hex: UInt32, _ alpha: CGFloat = 1) -> CGColor {
    CGColor(
        red: CGFloat((hex >> 16) & 0xff) / 255, green: CGFloat((hex >> 8) & 0xff) / 255,
        blue: CGFloat(hex & 0xff) / 255, alpha: alpha)
}

// The tile: about 824 px wide, centred, corner radius about 185 (the macOS icon grid).
let side: CGFloat = 824
let inset = (CGFloat(size) - side) / 2
let tile = CGRect(x: inset, y: inset, width: side, height: side)
let tilePath = CGPath(roundedRect: tile, cornerWidth: 185, cornerHeight: 185, transform: nil)

// A soft shadow under the tile, as system icons have.
ctx.saveGState()
ctx.setShadow(offset: CGSize(width: 0, height: -10), blur: 24, color: color(0x000000, 0.28))
ctx.setFillColor(color(0x0a64d6))
ctx.addPath(tilePath)
ctx.fillPath()
ctx.restoreGState()

// The fill: #0a64d6 at the top, a slightly darker blue at the bottom.
ctx.saveGState()
ctx.addPath(tilePath)
ctx.clip()
let gradient = CGGradient(colorsSpace: space, colors: [color(0x0a64d6), color(0x0750b0)] as CFArray, locations: [0, 1])!
ctx.drawLinearGradient(gradient, start: CGPoint(x: 0, y: tile.maxY), end: CGPoint(x: 0, y: tile.minY), options: [])
ctx.restoreGState()

// The glyph lives in a 16-unit box with y pointing down; it fills about 55% of the square.
let unit: CGFloat = CGFloat(size) * 0.55 / 16
let glyphWidth = 16 * unit
let origin = CGPoint(x: (CGFloat(size) - glyphWidth) / 2, y: (CGFloat(size) - glyphWidth) / 2)
func point(_ x: CGFloat, _ y: CGFloat) -> CGPoint {
    // Flip y: the context's origin is at the bottom left.
    CGPoint(x: origin.x + x * unit, y: origin.y + (16 - y) * unit)
}

let glyph = CGMutablePath()
// M3 2.5h4v3H3z
glyph.move(to: point(3, 2.5))
glyph.addLine(to: point(7, 2.5))
glyph.addLine(to: point(7, 5.5))
glyph.addLine(to: point(3, 5.5))
glyph.closeSubpath()
// M9 10.5h4v3H9z
glyph.move(to: point(9, 10.5))
glyph.addLine(to: point(13, 10.5))
glyph.addLine(to: point(13, 13.5))
glyph.addLine(to: point(9, 13.5))
glyph.closeSubpath()
// M5 5.5V12h4
glyph.move(to: point(5, 5.5))
glyph.addLine(to: point(5, 12))
glyph.addLine(to: point(9, 12))

ctx.setStrokeColor(color(0xffffff))
ctx.setLineWidth(1.5 * unit)
ctx.setLineCap(.round)
ctx.setLineJoin(.round)
ctx.addPath(glyph)
ctx.strokePath()

guard let image = ctx.makeImage(),
    let png = NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:])
else {
    FileHandle.standardError.write(Data("could not encode the PNG\n".utf8))
    exit(1)
}
do {
    try png.write(to: URL(fileURLWithPath: out))
} catch {
    FileHandle.standardError.write(Data("could not write \(out): \(error)\n".utf8))
    exit(1)
}
