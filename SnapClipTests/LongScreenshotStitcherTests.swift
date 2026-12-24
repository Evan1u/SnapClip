import CoreGraphics
import XCTest

@testable import SnapClip

/// A fake scrolling page whose every row is known, so joined results can be
/// compared pixel by pixel.
private struct FakePage {
  static let width = 240
  static let viewport = 320

  var length = 2400
  var header = 0
  var footer = 0
  var sidebar = 0
  var hasFloatingButton = false

  var contentRows: Int { Self.viewport - header - footer }

  private static func noise(_ a: Int, _ b: Int) -> Int {
    var value = UInt64(truncatingIfNeeded: a &* 73_856_093 ^ b &* 19_349_663) &+ 0x9E37_79B9
    value = (value ^ (value >> 13)) &* 0xBF58_476D_1CE4_E5B9
    return Int((value ^ (value >> 29)) & 0xFFFF)
  }

  /// Text-like lines: 14 busy rows, then 10 blank ones.
  private static func text(_ row: Int, _ x: Int, seed: Int) -> UInt32 {
    let line = row / 24
    guard row >= 0, row % 24 < 14, x >= 12, x < 40 + noise(line, seed) % 190 else {
      return 0xFFFF_FFFF
    }
    return noise(row * 7 + seed, x / 3) % 3 == 0 ? 0xFF20_2020 : 0xFFFF_FFFF
  }

  func contentPixel(_ row: Int, _ x: Int) -> UInt32 {
    guard row >= 0, row < length else { return 0xFFFF_FFFF }
    return Self.text(row, x, seed: 1)
  }

  func pixel(_ y: Int, _ x: Int, scroll: Int) -> UInt32 {
    if y < header { return Self.text(y, x, seed: 2) & 0xFFD0_E0FF }
    if y >= Self.viewport - footer {
      return Self.text(y - Self.viewport + footer, x, seed: 3) & 0xFFFF_E0D0
    }
    if x < sidebar { return Self.text(y, x + 12, seed: 4) & 0xFFE0_FFE0 }
    if hasFloatingButton, (250..<270).contains(y), (200..<220).contains(x) {
      return 0xFFFF_0000
    }
    return contentPixel(y - header + scroll, x)
  }

  func frame(_ scroll: Int) -> [UInt32] {
    (0..<Self.viewport).flatMap { y in
      (0..<Self.width).map { x in pixel(y, x, scroll: scroll) }
    }
  }
}

final class LongScreenshotStitcherTests: XCTestCase {
  func testJoinsScrolledFramesExactly() throws {
    let page = FakePage()
    let stitcher = try makeStitcher()
    XCTAssertEqual(append(page, at: 0, to: stitcher), .started)
    var scroll = 0
    for step in [1, 3, 17, 40, 24, 48, 120, 200, 7, 96, 250] {
      scroll += step
      XCTAssertEqual(append(page, at: scroll, to: stitcher), .moved, "step \(step)")
    }
    XCTAssertEqual(stitcher.height, FakePage.viewport + scroll)
    assertRows(try pixels(of: stitcher)) { y, x in page.contentPixel(y, x) }
  }

  func testFixedBarsAppearOnce() throws {
    let page = FakePage(header: 48, footer: 40)
    let stitcher = try makeStitcher()
    for scroll in stride(from: 0, through: 1000, by: 50) {
      append(page, at: scroll, to: stitcher)
    }
    let height = FakePage.viewport + 1000
    XCTAssertEqual(stitcher.height, height)
    assertRows(try pixels(of: stitcher)) { y, x in
      if y < 48 { return page.pixel(y, x, scroll: 0) }
      if y >= height - 40 { return page.pixel(y - 1000, x, scroll: 0) }
      return page.contentPixel(y - 48, x)
    }
  }

  func testFixedSidebarDoesNotHideScrolling() throws {
    let page = FakePage(sidebar: 90)
    let stitcher = try makeStitcher()
    for scroll in stride(from: 0, through: 600, by: 60) {
      append(page, at: scroll, to: stitcher)
    }
    XCTAssertEqual(stitcher.height, FakePage.viewport + 600)
    let result = try pixels(of: stitcher)
    for y in stride(from: 0, to: stitcher.height, by: 1) {
      for x in 90..<FakePage.width {
        XCTAssertEqual(result[y * FakePage.width + x], page.contentPixel(y, x))
      }
    }
  }

  func testFloatingButtonAppearsOnce() throws {
    let page = FakePage(hasFloatingButton: true)
    let stitcher = try makeStitcher()
    for scroll in stride(from: 0, through: 900, by: 45) {
      append(page, at: scroll, to: stitcher)
    }
    let red = try pixels(of: stitcher).filter { $0 == 0xFFFF_0000 }.count
    XCTAssertEqual(red, 20 * 20)
  }

  func testScrollingBackAddsNothing() throws {
    let page = FakePage(header: 30)
    let stitcher = try makeStitcher()
    for scroll in [0, 60, 120, 180, 120, 60, 0, 60, 120, 180, 240] {
      append(page, at: scroll, to: stitcher)
    }
    XCTAssertEqual(stitcher.height, FakePage.viewport + 240)
  }

  func testGrowsUpwardsFromTheMiddle() throws {
    let page = FakePage(header: 48, footer: 40)
    let stitcher = try makeStitcher()
    for scroll in [500, 440, 380, 300, 380, 460, 540, 600] {
      append(page, at: scroll, to: stitcher)
    }
    let height = FakePage.viewport + 300
    XCTAssertEqual(stitcher.height, height)
    assertRows(try pixels(of: stitcher)) { y, x in
      if y < 48 { return page.pixel(y, x, scroll: 0) }
      if y >= height - 40 { return page.pixel(y - 300, x, scroll: 0) }
      return page.contentPixel(y - 48 + 300, x)
    }
  }

  func testLostFrameIsSkippedAndRecovered() throws {
    let page = FakePage()
    let stitcher = try makeStitcher()
    append(page, at: 0, to: stitcher)
    append(page, at: 60, to: stitcher)
    XCTAssertEqual(append(page, at: 1200, to: stitcher), .lost)
    XCTAssertEqual(stitcher.height, FakePage.viewport + 60)
    XCTAssertEqual(append(page, at: 150, to: stitcher), .moved)
    append(page, at: 260, to: stitcher)
    XCTAssertEqual(stitcher.height, FakePage.viewport + 260)
    assertRows(try pixels(of: stitcher)) { y, x in page.contentPixel(y, x) }
  }

  func testElasticBounceAddsNoBlankSpace() throws {
    // The last text row of an 854-row page is row 853.
    let page = FakePage(length: 854)
    let end = 854 - FakePage.viewport
    let stitcher = try makeStitcher()
    for scroll in Array(stride(from: 0, to: end, by: 48)) + [end, end + 30, end + 60, end + 20, end] {
      append(page, at: scroll, to: stitcher)
    }
    XCTAssertEqual(stitcher.height, 854)
  }

  func testElasticBounceAtTheTopAddsNoBlankSpace() throws {
    let page = FakePage()
    let stitcher = try makeStitcher()
    for scroll in [0, -30, -60, -20, 0, 50, 100] {
      append(page, at: scroll, to: stitcher)
    }
    XCTAssertEqual(stitcher.height, FakePage.viewport + 100)
    assertRows(try pixels(of: stitcher)) { y, x in page.contentPixel(y, x) }
  }

  func testStopsAtTheHeightLimit() throws {
    let page = FakePage()
    let stitcher = try makeStitcher(maximumHeight: 500)
    append(page, at: 0, to: stitcher)
    XCTAssertEqual(append(page, at: 100, to: stitcher), .moved)
    XCTAssertEqual(append(page, at: 200, to: stitcher), .full)
    XCTAssertEqual(append(page, at: 260, to: stitcher), .full)
    XCTAssertEqual(stitcher.height, 500)
    assertRows(try pixels(of: stitcher)) { y, x in page.contentPixel(y, x) }
  }

  func testAnimationWithoutScrollingIsIgnored() throws {
    let page = FakePage()
    let stitcher = try makeStitcher()
    append(page, at: 100, to: stitcher)
    var frame = page.frame(100)
    for y in 60..<160 {
      for x in 100..<200 {
        frame[y * FakePage.width + x] = UInt32(truncatingIfNeeded: (y * x) &* 2_654_435) | 0xFF00_0000
      }
    }
    XCTAssertEqual(append(frame, to: stitcher), .unchanged)
    XCTAssertEqual(stitcher.height, FakePage.viewport)
  }

  /// A Retina-sized region has to keep up with the 30 frames per second feed.
  func testKeepsUpWithRetinaFrames() throws {
    let width = 1600
    let height = 1800
    let page = FakePage(length: 8000)
    let rows = 4000
    var pixels = [UInt32](repeating: 0xFFFF_FFFF, count: width * rows)
    for y in 0..<rows {
      for x in 0..<width {
        pixels[y * width + x] = page.contentPixel(y, x * FakePage.width / width)
      }
    }
    let stitcher = try XCTUnwrap(LongScreenshotStitcher(width: width, frameHeight: height))
    var elapsed = Duration.zero
    let clock = ContinuousClock()
    let steps = Array(stride(from: 0, through: 2000, by: 200))
    for scroll in steps {
      pixels.withUnsafeBytes { buffer in
        elapsed += clock.measure {
          _ = stitcher.append(
            pixels: buffer.baseAddress! + scroll * width * 4,
            bytesPerRow: width * 4
          )
        }
      }
    }
    XCTAssertEqual(stitcher.height, height + 2000)
    print("LONG_CAPTURE_FRAME_COST \(elapsed / steps.count)")
  }

  // MARK: Helpers

  private func makeStitcher(
    maximumHeight: Int = LongScreenshotStitcher.maximumHeight
  ) throws -> LongScreenshotStitcher {
    try XCTUnwrap(
      LongScreenshotStitcher(
        width: FakePage.width,
        frameHeight: FakePage.viewport,
        maximumHeight: maximumHeight
      )
    )
  }

  @discardableResult
  private func append(
    _ page: FakePage,
    at scroll: Int,
    to stitcher: LongScreenshotStitcher
  ) -> LongScreenshotStitcher.Outcome {
    append(page.frame(scroll), to: stitcher)
  }

  private func append(
    _ frame: [UInt32],
    to stitcher: LongScreenshotStitcher
  ) -> LongScreenshotStitcher.Outcome {
    frame.withUnsafeBytes {
      stitcher.append(pixels: $0.baseAddress!, bytesPerRow: FakePage.width * 4)
    }
  }

  private func pixels(of stitcher: LongScreenshotStitcher) throws -> [UInt32] {
    let image = try XCTUnwrap(
      stitcher.makeImage(colorSpace: CGColorSpace(name: CGColorSpace.sRGB)!)
    )
    XCTAssertEqual(image.height, stitcher.height)
    let data = try XCTUnwrap(image.dataProvider?.data) as Data
    return data.withUnsafeBytes { Array($0.bindMemory(to: UInt32.self)) }
  }

  private func assertRows(
    _ pixels: [UInt32],
    file: StaticString = #filePath,
    line: UInt = #line,
    expected: (Int, Int) -> UInt32
  ) {
    for y in 0..<(pixels.count / FakePage.width) {
      for x in 0..<FakePage.width where pixels[y * FakePage.width + x] != expected(y, x) {
        XCTFail("First difference at row \(y), column \(x)", file: file, line: line)
        return
      }
    }
  }
}
