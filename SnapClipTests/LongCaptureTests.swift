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
  override func setUp() async throws {
    EditorFeature.hidden = []
  }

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
    // Narrow and at the left edge: macOS may show its screen recording reminder
    // in the middle of the screen, and it would cover the scrolling rows.
    let size = CGSize(width: 340, height: 400)
    let window = NSPanel(
      contentRect: CGRect(
        x: screen.visibleFrame.minX + 10,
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
    }
    try await Task.sleep(for: .milliseconds(500))

    let finished = try await engine.finish()
    let image = try XCTUnwrap(finished)
    print("LONG_CAPTURE_LIVE frames=\(log.all.count) size=\(image.cgImage.width)x\(image.cgImage.height)")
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
    for symbol in ["arrow.up.and.down.square", "arrow.up.right", "square.grid.3x3", "pin", "scribble",
      "rectangle.inset.filled"] {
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
    // Has to fit a screen of 1024 points with room around it.
    XCTAssertLessThanOrEqual(width, 840)
    try render(view, name: "toolbar")
  }

  /// Draws with real mouse events, then writes the canvas, the exported image
  /// and the slider panel so they can be compared by eye.
  func testDrawsBrushAndHighlightOnTheCanvas() async throws {
    let size = CGSize(width: 520, height: 320)
    let bitmap = try XCTUnwrap(
      NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: 520, pixelsHigh: 320, bitsPerSample: 8,
        samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
        bytesPerRow: 0, bitsPerPixel: 0))
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
    NSColor.white.setFill()
    NSRect(origin: .zero, size: size).fill()
    for line in 0..<16 {
      ("第 \(line) 行 highlight and brush sample text" as NSString)
        .draw(at: CGPoint(x: 20, y: 296 - line * 19), withAttributes: nil)
    }
    NSGraphicsContext.restoreGraphicsState()
    let png = try XCTUnwrap(bitmap.representation(using: .png, properties: [:]))

    let styles = EditorToolStyleStore()
    let canvas = EditorCanvasView(
      frame: CGRect(origin: .zero, size: size), sourcePixelSize: size, styleStore: styles)
    canvas.viewportEdgeInsets = NSEdgeInsets()
    let core = EditorSessionCore(canvas: canvas)
    let window = NSWindow(
      contentRect: canvas.frame, styleMask: [.borderless], backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = canvas
    defer { window.close() }
    try core.begin(
      pngData: png, pixelSize: size, capturedAt: Date(), target: .newCapture(capturedAt: Date()),
      sourceRevision: 0, pointsToImageScale: 1)
    canvas.layoutSubtreeIfNeeded()

    func drag(_ points: [CGPoint]) throws {
      for (index, point) in points.enumerated() {
        let type: NSEvent.EventType = index == 0 ? .leftMouseDown : .leftMouseDragged
        let event = try mouse(type, at: point, in: window)
        index == 0 ? canvas.mouseDown(with: event) : canvas.mouseDragged(with: event)
      }
      canvas.mouseUp(with: try mouse(.leftMouseUp, at: points[points.count - 1], in: window))
    }

    core.handleToolSelection(.highlight)
    try drag([CGPoint(x: 15, y: 30), CGPoint(x: 100, y: 60), CGPoint(x: 290, y: 85)])
    XCTAssertEqual(canvas.interactionState.activeTool, .selection)
    XCTAssertEqual(core.toolbarModel.styleMenuPresentedTool, .selection)
    XCTAssertTrue(core.toolbarModel.model.selectionIsHighlight)
    core.handleStyleAction(.highlightOpacity(0.5))
    core.handleStyleAction(.highlightOpacity(0.6))
    core.handleStyleAction(.endHighlightOpacityChange)
    XCTAssertEqual(core.toolbarModel.model.highlightOpacity, 0.6)

    core.handleToolSelection(.highlight)
    core.handleStyleAction(.highlightShape(.ellipse))
    try drag([CGPoint(x: 330, y: 120), CGPoint(x: 480, y: 220)])
    core.handleToolSelection(.brush)
    try drag(
      (0...60).map {
        CGPoint(x: 40 + CGFloat($0) * 4, y: 180 + 40 * sin(CGFloat($0) / 6))
      })
    XCTAssertEqual(canvas.interactionState.activeTool, .brush)
    XCTAssertEqual(canvas.interactionState.annotations.count, 3)

    // Numbers, with N, a drag for an arrow and a typed number.
    func press(_ characters: String, keyCode: UInt16 = 0) throws {
      let event = try XCTUnwrap(
        NSEvent.keyEvent(
          with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
          windowNumber: window.windowNumber, context: nil, characters: characters,
          charactersIgnoringModifiers: characters, isARepeat: false, keyCode: keyCode))
      XCTAssertTrue(core.handleToolbarShortcut(event))
    }
    try press("n")
    XCTAssertEqual(canvas.interactionState.activeTool, .step)
    try drag([CGPoint(x: 320, y: 40)])
    try drag([CGPoint(x: 370, y: 40), CGPoint(x: 400, y: 60), CGPoint(x: 460, y: 80)])
    let first = try XCTUnwrap(
      canvas.interactionState.step(at: canvas.interactionState.annotations[3].stepCenter))
    canvas.setInteractionState({
      var state = canvas.interactionState
      state.beginStepNumberEdit(id: first.id)
      return state
    }())
    try press("1")
    try press("2")
    try press("p")
    try press("\r", keyCode: 36)
    XCTAssertNil(canvas.interactionState.stepNumberEdit)
    XCTAssertEqual(canvas.interactionState.annotations.count, 5)
    XCTAssertEqual(canvas.interactionState.nextStepNumber, 14)
    try attach(try snapshot(canvas), name: "editor-canvas")

    let state = canvas.interactionState
    try attach(
      try await ScreenshotRenderer().render(
        sourcePNG: png, cropRect: state.crop.appliedCropRect, annotations: state.annotations),
      name: "editor-export")

    let panel = NSHostingView(
      rootView: EditorToolStylePanel(
        model: core.toolbarModel.model, tool: .highlight,
        onAction: { _ in }, onDismiss: {}, onPalette: {}))
    panel.frame = CGRect(origin: .zero, size: panel.fittingSize)
    window.contentView = panel
    panel.layoutSubtreeIfNeeded()
    try attach(try snapshot(panel), name: "highlight-panel")
  }

  private func mouse(
    _ type: NSEvent.EventType, at point: CGPoint, in window: NSWindow
  ) throws -> NSEvent {
    let height = window.contentView?.bounds.height ?? 0
    return try XCTUnwrap(
      NSEvent.mouseEvent(
        with: type, location: CGPoint(x: point.x, y: height - point.y), modifierFlags: [],
        timestamp: 0, windowNumber: window.windowNumber, context: nil, eventNumber: 0,
        clickCount: 1, pressure: 1))
  }

  private func snapshot(_ view: NSView) throws -> Data {
    let bitmap = try XCTUnwrap(view.bitmapImageRepForCachingDisplay(in: view.bounds))
    view.cacheDisplay(in: view.bounds, to: bitmap)
    return try XCTUnwrap(bitmap.representation(using: .png, properties: [:]))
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

extension EditorAnnotation {
  fileprivate var stepCenter: CGPoint {
    if case .step(let value) = self { return value.center }
    return .zero
  }
}
