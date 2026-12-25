import AppKit

/// The magnifier next to the mouse during selection: enlarged pixels, with the
/// position and color of the one in the middle. Same layout as on Windows.
struct CaptureLoupe {
  /// Pixels across and down. Odd, so that one is in the middle.
  static let columns = 21
  static let rows = 15
  static let cell: CGFloat = 8
  static let gap: CGFloat = 20
  static let textHeight: CGFloat = 44
  /// Small enough for the longest color value.
  static var font: NSFont { .monospacedDigitSystemFont(ofSize: 11, weight: .regular) }
  /// Where the color value starts, right of its swatch.
  static let labelInset: CGFloat = 25
  static let size = CGSize(
    width: CGFloat(columns) * cell + 2,
    height: CGFloat(rows) * cell + textHeight + 2
  )

  struct Pixel: Equatable {
    let red: UInt8
    let green: UInt8
    let blue: UInt8

    var label: String {
      String(format: "#%02X%02X%02X  %d, %d, %d", red, green, blue, red, green, blue)
    }
  }

  /// Column and row in the image, counted from the top left.
  let x: Int
  let y: Int
  let pixel: Pixel
  private let magnified: CGImage

  /// Fails only if the bitmap context cannot be created.
  init?(image: CGImage, x: Int, y: Int) {
    let area = CGRect(
      x: x - Self.columns / 2, y: y - Self.rows / 2,
      width: Self.columns, height: Self.rows)
    let visible = area.intersection(
      CGRect(x: 0, y: 0, width: image.width, height: image.height))
    guard
      let space = CGColorSpace(name: CGColorSpace.sRGB),
      let context = CGContext(
        data: nil, width: Self.columns, height: Self.rows,
        bitsPerComponent: 8, bytesPerRow: Self.columns * 4, space: space,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue),
      let part = visible.isEmpty ? nil : image.cropping(to: visible)
    else { return nil }
    // Beyond the edge of the screen it stays dark.
    context.setFillColor(CGColor(srgbRed: 0.12, green: 0.12, blue: 0.11, alpha: 1))
    context.fill(CGRect(x: 0, y: 0, width: Self.columns, height: Self.rows))
    context.interpolationQuality = .none
    context.draw(
      part,
      in: CGRect(
        x: visible.minX - area.minX, y: area.maxY - visible.maxY,
        width: visible.width, height: visible.height))
    guard let result = context.makeImage(), let data = context.data else { return nil }
    let bytes = data.assumingMemoryBound(to: UInt8.self)
    let middle = (Self.rows / 2 * Self.columns + Self.columns / 2) * 4
    self.x = x
    self.y = y
    pixel = Pixel(red: bytes[middle], green: bytes[middle + 1], blue: bytes[middle + 2])
    magnified = result
  }

  /// Below and right of the mouse, or on the other side where the screen ends.
  static func frame(mouse: CGPoint, bounds: CGRect) -> CGRect {
    let area = bounds.insetBy(dx: 4, dy: 4)
    var origin = CGPoint(x: mouse.x + gap, y: mouse.y - gap - size.height)
    if origin.x + size.width > area.maxX { origin.x = mouse.x - gap - size.width }
    if origin.y < area.minY { origin.y = mouse.y + gap }
    origin.x = max(area.minX, min(origin.x, area.maxX - size.width))
    origin.y = max(area.minY, min(origin.y, area.maxY - size.height))
    return CGRect(
      origin: CGPoint(x: origin.x.rounded(), y: origin.y.rounded()), size: size)
  }

  @MainActor
  func draw(in frame: CGRect, context: CGContext, accent: NSColor) {
    let (cell, columns, rows) = (Self.cell, Self.columns, Self.rows)
    context.saveGState()
    defer { context.restoreGState() }
    NSColor(srgbRed: 0.12, green: 0.12, blue: 0.11, alpha: 1).setFill()
    frame.fill()

    let view = CGRect(
      x: frame.minX + 1, y: frame.minY + 1 + Self.textHeight,
      width: CGFloat(columns) * cell, height: CGFloat(rows) * cell)
    context.interpolationQuality = .none
    context.draw(magnified, in: view)

    let middle = CGRect(
      x: view.minX + CGFloat(columns / 2) * cell,
      y: view.minY + CGFloat(rows / 2) * cell,
      width: cell, height: cell)
    accent.withAlphaComponent(0.35).setFill()
    for bar in [
      CGRect(x: view.minX, y: middle.minY, width: middle.minX - view.minX, height: cell),
      CGRect(x: middle.maxX, y: middle.minY, width: view.maxX - middle.maxX, height: cell),
      CGRect(x: middle.minX, y: view.minY, width: cell, height: middle.minY - view.minY),
      CGRect(x: middle.minX, y: middle.maxY, width: cell, height: view.maxY - middle.maxY),
    ] {
      bar.fill(using: .sourceOver)
    }
    NSColor.black.setStroke()
    NSBezierPath(rect: middle.insetBy(dx: -0.5, dy: -0.5)).stroke()
    NSColor.white.setStroke()
    NSBezierPath(rect: middle.insetBy(dx: -1.5, dy: -1.5)).stroke()
    NSColor.white.withAlphaComponent(0.5).setStroke()
    NSBezierPath(rect: frame.insetBy(dx: 0.5, dy: 0.5)).stroke()

    let attributes: [NSAttributedString.Key: Any] = [
      .font: Self.font,
      .foregroundColor: NSColor.white.withAlphaComponent(0.92),
    ]
    ("X \(x)   Y \(y)" as NSString).draw(
      at: CGPoint(x: view.minX + 8, y: frame.minY + 23), withAttributes: attributes)
    let swatch = CGRect(x: view.minX + 8, y: frame.minY + 8, width: 10, height: 10)
    NSColor(
      srgbRed: CGFloat(pixel.red) / 255, green: CGFloat(pixel.green) / 255,
      blue: CGFloat(pixel.blue) / 255, alpha: 1
    ).setFill()
    swatch.fill()
    NSColor.white.withAlphaComponent(0.6).setStroke()
    NSBezierPath(rect: swatch.insetBy(dx: 0.5, dy: 0.5)).stroke()
    (pixel.label as NSString).draw(
      at: CGPoint(x: frame.minX + Self.labelInset, y: frame.minY + 6), withAttributes: attributes)
  }
}
