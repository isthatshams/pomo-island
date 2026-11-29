// Renders the app icon (1024px) and the menu-bar template icon. Run: swift design/render-icons.swift
import AppKit

func png(_ size: Int, _ path: String, _ draw: (CGContext, CGFloat) -> Void) {
    let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: size, pixelsHigh: size, bitsPerSample: 8,
                               samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
                               bytesPerRow: 0, bitsPerPixel: 0)!
    let ctx = NSGraphicsContext(bitmapImageRep: rep)!
    NSGraphicsContext.current = ctx
    draw(ctx.cgContext, CGFloat(size))
    NSGraphicsContext.current = nil
    try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: path))
}

func rgb(_ hex: UInt32, _ a: CGFloat = 1) -> CGColor {
    CGColor(srgbRed: CGFloat((hex >> 16) & 0xff) / 255, green: CGFloat((hex >> 8) & 0xff) / 255,
            blue: CGFloat(hex & 0xff) / 255, alpha: a)
}

/// Island silhouette: flat top, fully rounded bottom, with concave shoulders.
func islandPath(x: CGFloat, top: CGFloat, w: CGFloat, h: CGFloat, ear: CGFloat) -> CGPath {
    // CG origin is bottom-left; `top` is the y of the top edge.
    let p = CGMutablePath()
    let r = h / 2
    let bottom = top - h
    p.move(to: CGPoint(x: x - ear, y: top))
    p.addLine(to: CGPoint(x: x + w + ear, y: top))
    p.addQuadCurve(to: CGPoint(x: x + w, y: top - ear), control: CGPoint(x: x + w, y: top))
    p.addLine(to: CGPoint(x: x + w, y: bottom + r))
    p.addArc(center: CGPoint(x: x + w - r, y: bottom + r), radius: r, startAngle: 0, endAngle: -.pi / 2, clockwise: true)
    p.addLine(to: CGPoint(x: x + r, y: bottom))
    p.addArc(center: CGPoint(x: x + r, y: bottom + r), radius: r, startAngle: -.pi / 2, endAngle: .pi, clockwise: true)
    p.addLine(to: CGPoint(x: x, y: top - ear))
    p.addQuadCurve(to: CGPoint(x: x - ear, y: top), control: CGPoint(x: x, y: top))
    p.closeSubpath()
    return p
}

let out = CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : "."

// ---------- App icon ----------
png(1024, "\(out)/app-icon.png") { c, s in
    // macOS icon grid: 824pt squircle centred in 1024 canvas
    let inset: CGFloat = 100
    let body = CGRect(x: inset, y: inset, width: s - inset * 2, height: s - inset * 2)
    let squircle = CGPath(roundedRect: body, cornerWidth: 186, cornerHeight: 186, transform: nil)

    // soft drop shadow
    c.saveGState()
    c.setShadow(offset: CGSize(width: 0, height: -12), blur: 28, color: rgb(0x0D0B1C, 0.35))
    c.addPath(squircle); c.setFillColor(rgb(0x1527ED)); c.fillPath()
    c.restoreGState()

    // electric-blue body with a gentle vertical gradient
    c.saveGState()
    c.addPath(squircle); c.clip()
    let g = CGGradient(colorsSpace: CGColorSpace(name: CGColorSpace.sRGB), colors: [rgb(0x3A47FF), rgb(0x1527ED), rgb(0x0E1AB8)] as CFArray, locations: [0, 0.55, 1])!
    c.drawLinearGradient(g, start: CGPoint(x: 0, y: body.maxY), end: CGPoint(x: 0, y: body.minY), options: [])
    // brand glow, lower right
    let glow = CGGradient(colorsSpace: CGColorSpace(name: CGColorSpace.sRGB), colors: [rgb(0x9E7BFF, 0.55), rgb(0x9E7BFF, 0)] as CFArray, locations: [0, 1])!
    c.drawRadialGradient(glow, startCenter: CGPoint(x: body.maxX - 120, y: body.minY + 120), startRadius: 0, endCenter: CGPoint(x: body.maxX - 120, y: body.minY + 120), endRadius: 420, options: [])

    // the island, hanging from the top edge
    let iw: CGFloat = 360, ih: CGFloat = 104
    c.addPath(islandPath(x: (s - iw) / 2, top: body.maxY, w: iw, h: ih, ear: 26))
    c.setFillColor(rgb(0x000000)); c.fillPath()
    // tiny progress ring + time bar inside the island
    let ringC = CGPoint(x: (s - iw) / 2 + 62, y: body.maxY - ih / 2 + 4)
    c.setLineWidth(11); c.setLineCap(.round)
    c.setStrokeColor(rgb(0xFFFFFF, 0.18)); c.addArc(center: ringC, radius: 22, startAngle: 0, endAngle: .pi * 2, clockwise: false); c.strokePath()
    c.setStrokeColor(rgb(0x6F7BFF)); c.addArc(center: ringC, radius: 22, startAngle: .pi / 2, endAngle: .pi / 2 - .pi * 1.4, clockwise: true); c.strokePath()
    c.setFillColor(rgb(0xFFFFFF, 0.92))
    c.addPath(CGPath(roundedRect: CGRect(x: (s + iw) / 2 - 150, y: ringC.y - 9, width: 100, height: 18), cornerWidth: 9, cornerHeight: 9, transform: nil)); c.fillPath()

    // large focus ring in the body
    let center = CGPoint(x: s / 2, y: body.midY - 70)
    c.setLineWidth(58)
    c.setStrokeColor(rgb(0xFFFFFF, 0.16)); c.addArc(center: center, radius: 190, startAngle: 0, endAngle: .pi * 2, clockwise: false); c.strokePath()
    c.setStrokeColor(rgb(0xFFFFFF)); c.addArc(center: center, radius: 190, startAngle: .pi / 2, endAngle: .pi / 2 - .pi * 1.5, clockwise: true); c.strokePath()
    c.restoreGState()

    // hairline highlight on the rim
    c.addPath(squircle); c.setStrokeColor(rgb(0xFFFFFF, 0.14)); c.setLineWidth(3); c.strokePath()
}

// ---------- Menu-bar template icon (black + alpha; macOS tints it) ----------
for (size, name) in [(18, "tray.png"), (36, "tray@2x.png")] {
    png(size, "\(out)/\(name)") { c, s in
        let k = s / 18
        // ring
        c.setStrokeColor(rgb(0x000000)); c.setLineWidth(1.8 * k)
        c.addArc(center: CGPoint(x: 9 * k, y: 8 * k), radius: 6.2 * k, startAngle: 0, endAngle: .pi * 2, clockwise: false); c.strokePath()
        // island at the top of the ring
        c.addPath(islandPath(x: 5.5 * k, top: 18 * k, w: 7 * k, h: 3.4 * k, ear: 0))
        c.setFillColor(rgb(0x000000)); c.fillPath()
        // hand
        c.setLineCap(.round); c.setLineWidth(1.8 * k)
        c.move(to: CGPoint(x: 9 * k, y: 8 * k)); c.addLine(to: CGPoint(x: 9 * k, y: 11.2 * k)); c.strokePath()
    }
}
print("ok")
