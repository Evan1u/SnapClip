import AppKit
import XCTest

@testable import SnapClip

@MainActor
final class PinWindowTests: XCTestCase {
  func testZoomKeepsThePointUnderTheCursor() {
    let frame = CGRect(x: 100, y: 200, width: 300, height: 150)
    let cursor = CGPoint(x: 175, y: 320)
    let zoomed = PinGeometry.zoomed(
      frame, by: 2, around: cursor, originalSize: frame.size
    )
    XCTAssertEqual(zoomed.width, 600, accuracy: 0.001)
    XCTAssertEqual(zoomed.height, 300, accuracy: 0.001)
    XCTAssertEqual(
      (cursor.x - zoomed.minX) / zoomed.width,
      (cursor.x - frame.minX) / frame.width,
      accuracy: 0.0001
    )
    XCTAssertEqual(
      (cursor.y - zoomed.minY) / zoomed.height,
      (cursor.y - frame.minY) / frame.height,
      accuracy: 0.0001
    )
  }

  func testZoomStaysInRange() {
    let frame = CGRect(x: 0, y: 0, width: 300, height: 200)
    let large = PinGeometry.zoomed(frame, by: 100, around: .zero, originalSize: frame.size)
    XCTAssertEqual(large.width, 1500, accuracy: 0.001)
    let small = PinGeometry.zoomed(frame, by: 0.001, around: .zero, originalSize: frame.size)
    XCTAssertEqual(small.width, 60, accuracy: 0.001)
  }

  func testLongImageStartsInsideTheScreen() {
    let visible = CGRect(x: 0, y: 0, width: 1440, height: 900)
    let frame = PinGeometry.centeredFrame(
      imageSize: CGSize(width: 800, height: 8000),
      visibleFrame: visible
    )
    XCTAssertTrue(visible.contains(frame))
    XCTAssertEqual(frame.width / frame.height, 0.1, accuracy: 0.001)
  }

  func testPinFloatsInPlaceAndCloses() throws {
    let controller = PinWindowController()
    var counts: [Int] = []
    controller.onCountChanged = { counts.append($0) }
    let frame = CGRect(x: 120, y: 140, width: 200, height: 100)

    XCTAssertTrue(controller.pin(pngData: try makePNG(), capturedAt: Date(), frame: frame))
    XCTAssertTrue(controller.pin(pngData: try makePNG(), capturedAt: Date(), frame: nil))
    let panel = try XCTUnwrap(controller.panels.first)
    XCTAssertEqual(panel.frame, frame)
    XCTAssertEqual(panel.level, .floating)
    XCTAssertTrue(panel.isVisible)

    panel.closePin()
    XCTAssertFalse(panel.isVisible)
    XCTAssertEqual(controller.panels.count, 1)
    controller.closeAll()
    XCTAssertEqual(counts, [1, 2, 1, 0])
  }

  func testCloseButtonSitsInTheTopLeftCorner() throws {
    let controller = PinWindowController()
    let frame = CGRect(x: 120, y: 140, width: 200, height: 100)
    XCTAssertTrue(controller.pin(pngData: try makePNG(), capturedAt: Date(), frame: frame))
    let panel = try XCTUnwrap(controller.panels.first)
    panel.pinView.layoutSubtreeIfNeeded()
    let button = panel.pinView.closeButton
    XCTAssertNotNil(button.image)
    XCTAssertLessThan(button.alphaValue, 1)
    XCTAssertEqual(button.frame.minX, 2)
    XCTAssertEqual(button.frame.maxY, 98)

    if let directory = ProcessInfo.processInfo.environment["SNAPCLIP_SHOT_DIR"],
      let bitmap = panel.pinView.bitmapImageRepForCachingDisplay(in: panel.pinView.bounds)
    {
      panel.pinView.cacheDisplay(in: panel.pinView.bounds, to: bitmap)
      try bitmap.representation(using: .png, properties: [:])?
        .write(to: URL(fileURLWithPath: directory).appendingPathComponent("pin.png"))
    }

    button.performClick(nil)
    XCTAssertTrue(controller.panels.isEmpty)
    XCTAssertFalse(panel.isVisible)
  }

  func testUnreadableImageIsRejected() {
    let controller = PinWindowController()
    XCTAssertFalse(controller.pin(pngData: Data([1, 2]), capturedAt: Date(), frame: nil))
    XCTAssertTrue(controller.panels.isEmpty)
  }

  func testRestoreOriginalSizeUndoesZoomAndOpacity() throws {
    let controller = PinWindowController()
    let frame = CGRect(x: 120, y: 140, width: 200, height: 100)
    XCTAssertTrue(controller.pin(pngData: try makePNG(), capturedAt: Date(), frame: frame))
    defer { controller.closeAll() }
    let panel = try XCTUnwrap(controller.panels.first)

    panel.zoom(by: 1.7, around: CGPoint(x: 150, y: 150))
    panel.changeOpacity(by: -5)
    XCTAssertEqual(panel.alphaValue, 0.2, accuracy: 0.01)
    panel.restoreOriginalSize()
    XCTAssertEqual(panel.frame.width, 200, accuracy: 1)
    XCTAssertEqual(panel.frame.height, 100, accuracy: 1)
    XCTAssertEqual(panel.alphaValue, 1)
  }

  func testOversizedImageIsReducedForDisplay() throws {
    let context = try XCTUnwrap(
      CGContext(
        data: nil, width: 40, height: 20_000, bitsPerComponent: 8, bytesPerRow: 0,
        space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
      )
    )
    let image = PinImageView.displayImage(try XCTUnwrap(context.makeImage()))
    XCTAssertEqual(image.height, PinImageView.maximumTextureSide)
  }

  private func makePNG() throws -> Data {
    let context = try XCTUnwrap(
      CGContext(
        data: nil, width: 400, height: 200, bitsPerComponent: 8, bytesPerRow: 0,
        space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
      )
    )
    context.setFillColor(CGColor(red: 0.2, green: 0.5, blue: 0.9, alpha: 1))
    context.fill(CGRect(x: 0, y: 0, width: 400, height: 200))
    return try CaptureImage(
      cgImage: try XCTUnwrap(context.makeImage()), pointScale: 2
    ).pngData()
  }
}
