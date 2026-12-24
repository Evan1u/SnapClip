import AppKit
import SwiftUI
import XCTest

@testable import SnapClip

private final class UpdateLog: @unchecked Sendable {
  private let lock = NSLock()
  private var values: [LongCaptureUpdate] = []

  func append(_ update: LongCaptureUpdate) {
    lock.withLock { values.append(update) }
  }

  var all: [LongCaptureUpdate] { lock.withLock { values } }
}

/// Numbered rows: each 40 pt row spells its index as black and white blocks,
/// so a missing, repeated or misplaced row can be read back from the pixels.
@MainActor
private final class NumberedRowsView: NSView {
  static let rowHeight: CGFloat = 40
  static let bits = 8

  override var isFlipped: Bool { true }

  override func draw(_ dirtyRect: NSRect) {
    NSColor.white.setFill()
    bounds.fill()
    for row in 0..<Int(bounds.height / Self.rowHeight) {
      let y = CGFloat(row) * Self.rowHeight
      NSColor.black.setFill()
      for bit in 0..<Self.bits where row >> bit & 1 == 1 {
        NSRect(x: 20 + CGFloat(bit) * 30, y: y + 8, width: 24, height: 24).fill()
      }
      ("第 \(row) 行 scrolling content" as NSString).draw(
        at: CGPoint(x: 270, y: y + 11),
        withAttributes: [.font: NSFont.systemFont(ofSize: 13)]
      )
    }
  }
}

@MainActor
final class LongCaptureTests: XCTestCase {
  func testPanelSitsBesideTheRegion() {
    let visible = CGRect(x: 0, y: 0, width: 1440, height: 875)
    let region = CGRect(x: 200, y: 100, width: 600, height: 500)
    let right = LongCaptureLayout.panelFrame(region: region, visibleFrame: visible)
    XCTAssertEqual(right.minX, region.maxX + LongCaptureLayout.spacing)

    let nearRight = CGRect(x: 700, y: 100, width: 700, height: 500)
    let left = LongCaptureLayout.panelFrame(region: nearRight, visibleFrame: visible)
    XCTAssertEqual(left.maxX, nearRight.minX - LongCaptureLayout.spacing)

    let wide = CGRect(x: 20, y: 500, width: 1400, height: 340)
    let below = LongCaptureLayout.panelFrame(region: wide, visibleFrame: visible)
    XCTAssertLessThanOrEqual(below.maxY, wide.minY)
    let low = CGRect(x: 20, y: 20, width: 1400, height: 600)
    let above = LongCaptureLayout.panelFrame(region: low, visibleFrame: visible)
    XCTAssertGreaterThanOrEqual(above.minY, low.maxY)
    for frame in [right, left, below, above] {
      XCTAssertTrue(visible.contains(frame))
    }

    let inside = LongCaptureLayout.panelFrame(region: visible, visibleFrame: visible)
    XCTAssertTrue(visible.contains(inside))
  }

  func testSourceRectIsMeasuredFromTheTop() {
    let region = LongCaptureRegion(
      displayID: 1,
      displayFrame: CGRect(x: 1440, y: -200, width: 1000, height: 800),
      rect: CGRect(x: 10, y: 50, width: 300, height: 200),
      pointScale: 2
    )
    XCTAssertEqual(region.sourceRect, CGRect(x: 10, y: 550, width: 300, height: 200))
    XCTAssertEqual(region.globalRect.origin, CGPoint(x: 1450, y: -150))
  }

  func testPanelReportsLostAndRecovered() {
    let model = LongCaptureViewModel()
    func update(_ outcome: LongScreenshotStitcher.Outcome) -> LongCaptureUpdate {
      LongCaptureUpdate(outcome: outcome, width: 100, height: 200, preview: nil)
    }
    model.apply(update(.started))
    XCTAssertFalse(model.needsAttention)
    model.apply(update(.lost))
    XCTAssertTrue(model.needsAttention)
    model.apply(update(.unchanged))
    XCTAssertFalse(model.needsAttention)
    XCTAssertNil(model.message)
    XCTAssertEqual(model.height, 200)
  }

  func testLongImagesScrollInTheEditorWindow() {
    let viewport = CGSize(width: 1100, height: 700)
    XCTAssertTrue(
      EditorTallImageLayout.isTall(
        pixelSize: CGSize(width: 1600, height: 12_000), viewport: viewport)
    )
    XCTAssertFalse(
      EditorTallImageLayout.isTall(
        pixelSize: CGSize(width: 1600, height: 1000), viewport: viewport)
    )
    XCTAssertEqual(
      EditorTallImageLayout.displayScale(
        pixelWidth: 1600, viewportWidth: 1100, backingScale: 2),
      0.5
    )
  }

  /// Captures a real scrolling window on a real display. Needs the screen
  /// recording permission, which CI grants to the test build.
  func testCapturesARealScrollingWindow() async throws {
    try XCTSkipUnless(CGPreflightScreenCaptureAccess(), "No screen recording permission")
    let screen = try XCTUnwrap(NSScreen.main)
    let displayID = try XCTUnwrap(
      screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? CGDirectDisplayID
    )
    let size = CGSize(width: 520, height: 400)
    let window = NSPanel(
      contentRect: CGRect(
        x: screen.visibleFrame.minX + 60,
        y: screen.visibleFrame.minY + 60,
        width: size.width,
        height: size.height
      ),
      styleMask: [.borderless, .nonactivatingPanel],
      backing: .buffered,
      defer: false
    )
    window.isReleasedWhenClosed = false
    window.level = .screenSaver
    defer { window.close() }

    // A fixed title bar above the scrolling rows, like most apps have.
    let barHeight: CGFloat = 40
    let content = NSView(frame: CGRect(origin: .zero, size: size))
    let bar = NSTextField(labelWithString: "固定标题栏 Fixed title")
    bar.drawsBackground = true
    bar.backgroundColor = .systemTeal
    bar.frame = CGRect(
      x: 0, y: size.height - barHeight, width: size.width, height: barHeight)
    let scrollView = NSScrollView(
      frame: CGRect(x: 0, y: 0, width: size.width, height: size.height - barHeight)
    )
    let rows = 60
    let document = NumberedRowsView(
      frame: CGRect(
        x: 0, y: 0, width: size.width,
        height: CGFloat(rows) * NumberedRowsView.rowHeight)
    )
    scrollView.documentView = document
    scrollView.hasVerticalScroller = false
    content.addSubview(scrollView)
    content.addSubview(bar)
    window.contentView = content
    window.orderFrontRegardless()
    try await Task.sleep(for: .milliseconds(500))

    let log = UpdateLog()
    let engine = LongCaptureEngine(
      region: LongCaptureRegion(
        displayID: displayID,
        displayFrame: screen.frame,
        rect: window.frame.offsetBy(dx: -screen.frame.minX, dy: -screen.frame.minY),
        pointScale: screen.backingScaleFactor
      ),
      excludesOwnWindows: false,
      onUpdate: { log.append($0) },
      onInterruption: { XCTFail("Stream was interrupted") }
    )
    try await engine.start()
    try await Task.sleep(for: .milliseconds(500))

    let end = document.frame.height - scrollView.contentView.bounds.height
    var offset: CGFloat = 0
    while offset < end {
      offset = min(offset + 30, end)
      scrollView.contentView.scroll(to: CGPoint(x: 0, y: offset))
      scrollView.reflectScrolledClipView(scrollView.contentView)
      window.displayIfNeeded()
      try await Task.sleep(for: .milliseconds(80))
      if [180, 210, 240, 270, 300, 330, 600].contains(offset) {
        let screens = try await SCKDisplaySnapshotter().captureFrozenScreens()
        let display = try XCTUnwrap(screens.first { $0.displayID == displayID })
        let shot = try CaptureGeometry.croppedCGImage(
          display.image,
          displayRect: window.frame.offsetBy(dx: -screen.frame.minX, dy: -screen.frame.minY))
        try attach(
          CaptureImage(cgImage: shot, pointScale: 1).pngData(), name: "live-\(Int(offset))")
      }
    }
    try await Task.sleep(for: .milliseconds(500))

    let finished = try await engine.finish()
    let image = try XCTUnwrap(finished)
    print("LONG_CAPTURE_LIVE frames=\(log.all.count) size=\(image.cgImage.width)x\(image.cgImage.height)")
    print("LONG_CAPTURE_LIVE \(log.all.map { "\($0.outcome) \($0.height)" })")
    try attach(image.pngData(), name: "long-capture")

    let scale = image.pointScale
    XCTAssertEqual(
      CGFloat(image.cgImage.height),
      (barHeight + document.frame.height) * scale,
      accuracy: 2
    )
    let bitmap = NSBitmapImageRep(cgImage: image.cgImage)
    for row in 0..<rows {
      var value = 0
      let y = Int((barHeight + (CGFloat(row) + 0.5) * NumberedRowsView.rowHeight) * scale)
      for bit in 0..<NumberedRowsView.bits {
        let x = Int((32 + CGFloat(bit) * 30) * scale)
        if let color = bitmap.colorAt(x: x, y: y), color.brightnessComponent < 0.5 {
          value |= 1 << bit
        }
      }
      XCTAssertEqual(value, row, "row \(row)")
    }
  }

  /// Renders the new controls so their look can be checked by eye.
  func testRendersNewControls() throws {
    let model = LongCaptureViewModel()
    model.apply(
      LongCaptureUpdate(
        outcome: .moved, width: 1600, height: 5230, preview: try samplePreview())
    )
    try render(
      LongCapturePanelView(model: model, onEdit: {}, onCancel: {}, onFinish: {}),
      name: "long-capture-panel"
    )
    model.apply(
      LongCaptureUpdate(outcome: .lost, width: 1600, height: 5230, preview: nil))
    try render(
      LongCapturePanelView(model: model, onEdit: {}, onCancel: {}, onFinish: {})
        .environment(\.colorScheme, .dark),
      name: "long-capture-panel-lost"
    )

    // A misspelt symbol name would leave an empty button.
    for symbol in ["arrow.up.and.down.square", "arrow.up.right", "square.grid.3x3", "pin"] {
      XCTAssertNotNil(NSImage(systemSymbolName: symbol, accessibilityDescription: nil), symbol)
    }

    let toolbar = EditorToolbarViewModel(
      model: EditorToolbarModel(
        tool: .selection, canUndo: false, isFrozen: false, isSaving: false,
        hasCropDraft: false, showsLongCapture: true, canLongCapture: true
      )
    )
    let view = EditorToolbarView(
      viewModel: toolbar,
      onSelectTool: { _ in }, onUndo: {}, onLongCapture: {}, onPin: {},
      onSaveToDesktop: {}, onCancel: {}, onConfirm: {}, onStyleAction: { _ in },
      onPresentColorPanel: { _, _, _, _ in }
    )
    let width = NSHostingView(rootView: view).fittingSize.width
    print("TOOLBAR_WIDTH \(width)")
    XCTAssertLessThanOrEqual(width, 720)
    try render(view, name: "toolbar")
  }

  private func samplePreview() throws -> CGImage {
    let context = try XCTUnwrap(
      CGContext(
        data: nil, width: 320, height: 600, bitsPerComponent: 8, bytesPerRow: 0,
        space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
      )
    )
    context.setFillColor(.white)
    context.fill(CGRect(x: 0, y: 0, width: 320, height: 600))
    context.setFillColor(CGColor(gray: 0.35, alpha: 1))
    for line in 0..<30 {
      context.fill(
        CGRect(x: 20, y: line * 20 + 6, width: 120 + line * 53 % 150, height: 8))
    }
    return try XCTUnwrap(context.makeImage())
  }

  private func render(_ view: some View, name: String) throws {
    let renderer = ImageRenderer(content: view)
    renderer.scale = 2
    let image = try XCTUnwrap(renderer.cgImage)
    try attach(CaptureImage(cgImage: image, pointScale: 2).pngData(), name: name)
  }

  private func attach(_ png: Data, name: String) throws {
    let attachment = XCTAttachment(data: png, uniformTypeIdentifier: "public.png")
    attachment.name = name
    attachment.lifetime = .keepAlways
    add(attachment)
    if let directory = ProcessInfo.processInfo.environment["SNAPCLIP_SHOT_DIR"] {
      try png.write(to: URL(fileURLWithPath: directory).appendingPathComponent("\(name).png"))
    }
  }
}
