import AppKit
import XCTest

@testable import SnapClip

final class CaptureSelectionModelsTests: XCTestCase {
  func testNormalizedRectFlipsDragDirection() {
    let rect = CaptureSelectionMath.normalizedRect(
      start: CGPoint(x: 40, y: 60),
      end: CGPoint(x: 10, y: 20)
    )
    XCTAssertEqual(rect, CGRect(x: 10, y: 20, width: 30, height: 40))
  }

  func testValidSelectionRejectsTooSmall() {
    let bounds = CGRect(x: 0, y: 0, width: 500, height: 400)
    let rect = CaptureSelectionMath.validSelectionRect(
      start: .zero,
      end: CGPoint(x: 5, y: 5),
      bounds: bounds
    )
    XCTAssertNil(rect)
  }

  func testValidSelectionClampsToBounds() {
    let bounds = CGRect(x: 0, y: 0, width: 100, height: 100)
    let rect = CaptureSelectionMath.validSelectionRect(
      start: CGPoint(x: -20, y: -20),
      end: CGPoint(x: 30, y: 30),
      bounds: bounds
    )
    XCTAssertEqual(rect, CGRect(x: 0, y: 0, width: 30, height: 30))
  }

  func testSelectionIncludesBothPixels() {
    // Retina: pixels are half a point. Rows count from the top.
    let bounds = CGRect(x: 0, y: 0, width: 100, height: 80)
    let start = CGPoint(x: 10.5, y: 70)
    let end = CGPoint(x: 30, y: 50.5)
    let first = CaptureSelectionMath.pixel(at: start, height: 80, pointScale: 2)
    let last = CaptureSelectionMath.pixel(at: end, height: 80, pointScale: 2)
    XCTAssertEqual([first.x, first.y, last.x, last.y], [21, 20, 60, 59])
    for (a, b) in [(start, end), (end, start)] {
      XCTAssertEqual(
        CaptureSelectionMath.pixelSelectionRect(
          start: a, end: b, bounds: bounds, pointScale: 2),
        CGRect(x: 10.5, y: 50, width: 20, height: 20)
      )
    }
  }

  func testSelectionCanReachEveryEdge() {
    let bounds = CGRect(x: 0, y: 0, width: 100, height: 80)
    let rect = CaptureSelectionMath.pixelSelectionRect(
      start: CGPoint(x: 0, y: 80), end: CGPoint(x: 99, y: 1), bounds: bounds, pointScale: 1)
    XCTAssertEqual(rect, bounds)
  }

  func testLoupeReadsPixelsFromTheTopLeft() throws {
    let image = try makeImage(width: 40, height: 30) { x, y in (UInt8(x), UInt8(y), 200) }
    for (x, y) in [(20, 10), (0, 0), (39, 29)] {
      let loupe = try XCTUnwrap(CaptureLoupe(image: image, x: x, y: y))
      XCTAssertEqual(
        loupe.pixel, CaptureLoupe.Pixel(red: UInt8(x), green: UInt8(y), blue: 200))
    }
    XCTAssertEqual(
      CaptureLoupe.Pixel(red: 233, green: 101, blue: 7).label, "#E96507  233, 101, 7")
  }

  func testLoupeHasRoomForEveryColorValue() {
    for (red, green, blue) in [(203, 230, 220), (221, 221, 221), (208, 208, 208), (255, 255, 255)] {
      let label = CaptureLoupe.Pixel(
        red: UInt8(red), green: UInt8(green), blue: UInt8(blue)
      ).label
      let width = (label as NSString).size(withAttributes: [.font: CaptureLoupe.font]).width
      XCTAssertLessThanOrEqual(
        CaptureLoupe.labelInset + width, CaptureLoupe.size.width - 5, label)
    }
  }

  func testLoupeStaysOnScreenAndOffTheMouse() {
    let bounds = CGRect(x: 0, y: 0, width: 1440, height: 900)
    for x in stride(from: 0, through: 1440, by: 20) {
      for y in stride(from: 0, through: 900, by: 20) {
        let mouse = CGPoint(x: x, y: y)
        let frame = CaptureLoupe.frame(mouse: mouse, bounds: bounds)
        XCTAssertTrue(bounds.contains(frame), "\(mouse)")
        XCTAssertFalse(frame.contains(mouse), "\(mouse)")
      }
    }
  }

  /// Draws the overlay as it appears with the mouse over a small display.
  @MainActor
  func testOverlayShowsTheLoupe() throws {
    let image = try makeImage(width: 800, height: 600) { x, y in
      (x / 4 + y / 4) % 2 == 0 ? (40, 90, 200) : (240, 240, 230)
    }
    let frame = CGRect(x: 0, y: 0, width: 400, height: 300)
    let view = CaptureOverlayView(
      frame: frame,
      displaySnapshot: FrozenDisplaySnapshot(
        displayID: 0,
        frameInAppKitPoints: frame,
        image: try CaptureImage(cgImage: image, pointScale: 2)
      ),
      windows: WindowHitTester(windows: [], mainDisplayHeight: 300)
    )
    var decision: CaptureSelectionDecision?
    view.onDecision = { decision = $0 }
    view.trackMouse(at: CGPoint(x: 100, y: 250))
    let bitmap = try XCTUnwrap(view.bitmapImageRepForCachingDisplay(in: view.bounds))
    view.cacheDisplay(in: view.bounds, to: bitmap)
    if let dir = ProcessInfo.processInfo.environment["SNAPCLIP_SHOT_DIR"] {
      try bitmap.representation(using: .png, properties: [:])?
        .write(to: URL(fileURLWithPath: dir).appendingPathComponent("loupe.png"))
    }

    // The middle of the magnifier shows the pixel under the mouse.
    let loupe = CaptureLoupe.frame(mouse: CGPoint(x: 100, y: 250), bounds: view.bounds)
    let factor = CGFloat(bitmap.pixelsWide) / view.bounds.width
    let middle = CGPoint(x: loupe.minX + 1 + 84, y: loupe.maxY - 1 - 60)
    let shown = try XCTUnwrap(
      bitmap.colorAt(x: Int(middle.x * factor), y: Int((300 - middle.y) * factor))?
        .usingColorSpace(.sRGB))
    let expected = try XCTUnwrap(CaptureLoupe(image: image, x: 200, y: 100)).pixel
    XCTAssertEqual(shown.redComponent * 255, CGFloat(expected.red), accuracy: 6)
    XCTAssertEqual(shown.blueComponent * 255, CGFloat(expected.blue), accuracy: 6)

    // A click without a window underneath takes the whole display.
    for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
      let event = try XCTUnwrap(
        NSEvent.mouseEvent(
          with: type, location: CGPoint(x: 100, y: 250), modifierFlags: [], timestamp: 0,
          windowNumber: 0, context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
      type == .leftMouseDown ? view.mouseDown(with: event) : view.mouseUp(with: event)
    }
    XCTAssertEqual(decision, .region(displayID: 0, rectInDisplayPoints: frame))
  }

  /// During a drag only part of the overlay is drawn again. Everything that
  /// looks different afterwards has to lie in that part.
  @MainActor
  func testDragRedrawsEverythingThatChanged() throws {
    let image = try makeImage(width: 800, height: 600) { x, y in
      (x / 4 + y / 4) % 2 == 0 ? (40, 90, 200) : (240, 240, 230)
    }
    let frame = CGRect(x: 0, y: 0, width: 400, height: 300)
    let view = CaptureOverlayView(
      frame: frame,
      displaySnapshot: FrozenDisplaySnapshot(
        displayID: 0,
        frameInAppKitPoints: frame,
        image: try CaptureImage(cgImage: image, pointScale: 2)
      ),
      windows: WindowHitTester(windows: [], mainDisplayHeight: 300)
    )
    func draw() throws -> NSBitmapImageRep {
      let bitmap = try XCTUnwrap(view.bitmapImageRepForCachingDisplay(in: view.bounds))
      view.cacheDisplay(in: view.bounds, to: bitmap)
      return bitmap
    }
    let start = CGPoint(x: 150, y: 120)
    view.mouseDown(
      with: try XCTUnwrap(
        NSEvent.mouseEvent(
          with: .leftMouseDown, location: start, modifierFlags: [], timestamp: 0,
          windowNumber: 0, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)))

    var previous = CaptureDragState(startPoint: start)
    var before = try draw()
    let points = [
      CGPoint(x: 152, y: 121), CGPoint(x: 170, y: 140), CGPoint(x: 260, y: 200),
      CGPoint(x: 263, y: 296), CGPoint(x: 390, y: 298), CGPoint(x: 300, y: 180),
      CGPoint(x: 60, y: 40), CGPoint(x: 3, y: 2), CGPoint(x: 151, y: 121),
    ]
    for point in points {
      let current = CaptureDragState(startPoint: start, currentPoint: point)
      let area = view.changedArea(from: previous, to: current)
      view.trackMouse(at: point)
      let after = try draw()
      let factor = CGFloat(after.pixelsWide) / frame.width
      var missed = 0
      for y in stride(from: 0, to: after.pixelsHigh, by: 1) {
        for x in stride(from: 0, to: after.pixelsWide, by: 1) {
          let position = CGPoint(
            x: (CGFloat(x) + 0.5) / factor, y: 300 - (CGFloat(y) + 0.5) / factor)
          guard !area.contains(position) else { continue }
          var old = [0, 0, 0, 0, 0]
          var new = old
          before.getPixel(&old, atX: x, y: y)
          after.getPixel(&new, atX: x, y: y)
          if old != new { missed += 1 }
        }
      }
      XCTAssertEqual(missed, 0, "moving to \(point)")
      previous = current
      before = after
    }
  }

  func testClickTakesTheFrontWindowOrTheParentAroundIt() {
    func window(_ id: CGWindowID, _ pid: pid_t, _ bounds: CGRect) -> WindowHitTester.Window {
      .init(windowID: id, quartzBounds: bounds, ownerPID: pid)
    }
    let tester = WindowHitTester(
      windows: [
        window(1, 10, CGRect(x: 100, y: 100, width: 50, height: 50)),
        window(2, 20, CGRect(x: 90, y: 90, width: 300, height: 300)),
        window(3, 10, CGRect(x: 80, y: 80, width: 200, height: 200)),
      ],
      mainDisplayHeight: 1000
    )
    // The child window counts as its parent, even with another app between.
    let child = tester.hitTest(appKitPoint: CGPoint(x: 110, y: 890))
    XCTAssertEqual(child?.windowID, 3)
    XCTAssertEqual(child?.ownerPID, 10)
    XCTAssertEqual(child?.frameInAppKitPoints, CGRect(x: 80, y: 720, width: 200, height: 200))
    XCTAssertEqual(tester.hitTest(appKitPoint: CGPoint(x: 200, y: 800))?.windowID, 2)
    XCTAssertEqual(tester.hitTest(appKitPoint: CGPoint(x: 85, y: 915))?.windowID, 3)
    XCTAssertNil(tester.hitTest(appKitPoint: CGPoint(x: 500, y: 500)))
  }

  private func makeImage(
    width: Int, height: Int, color: (Int, Int) -> (UInt8, UInt8, UInt8)
  ) throws -> CGImage {
    var bytes: [UInt8] = []
    for y in 0..<height {
      for x in 0..<width {
        let (red, green, blue) = color(x, y)
        bytes += [red, green, blue, 255]
      }
    }
    let provider = try XCTUnwrap(CGDataProvider(data: Data(bytes) as CFData))
    return try XCTUnwrap(
      CGImage(
        width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32,
        bytesPerRow: width * 4, space: XCTUnwrap(CGColorSpace(name: CGColorSpace.sRGB)),
        bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue),
        provider: provider, decode: nil, shouldInterpolate: false, intent: .defaultIntent))
  }

  func testClickThreshold() {
    let click = CaptureDragState(
      startPoint: .zero,
      currentPoint: CGPoint(x: 4, y: 4)
    )
    XCTAssertTrue(click.isClick)

    let drag = CaptureDragState(
      startPoint: .zero,
      currentPoint: CGPoint(x: 7, y: 7)
    )
    XCTAssertFalse(drag.isClick)
  }
}
