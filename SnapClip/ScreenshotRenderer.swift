import AppKit
import CoreGraphics
import CoreImage
import Foundation
import ImageIO
import UniformTypeIdentifiers

/// CIContext is expensive to create (it sets up a Metal device and caches);
/// Apple recommends creating one and reusing it.
enum SharedCIContext {
  static let shared = CIContext(options: [.workingColorSpace: NSNull()])
}

enum ScreenshotRendererError: LocalizedError, Equatable {
  case invalidImage

  var errorDescription: String? {
    tr("无法读取或生成截图 PNG。", "Couldn't read or create the screenshot PNG.")
  }
}

protocol ScreenshotRendering: Sendable {
  func render(
    sourcePNG: Data,
    cropRect: CGRect,
    annotations: [EditorAnnotation]
  ) async throws -> Data
}

struct ScreenshotRenderer: ScreenshotRendering {
  func render(
    sourcePNG: Data,
    cropRect: CGRect,
    annotations: [EditorAnnotation]
  ) async throws -> Data {
    try await Task.detached(priority: .userInitiated) {
      try Self.renderSync(
        sourcePNG: sourcePNG,
        cropRect: cropRect,
        annotations: annotations
      )
    }.value
  }

  static func renderSync(
    sourcePNG: Data,
    cropRect: CGRect,
    annotations: [EditorAnnotation]
  ) throws -> Data {
    guard let sourceImage = Self.decodeSourceImage(sourcePNG) else {
      throw ScreenshotRendererError.invalidImage
    }
    guard cropRect.width > 0, cropRect.height > 0 else {
      throw ScreenshotRendererError.invalidImage
    }

    let outputWidth = Int(cropRect.width.rounded())
    let outputHeight = Int(cropRect.height.rounded())
    guard outputWidth > 0, outputHeight > 0 else {
      throw ScreenshotRendererError.invalidImage
    }

    let colorSpace = CGColorSpace(name: CGColorSpace.sRGB)
      ?? CGColorSpaceCreateDeviceRGB()
    guard let context = CGContext(
      data: nil,
      width: outputWidth,
      height: outputHeight,
      bitsPerComponent: 8,
      bytesPerRow: 0,
      space: colorSpace,
      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
    ) else {
      throw ScreenshotRendererError.invalidImage
    }

    context.setShouldAntialias(true)
    context.setAllowsAntialiasing(true)

    let previousGraphicsContext = NSGraphicsContext.current
    NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: false)
    defer {
      NSGraphicsContext.current = previousGraphicsContext
    }

    let sourceSize = CGSize(width: sourceImage.width, height: sourceImage.height)
    let sourceRect = CGRect(origin: .zero, size: sourceSize)
    let cropImageRect = CGRect(
      x: cropRect.minX,
      y: cropRect.minY,
      width: cropRect.width,
      height: cropRect.height
    )
    guard let croppedSource = sourceImage.cropping(to: cropImageRect) else {
      throw ScreenshotRendererError.invalidImage
    }
    context.draw(
      croppedSource,
      in: CGRect(x: 0, y: 0, width: CGFloat(outputWidth), height: CGFloat(outputHeight))
    )
    let outputRect = CGRect(
      x: 0,
      y: 0,
      width: CGFloat(outputWidth),
      height: CGFloat(outputHeight)
    )

    // Quartz context origin is bottom-left. Map top-left model coordinates to CG
    // coordinates by y' = cropHeight - y - cropRect.minY.
    func modelPoint(_ point: CGPoint) -> CGPoint {
      CGPoint(
        x: point.x - cropRect.minX,
        y: CGFloat(outputHeight) - (point.y - cropRect.minY)
      )
    }
    func modelRect(_ rect: CGRect) -> CGRect {
      CGRect(
        x: rect.minX - cropRect.minX,
        y: CGFloat(outputHeight) - (rect.maxY - cropRect.minY),
        width: rect.width,
        height: rect.height
      )
    }

    var pixelatedCache: [CGFloat: CGImage] = [:]
    for case .mosaic(let annotation) in annotations {
      let covered = MosaicBrushGeometry.coveredPath(
        points: annotation.points.map(modelPoint),
        width: annotation.style.renderedBrushWidthInPixels,
        mode: annotation.style.mode
      )
      guard !covered.isEmpty else { continue }

      switch annotation.style.mode {
      case .blackout:
        context.saveGState()
        context.addPath(covered)
        context.setFillColor(CGColor(gray: 0, alpha: 1))
        context.fillPath()
        context.restoreGState()
      case .pixelate:
        let pixelScale = max(1, annotation.style.renderedPixelScaleInPixels)
        let pixelated: CGImage
        if let cached = pixelatedCache[pixelScale] {
          pixelated = cached
        } else {
          guard let created = Self.pixelated(sourceImage, scale: pixelScale) else {
            continue
          }
          pixelated = created
          pixelatedCache[pixelScale] = created
        }
        context.saveGState()
        context.addPath(covered)
        context.clip()
        let croppedPixelated = pixelated.cropping(to: cropImageRect) ?? pixelated
        context.draw(croppedPixelated, in: outputRect)
        context.restoreGState()
      }
    }

    let highlights = annotations.compactMap { annotation -> HighlightAnnotation? in
      if case .highlight(let value) = annotation { return value }
      return nil
    }
    HighlightGeometry.drawMask(
      over: outputRect,
      openings: highlights.map {
        .init(
          rect: modelRect($0.rect),
          shape: $0.style.shape,
          maximumCornerRadius: $0.style.maximumCornerRadiusInPixels
        )
      },
      opacity: highlights.last?.style.opacity ?? 0,
      in: context
    )

    for annotation in annotations {
      switch annotation {
      case .rectangle(let value):
        drawShapeRect(
          modelRect(value.rect),
          style: value.style,
          context: context,
          kind: .rectangle,
          rotationDegrees: value.rotationDegrees
        )
      case .ellipse(let value):
        drawShapeRect(
          modelRect(value.rect),
          style: value.style,
          context: context,
          kind: .ellipse,
          rotationDegrees: value.rotationDegrees
        )
      case .line(let value):
        drawLine(
          start: modelPoint(value.start),
          end: modelPoint(value.end),
          style: value.style,
          context: context,
          arrow: false
        )
      case .arrow(let value):
        drawLine(
          start: modelPoint(value.start),
          end: modelPoint(value.end),
          style: value.style,
          context: context,
          arrow: true
        )
      case .step(let value):
        StepGeometry.draw(
          number: value.number,
          center: modelPoint(value.center),
          tip: value.tip.map(modelPoint),
          radius: value.radius,
          lineWidth: value.style.renderedLineWidthInPixels,
          color: value.style.color,
          isFlipped: false,
          in: context
        )
      case .text(let value):
        drawText(
          annotation: value,
          context: context,
          mappedFrame: modelRect(value.frame)
        )
      case .brush(let value):
        BrushGeometry.draw(
          points: value.points.map(modelPoint),
          width: value.style.renderedLineWidthInPixels,
          color: cgColor(value.style.color),
          in: context
        )
      case .mosaic, .highlight:
        break
      }
    }

    guard let outputImage = context.makeImage() else {
      throw ScreenshotRendererError.invalidImage
    }
    return try Self.encodePNG(outputImage)
  }

  // MARK: Decoding and encoding

  private static func decodeSourceImage(_ data: Data) -> CGImage? {
    guard let source = CGImageSourceCreateWithData(data as CFData, nil) else {
      return nil
    }
    guard let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil)
      as? [CFString: Any],
      let width = properties[kCGImagePropertyPixelWidth] as? Int,
      let height = properties[kCGImagePropertyPixelHeight] as? Int
    else {
      return CGImageSourceCreateImageAtIndex(source, 0, nil)
    }
    let options: [CFString: Any] = [
      kCGImageSourceCreateThumbnailFromImageAlways: true,
      kCGImageSourceCreateThumbnailWithTransform: true,
      kCGImageSourceThumbnailMaxPixelSize: max(width, height),
      kCGImageSourceShouldCacheImmediately: true,
    ]
    return CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary)
  }

  private static func pixelated(_ image: CGImage, scale: CGFloat) -> CGImage? {
    let input = CIImage(cgImage: image)
    guard let filter = CIFilter(name: "CIPixellate") else {
      return nil
    }
    filter.setValue(input, forKey: kCIInputImageKey)
    filter.setValue(Double(scale), forKey: kCIInputScaleKey)
    guard let output = filter.outputImage else { return nil }
    return SharedCIContext.shared.createCGImage(output, from: output.extent)
  }

  private static func encodePNG(_ image: CGImage) throws -> Data {
    let data = NSMutableData()
    guard let destination = CGImageDestinationCreateWithData(
      data,
      UTType.png.identifier as CFString,
      1,
      nil
    ) else {
      throw ScreenshotRendererError.invalidImage
    }
    CGImageDestinationAddImage(destination, image, nil)
    guard CGImageDestinationFinalize(destination) else {
      throw ScreenshotRendererError.invalidImage
    }
    return data as Data
  }

  // MARK: Shapes and lines

  private enum ShapeKind {
    case rectangle
    case ellipse
  }

  private static func drawShapeRect(
    _ rect: CGRect,
    style: EditorStrokeStyle,
    context: CGContext,
    kind: ShapeKind,
    rotationDegrees: Double
  ) {
    context.saveGState()
    let center = CGPoint(x: rect.midX, y: rect.midY)
    context.translateBy(x: center.x, y: center.y)
    context.rotate(by: CGFloat(-rotationDegrees * Double.pi / 180))
    context.translateBy(x: -center.x, y: -center.y)
    context.setStrokeColor(cgColor(style.color))
    context.setLineWidth(style.renderedLineWidthInPixels)
    switch kind {
    case .rectangle:
      context.stroke(rect)
    case .ellipse:
      context.strokeEllipse(in: rect)
    }
    context.restoreGState()
  }

  private static func drawLine(
    start: CGPoint,
    end: CGPoint,
    style: EditorStrokeStyle,
    context: CGContext,
    arrow: Bool
  ) {
    context.saveGState()
    context.setStrokeColor(cgColor(style.color))
    context.setLineWidth(style.renderedLineWidthInPixels)
    context.setLineCap(.round)

    if !arrow {
      context.beginPath()
      context.move(to: start)
      context.addLine(to: end)
      context.strokePath()
    } else {
      let length = hypot(end.x - start.x, end.y - start.y)
      if length > 0 {
        let angle = atan2(end.y - start.y, end.x - start.x)
        let headLength = EditorGeometry.arrowHeadLength(for: style)
        let base = CGPoint(
          x: end.x - headLength * cos(angle),
          y: end.y - headLength * sin(angle)
        )
        let perpendicular = CGPoint(x: -sin(angle), y: cos(angle))
        let halfBase = max(
          style.renderedLineWidthInPixels * 1.1,
          headLength * 0.22
        )
        let leftBase = CGPoint(
          x: base.x + perpendicular.x * halfBase,
          y: base.y + perpendicular.y * halfBase
        )
        let rightBase = CGPoint(
          x: base.x - perpendicular.x * halfBase,
          y: base.y - perpendicular.y * halfBase
        )

        context.beginPath()
        context.move(to: start)
        context.addLine(to: base)
        context.strokePath()

        context.beginPath()
        context.move(to: end)
        context.addLine(to: leftBase)
        context.addLine(to: rightBase)
        context.closePath()
        context.setFillColor(cgColor(style.color))
        context.fillPath()
      }
    }
    context.restoreGState()
  }

  // MARK: Text

  private static func drawText(
    annotation: TextAnnotation,
    context: CGContext,
    mappedFrame: CGRect
  ) {
    let attributes = EditorTextLayout.attributes(for: annotation.style)
    let attributed = NSAttributedString(string: annotation.text, attributes: attributes)

    context.saveGState()
    let center = CGPoint(x: mappedFrame.midX, y: mappedFrame.midY)
    let radians = annotation.style.rotationDegrees * Double.pi / 180
    context.translateBy(x: center.x, y: center.y)
    context.rotate(by: CGFloat(-radians))
    context.translateBy(x: -center.x, y: -center.y)

    attributed.draw(
      with: mappedFrame,
      options: [.usesLineFragmentOrigin, .usesFontLeading],
      context: nil
    )
    context.restoreGState()
  }

  static func cgColor(_ color: RGBAColor) -> CGColor {
    CGColor(
      srgbRed: color.red,
      green: color.green,
      blue: color.blue,
      alpha: color.alpha
    )
  }
}

/// A numbered step. The canvas and the exported PNG both draw through here.
enum StepGeometry {
  static func draw(
    number: Int,
    center: CGPoint,
    tip: CGPoint?,
    radius: CGFloat,
    lineWidth: CGFloat,
    color: RGBAColor,
    isFlipped: Bool,
    in context: CGContext
  ) {
    let fill = ScreenshotRenderer.cgColor(color)
    context.saveGState()
    defer { context.restoreGState() }
    context.setFillColor(fill)
    context.setStrokeColor(fill)

    if let tip {
      let distance = hypot(tip.x - center.x, tip.y - center.y)
      let direction = CGPoint(x: (tip.x - center.x) / distance, y: (tip.y - center.y) / distance)
      func along(_ length: CGFloat, side: CGFloat = 0) -> CGPoint {
        CGPoint(
          x: center.x + direction.x * length - direction.y * side,
          y: center.y + direction.y * length + direction.x * side
        )
      }
      // From the rim, which the circle then covers. Short arrows keep a shaft.
      let start = radius - lineWidth / 2
      let head = min(max(lineWidth * 7, radius * 1.6), (distance - start) * 0.6)
      let half = min(max(lineWidth * 1.1, head * 0.22), head * 0.6)
      context.setLineWidth(lineWidth)
      context.move(to: along(start))
      context.addLine(to: along(distance - head + 1))
      context.strokePath()
      context.move(to: tip)
      context.addLine(to: along(distance - head, side: half))
      context.addLine(to: along(distance - head, side: -half))
      context.closePath()
      context.fillPath()
    }

    context.fillEllipse(
      in: CGRect(
        x: center.x - radius, y: center.y - radius, width: radius * 2, height: radius * 2))
    guard number > 0 else { return }
    // Same threshold as on Windows.
    let brightness = 0.299 * color.red + 0.587 * color.green + 0.114 * color.blue
    context.setFillColor(
      brightness < 160.0 / 255 ? CGColor(gray: 1, alpha: 1) : ScreenshotRenderer.cgColor(.graphite))
    context.translateBy(x: center.x, y: center.y)
    context.scaleBy(x: 1, y: isFlipped ? -1 : 1)
    context.addPath(numberPath(number, radius: radius))
    context.fillPath()
  }

  /// Outlines of the digits around the origin, y up. Centers the ink rather
  /// than the line, which has room for accents.
  static func numberPath(_ number: Int, radius: CGFloat) -> CGPath {
    let text = String(number)
    let size = radius * (text.count == 1 ? 1.2 : text.count == 2 ? 1.05 : 0.8)
    // The system font is spaced differently at each size. One size, scaled,
    // looks the same on the canvas and in the exported picture.
    let drawn: CGFloat = 100
    let line = CTLineCreateWithAttributedString(
      NSAttributedString(
        string: text, attributes: [.font: NSFont.systemFont(ofSize: drawn, weight: .bold)]))
    let path = CGMutablePath()
    for run in CTLineGetGlyphRuns(line) as? [CTRun] ?? [] {
      let attributes = CTRunGetAttributes(run) as? [NSAttributedString.Key: Any]
      guard let font = attributes?[.font] as? NSFont else { continue }
      let count = CTRunGetGlyphCount(run)
      var glyphs = [CGGlyph](repeating: 0, count: count)
      var positions = [CGPoint](repeating: .zero, count: count)
      CTRunGetGlyphs(run, CFRange(), &glyphs)
      CTRunGetPositions(run, CFRange(), &positions)
      for (glyph, position) in zip(glyphs, positions) {
        guard let outline = CTFontCreatePathForGlyph(font as CTFont, glyph, nil) else { continue }
        path.addPath(
          outline, transform: CGAffineTransform(translationX: position.x, y: position.y))
      }
    }
    let ink = path.boundingBoxOfPath
    var centered = CGAffineTransform(scaleX: size / drawn, y: size / drawn)
      .translatedBy(x: -ink.midX, y: -ink.midY)
    return path.copy(using: &centered) ?? path
  }
}

enum EditorTextLayout {
  static func font(for design: EditorFontDesign, size: CGFloat) -> NSFont {
    switch design {
    case .system:
      return .systemFont(ofSize: size)
    case .serif:
      return NSFont(name: "NewYork-Regular", size: size)
        ?? NSFont(name: "Times-Roman", size: size)
        ?? .systemFont(ofSize: size)
    case .rounded:
      return .systemFont(ofSize: size)
    case .monospaced:
      return .monospacedSystemFont(ofSize: size, weight: .regular)
    }
  }

  static func attributes(for style: EditorTextStyle) -> [NSAttributedString.Key: Any] {
    let font = font(for: style.fontDesign, size: style.renderedFontSizeInPixels)
    let color = NSColor(
      srgbRed: style.color.red,
      green: style.color.green,
      blue: style.color.blue,
      alpha: style.color.alpha
    )
    let paragraph = NSMutableParagraphStyle()
    paragraph.lineBreakMode = .byWordWrapping
    return [
      .font: font,
      .foregroundColor: color,
      .paragraphStyle: paragraph,
    ]
  }

  static func measuredSize(
    text: String,
    style: EditorTextStyle,
    width: CGFloat
  ) -> CGSize {
    let attributed = NSAttributedString(
      string: text,
      attributes: attributes(for: style)
    )
    let bounds = attributed.boundingRect(
      with: CGSize(width: width, height: .greatestFiniteMagnitude),
      options: [.usesLineFragmentOrigin, .usesFontLeading],
      context: nil
    )
    return CGSize(width: ceil(bounds.width), height: ceil(bounds.height))
  }
}
