import AppKit
import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers
import XCTest

@testable import SnapClip

extension ScreenshotRenderer {
  func render(
    sourcePNG: Data, cropRect: CGRect, annotations: [EditorAnnotation]
  ) async throws -> Data {
    try await render(
      source: XCTUnwrap(NSBitmapImageRep(data: sourcePNG)?.cgImage), cropRect: cropRect,
      annotations: annotations)
  }
}

final class ScreenshotRendererTests: XCTestCase {
  func testFullImageRenderKeepsPixelDimensionsAndSolidColor() async throws {
    let source = try makePNG(width: 3, height: 3, color: .init(red: 0.2, green: 0.6, blue: 0.8))

    let output = try await ScreenshotRenderer().render(
      sourcePNG: source,
      cropRect: CGRect(x: 0, y: 0, width: 3, height: 3),
      annotations: []
    )

    let bitmap = try makeBitmap(output)
    XCTAssertEqual(bitmap.pixelsWide, 3)
    XCTAssertEqual(bitmap.pixelsHigh, 3)
    let color = bitmap.colorAt(x: 1, y: 1)?.usingColorSpace(.sRGB)
    XCTAssertEqual(color?.redComponent ?? 0, 0.2, accuracy: 0.1)
    XCTAssertEqual(color?.greenComponent ?? 0, 0.6, accuracy: 0.1)
    XCTAssertEqual(color?.blueComponent ?? 0, 0.8, accuracy: 0.1)
  }

  /// The shaft must stop at the head, or it makes the tip blunt.
  func testArrowIsPointed() async throws {
    let output = try await ScreenshotRenderer().render(
      sourcePNG: try makePNG(width: 200, height: 60, color: .init(red: 1, green: 1, blue: 1)),
      cropRect: CGRect(x: 0, y: 0, width: 200, height: 60),
      annotations: [
        .arrow(
          LineAnnotation(
            id: UUID(), start: CGPoint(x: 20, y: 30), end: CGPoint(x: 150, y: 30),
            style: EditorStrokeStyle(
              nominalLineWidth: 10, renderedLineWidthInPixels: 10, color: .blue)))
      ]
    )
    let bitmap = try makeBitmap(output)
    func red(_ x: Int, _ y: Int) -> CGFloat {
      bitmap.colorAt(x: x, y: y)?.usingColorSpace(.sRGB)?.redComponent ?? 0
    }
    XCTAssertGreaterThan(red(147, 26), 0.95, "beside the tip")
    XCTAssertLessThan(red(60, 27), 0.3, "on the shaft")
    XCTAssertLessThan(red(100, 30), 0.3, "in the head")
  }

  func testCroppedRenderUsesCropPixelDimensions() async throws {
    let source = try makePNG(width: 4, height: 4, color: .init(red: 1, green: 1, blue: 1))

    let output = try await ScreenshotRenderer().render(
      sourcePNG: source,
      cropRect: CGRect(x: 1, y: 1, width: 2, height: 2),
      annotations: []
    )

    let bitmap = try makeBitmap(output)
    XCTAssertEqual(bitmap.pixelsWide, 2)
    XCTAssertEqual(bitmap.pixelsHigh, 2)
  }

  func testCroppedRenderTranslatesCropOriginWithoutVerticalFlip() async throws {
    let colorSpace = CGColorSpace(name: CGColorSpace.sRGB) ?? CGColorSpaceCreateDeviceRGB()
    guard let context = CGContext(
      data: nil,
      width: 4,
      height: 2,
      bitsPerComponent: 8,
      bytesPerRow: 0,
      space: colorSpace,
      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
    ) else {
      return XCTFail("context")
    }
    context.setFillColor(CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 1))
    context.fill(CGRect(x: 0, y: 0, width: 2, height: 2))
    context.setFillColor(CGColor(srgbRed: 0, green: 0, blue: 1, alpha: 1))
    context.fill(CGRect(x: 2, y: 0, width: 2, height: 2))
    guard let source = context.makeImage() else { return XCTFail("image") }
    let data = NSMutableData()
    guard let destination = CGImageDestinationCreateWithData(
      data,
      UTType.png.identifier as CFString,
      1,
      nil
    ) else { return XCTFail("dest") }
    CGImageDestinationAddImage(destination, source, nil)
    _ = CGImageDestinationFinalize(destination)

    let output = try await ScreenshotRenderer().render(
      sourcePNG: data as Data,
      cropRect: CGRect(x: 2, y: 0, width: 2, height: 2),
      annotations: []
    )
    let bitmap = try makeBitmap(output)
    let color = bitmap.colorAt(x: 0, y: 0)?.usingColorSpace(.sRGB)
    XCTAssertEqual(color?.blueComponent ?? 0, 1, accuracy: 0.1)
    XCTAssertEqual(color?.redComponent ?? 1, 0, accuracy: 0.1)
  }

  func testRenderKeepsSourceOrientationUpright() async throws {
    let colorSpace = CGColorSpace(name: CGColorSpace.sRGB) ?? CGColorSpaceCreateDeviceRGB()
    guard let context = CGContext(
      data: nil,
      width: 2,
      height: 2,
      bitsPerComponent: 8,
      bytesPerRow: 0,
      space: colorSpace,
      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
    ) else {
      return XCTFail("context")
    }
    context.setFillColor(CGColor(srgbRed: 0, green: 0, blue: 1, alpha: 1))
    context.fill(CGRect(x: 0, y: 0, width: 2, height: 1))
    context.setFillColor(CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 1))
    context.fill(CGRect(x: 0, y: 1, width: 2, height: 1))
    guard let source = context.makeImage() else { return XCTFail("image") }
    let data = NSMutableData()
    guard let destination = CGImageDestinationCreateWithData(
      data,
      UTType.png.identifier as CFString,
      1,
      nil
    ) else { return XCTFail("dest") }
    CGImageDestinationAddImage(destination, source, nil)
    _ = CGImageDestinationFinalize(destination)

    let output = try await ScreenshotRenderer().render(
      sourcePNG: data as Data,
      cropRect: CGRect(x: 0, y: 0, width: 2, height: 2),
      annotations: []
    )
    let bitmap = try makeBitmap(output)
    let topLeft = bitmap.colorAt(x: 0, y: 0)?.usingColorSpace(.sRGB)
    let bottomLeft = bitmap.colorAt(x: 0, y: 1)?.usingColorSpace(.sRGB)
    XCTAssertEqual(topLeft?.redComponent ?? 0, 1, accuracy: 0.1)
    XCTAssertEqual(bottomLeft?.blueComponent ?? 0, 1, accuracy: 0.1)
  }

  func testRenderTopHalfCropKeepsTopContent() async throws {
    let colorSpace = CGColorSpace(name: CGColorSpace.sRGB) ?? CGColorSpaceCreateDeviceRGB()
    guard let context = CGContext(
      data: nil,
      width: 2,
      height: 2,
      bitsPerComponent: 8,
      bytesPerRow: 0,
      space: colorSpace,
      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
    ) else {
      return XCTFail("context")
    }
    context.setFillColor(CGColor(srgbRed: 0, green: 0, blue: 1, alpha: 1))
    context.fill(CGRect(x: 0, y: 0, width: 2, height: 1))
    context.setFillColor(CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 1))
    context.fill(CGRect(x: 0, y: 1, width: 2, height: 1))
    guard let source = context.makeImage() else { return XCTFail("image") }
    let data = NSMutableData()
    guard let destination = CGImageDestinationCreateWithData(
      data,
      UTType.png.identifier as CFString,
      1,
      nil
    ) else { return XCTFail("dest") }
    CGImageDestinationAddImage(destination, source, nil)
    _ = CGImageDestinationFinalize(destination)

    let output = try await ScreenshotRenderer().render(
      sourcePNG: data as Data,
      cropRect: CGRect(x: 0, y: 0, width: 2, height: 1),
      annotations: []
    )
    let bitmap = try makeBitmap(output)
    let color = bitmap.colorAt(x: 0, y: 0)?.usingColorSpace(.sRGB)
    XCTAssertEqual(color?.redComponent ?? 0, 1, accuracy: 0.1)
  }

  func testBlackoutMosaicPaintsSolidBlackSquareTip() async throws {
    let source = try makePNG(width: 40, height: 40, color: .init(red: 1, green: 1, blue: 1))
    let style = MosaicStyle(
      nominalBrushWidth: 10,
      renderedBrushWidthInPixels: 10,
      renderedPixelScaleInPixels: 5,
      mode: .blackout
    )
    let output = try await ScreenshotRenderer().render(
      sourcePNG: source,
      cropRect: CGRect(x: 0, y: 0, width: 40, height: 40),
      annotations: [
        .mosaic(MosaicAnnotation(id: UUID(), points: [CGPoint(x: 20, y: 20)], style: style))
      ]
    )

    let bitmap = try makeBitmap(output)
    // Square tip: the corners of the 10 px tip are covered (a round tip would
    // leave them white), and nothing outside it is touched.
    for (x, y) in [(20, 20), (16, 16), (23, 16), (16, 23), (23, 23)] {
      let color = bitmap.colorAt(x: x, y: y)?.usingColorSpace(.sRGB)
      XCTAssertEqual(color?.redComponent ?? 1, 0, accuracy: 0.05, "(\(x),\(y))")
      XCTAssertEqual(color?.greenComponent ?? 1, 0, accuracy: 0.05, "(\(x),\(y))")
    }
    for (x, y) in [(13, 20), (27, 20), (20, 13), (20, 27)] {
      let color = bitmap.colorAt(x: x, y: y)?.usingColorSpace(.sRGB)
      XCTAssertEqual(color?.redComponent ?? 0, 1, accuracy: 0.05, "(\(x),\(y))")
    }
  }

  func testRenderDrawsShapeLineArrowAndTextWithoutCrashing() async throws {
    let source = try makePNG(width: 40, height: 30, color: .init(red: 0.9, green: 0.9, blue: 0.9))
    let stroke = EditorStrokeStyle(
      nominalLineWidth: 2,
      renderedLineWidthInPixels: 2,
      color: .red
    )
    let textStyle = EditorTextStyle(
      fontDesign: .system,
      nominalFontSize: 12,
      renderedFontSizeInPixels: 12,
      rotationDegrees: 30,
      color: .graphite
    )
    let annotations: [EditorAnnotation] = [
      .rectangle(
        ShapeAnnotation(
          id: UUID(),
          rect: CGRect(x: 2, y: 2, width: 12, height: 12),
          style: stroke
        )
      ),
      .ellipse(
        ShapeAnnotation(
          id: UUID(),
          rect: CGRect(x: 18, y: 2, width: 10, height: 12),
          style: stroke
        )
      ),
      .line(
        LineAnnotation(
          id: UUID(),
          start: CGPoint(x: 2, y: 20),
          end: CGPoint(x: 15, y: 25),
          style: stroke
        )
      ),
      .arrow(
        LineAnnotation(
          id: UUID(),
          start: CGPoint(x: 20, y: 22),
          end: CGPoint(x: 36, y: 8),
          style: stroke
        )
      ),
      .text(
        TextAnnotation(
          id: UUID(),
          text: "中文 OCR",
          frame: CGRect(x: 2, y: 2, width: 24, height: 20),
          style: textStyle
        )
      ),
    ]

    let output = try await ScreenshotRenderer().render(
      sourcePNG: source,
      cropRect: CGRect(x: 0, y: 0, width: 40, height: 30),
      annotations: annotations
    )

    _ = try makeBitmap(output)
  }

  func testHighlightDarkensOnlyTheOutside() async throws {
    let source = try makePNG(width: 60, height: 40, color: .init(red: 1, green: 1, blue: 1))
    let style = HighlightStyle(shape: .rectangle, opacity: 0.6, maximumCornerRadiusInPixels: 12)
    func highlight(_ rect: CGRect) -> EditorAnnotation {
      .highlight(HighlightAnnotation(id: UUID(), rect: rect, style: style))
    }
    let output = try await ScreenshotRenderer().render(
      sourcePNG: source,
      cropRect: CGRect(x: 10, y: 0, width: 50, height: 40),
      annotations: [
        // A stroke outside the highlights keeps its own color.
        .brush(
          BrushAnnotation(
            id: UUID(),
            points: [CGPoint(x: 15, y: 35), CGPoint(x: 30, y: 35), CGPoint(x: 45, y: 35)],
            style: EditorStrokeStyle(
              nominalLineWidth: 4, renderedLineWidthInPixels: 4,
              color: RGBAColor(red: 0, green: 0, blue: 1))
          )
        ),
        highlight(CGRect(x: 15, y: 4, width: 20, height: 16)),
        highlight(CGRect(x: 25, y: 8, width: 20, height: 16)),
      ]
    )

    let bitmap = try makeBitmap(output)
    // Raw values: colorAt would convert mid tones from another color space.
    func component(_ index: Int, _ x: Int, _ y: Int) -> CGFloat {
      var pixel = [Int](repeating: 0, count: 5)
      bitmap.getPixel(&pixel, atX: x, y: y)
      return CGFloat(pixel[index]) / 255
    }
    func red(_ x: Int, _ y: Int) -> CGFloat {
      component(0, x, y)
    }
    XCTAssertEqual(red(8, 6), 1, accuracy: 0.03, "first highlight")
    XCTAssertEqual(red(20, 14), 1, accuracy: 0.03, "overlap")
    XCTAssertEqual(red(32, 21), 1, accuracy: 0.03, "second highlight")
    XCTAssertEqual(red(2, 10), 0.4, accuracy: 0.03, "left of both")
    XCTAssertEqual(red(8, 28), 0.4, accuracy: 0.03, "below both")
    XCTAssertEqual(component(2, 20, 35), 1, accuracy: 0.03, "stroke")
    XCTAssertEqual(red(20, 35), 0, accuracy: 0.03, "stroke")
  }

  func testStepsHaveACenteredNumberAndAnArrow() async throws {
    let source = try makePNG(width: 400, height: 200, color: .init(red: 1, green: 1, blue: 1))
    func step(_ index: Int, _ number: Int, tip: CGPoint? = nil) -> EditorAnnotation {
      .step(
        StepAnnotation(
          id: UUID(), number: number, center: CGPoint(x: 50 + 100 * index, y: 60), tip: tip,
          style: EditorStrokeStyle(
            nominalLineWidth: 4, renderedLineWidthInPixels: 8,
            color: RGBAColor(red: 0, green: 0, blue: 1))))
    }
    // 30 pixels in radius. Cropped, so that positions have to be shifted.
    let output = try await ScreenshotRenderer().render(
      sourcePNG: source,
      cropRect: CGRect(x: 10, y: 20, width: 380, height: 180),
      annotations: [
        step(0, 1), step(1, 8), step(2, 28, tip: CGPoint(x: 250, y: 180)), step(3, 888),
      ])
    let bitmap = try makeBitmap(output)
    let attachment = XCTAttachment(data: output, uniformTypeIdentifier: "public.png")
    attachment.name = "steps"
    attachment.lifetime = .keepAlways
    add(attachment)

    func red(_ x: Int, _ y: Int) -> Int {
      var pixel = [Int](repeating: 0, count: 5)
      bitmap.getPixel(&pixel, atX: x, y: y)
      return pixel[0]
    }
    for index in 0..<4 {
      let (x, y) = (40 + 100 * index, 40)
      XCTAssertLessThan(red(x, y - 27), 10, "disc \(index)")
      XCTAssertGreaterThan(red(x, y - 33), 245, "outside \(index)")
      var columns: [Int] = []
      var rows: [Int] = []
      for dy in -27...26 {
        for dx in -27...26 where dx * dx + dy * dy < 27 * 27 && red(x + dx, y + dy) > 128 {
          columns.append(dx)
          rows.append(dy)
        }
      }
      for values in [columns, rows] {
        let low = try XCTUnwrap(values.min())
        let high = try XCTUnwrap(values.max())
        XCTAssertLessThanOrEqual(abs(low + high + 1), 2, "number \(index): \(low)...\(high)")
        XCTAssertLessThan(high, 25)
      }
    }
    XCTAssertLessThan(red(240, 90), 10, "arrow")
    XCTAssertLessThan(red(240, 140), 10, "arrow head")
  }

  // MARK: Helpers

  private struct PixelColor {
    var red: CGFloat
    var green: CGFloat
    var blue: CGFloat
  }

  private func makePNG(width: Int, height: Int, color: PixelColor) throws -> Data {
    let colorSpace = CGColorSpace(name: CGColorSpace.sRGB) ?? CGColorSpaceCreateDeviceRGB()
    guard let context = CGContext(
      data: nil,
      width: width,
      height: height,
      bitsPerComponent: 8,
      bytesPerRow: 0,
      space: colorSpace,
      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
    ) else {
      throw ScreenshotRendererError.invalidImage
    }
    context.setFillColor(
      CGColor(
        srgbRed: color.red,
        green: color.green,
        blue: color.blue,
        alpha: 1
      )
    )
    context.fill(CGRect(x: 0, y: 0, width: width, height: height))
    guard let image = context.makeImage() else {
      throw ScreenshotRendererError.invalidImage
    }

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

  private func makeBitmap(_ data: Data) throws -> NSBitmapImageRep {
    guard let bitmap = NSBitmapImageRep(data: data) else {
      throw ScreenshotRendererError.invalidImage
    }
    return bitmap
  }
}
