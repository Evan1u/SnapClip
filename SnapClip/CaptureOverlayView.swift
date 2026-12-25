import AppKit

/// Full-screen frozen capture surface for one display. Draws selection in
/// display-local AppKit point coordinates (bottom-left origin) and forwards
/// decisions to the owning capture session.
@MainActor
final class CaptureOverlayView: NSView {
  let displaySnapshot: FrozenDisplaySnapshot
  private let windows: WindowHitTester

  var onDecision: ((CaptureSelectionDecision) -> Void)?
  var onRequestCancel: ((UserCancelReason) -> Void)?
  /// The mouse is here, and whether it selects an area.
  var onMouse: ((_ isDragging: Bool) -> Void)?

  private var drag: CaptureDragState?
  /// What a click would take: the window under the mouse, or without one the
  /// whole display.
  private var hoverWindow: WindowHitTestResult?
  private var highlightRect: CGRect?
  /// Nil while the mouse is on another display.
  private var mousePoint: CGPoint?
  private var trackingAreaReference: NSTrackingArea?
  private var isInteractionPaused = false

  init(
    frame frameRect: NSRect,
    displaySnapshot: FrozenDisplaySnapshot,
    windows: WindowHitTester
  ) {
    self.displaySnapshot = displaySnapshot
    self.windows = windows
    super.init(frame: frameRect)
    wantsLayer = true
  }

  required init?(coder: NSCoder) {
    fatalError("init(coder:) is not supported")
  }

  func pauseInteraction() {
    isInteractionPaused = true
    mousePoint = nil
    drag = nil
    hoverWindow = nil
    highlightRect = nil
    needsDisplay = true
  }

  override var acceptsFirstResponder: Bool { true }

  override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

  override func viewDidMoveToWindow() {
    super.viewDidMoveToWindow()
    if let scale = window?.backingScaleFactor {
      layer?.contentsScale = scale
    }
    hoverWindow = nil
    highlightRect = nil
    needsDisplay = true
  }

  override func updateTrackingAreas() {
    super.updateTrackingAreas()
    if let trackingAreaReference {
      removeTrackingArea(trackingAreaReference)
    }
    let options: NSTrackingArea.Options = [
      .mouseMoved, .mouseEnteredAndExited, .activeAlways, .inVisibleRect,
    ]
    let area = NSTrackingArea(rect: .zero, options: options, owner: self, userInfo: nil)
    addTrackingArea(area)
    trackingAreaReference = area
  }

  override func resetCursorRects() {
    super.resetCursorRects()
    addCursorRect(bounds, cursor: .crosshair)
  }

  // MARK: Keyboard

  override func keyDown(with event: NSEvent) {
    switch event.keyCode {
    case 123: moveMouse(dx: -1, dy: 0, event: event)
    case 124: moveMouse(dx: 1, dy: 0, event: event)
    case 125: moveMouse(dx: 0, dy: -1, event: event)
    case 126: moveMouse(dx: 0, dy: 1, event: event)
    case 53: // Escape
      onRequestCancel?(.escape)
    default:
      super.keyDown(with: event)
    }
  }

  // MARK: Mouse

  override func mouseMoved(with event: NSEvent) {
    trackMouse(at: localPoint(from: event))
  }

  override func mouseExited(with event: NSEvent) {
    guard drag == nil, mousePoint != nil else { return }
    mousePoint = nil
    clearHighlight()
  }

  /// Also called when the overlay appears, before the mouse has moved.
  func trackMouse(at point: CGPoint) {
    guard !isInteractionPaused else { return }
    if drag == nil {
      onMouse?(false)
      // The bar is not part of what can be captured.
      if subviews.contains(where: { !$0.isHidden && $0.frame.contains(point) }) {
        if mousePoint != nil {
          mousePoint = nil
          clearHighlight()
        }
        return
      }
    }
    let old = mousePoint
    mousePoint = point
    if let previous = drag {
      let current = CaptureDragState(startPoint: previous.startPoint, currentPoint: point)
      drag = current
      onMouse?(!current.isClick)
      setNeedsDisplay(changedArea(from: previous, to: current))
      return
    }
    refreshWindowHover(at: point)
    // Most moves stay within one window and only carry the magnifier along.
    if let old { setNeedsDisplay(loupeArea(at: old)) }
    setNeedsDisplay(loupeArea(at: point))
  }

  /// One pixel, or ten with Shift. Works while dragging too.
  private func moveMouse(dx: CGFloat, dy: CGFloat, event: NSEvent) {
    guard !isInteractionPaused, let mousePoint else { return }
    let step = (event.modifierFlags.contains(.shift) ? 10 : 1) / displaySnapshot.image.pointScale
    let point = CGPoint(
      x: max(0, min(mousePoint.x + dx * step, bounds.maxX - step)),
      y: max(step, min(mousePoint.y + dy * step, bounds.maxY))
    )
    let global = appKitPoint(for: point)
    // Moving the pointer this way sends no event.
    CGWarpMouseCursorPosition(
      CGPoint(x: global.x, y: CGDisplayBounds(CGMainDisplayID()).height - global.y))
    CGAssociateMouseAndMouseCursorPosition(1)
    trackMouse(at: point)
  }

  override func mouseDown(with event: NSEvent) {
    guard !isInteractionPaused else { return }
    let point = localPoint(from: event)
    trackMouse(at: point)
    drag = CaptureDragState(startPoint: point)
  }

  override func mouseDragged(with event: NSEvent) {
    guard drag != nil else { return }
    trackMouse(at: localPoint(from: event))
  }

  override func mouseUp(with event: NSEvent) {
    guard !isInteractionPaused else { return }
    guard let drag else {
      onDecision?(.cancelled(.tooSmall))
      return
    }
    self.drag = nil

    if drag.isClick {
      if let hoverWindow {
        onDecision?(
          .window(
            CaptureWindowDescriptor(
              windowID: hoverWindow.windowID,
              frameInAppKitPoints: hoverWindow.frameInAppKitPoints,
              primaryDisplayID: displaySnapshot.displayID,
              ownerPID: hoverWindow.ownerPID
            )
          )
        )
      } else {
        onDecision?(
          .region(displayID: displaySnapshot.displayID, rectInDisplayPoints: bounds)
        )
      }
      return
    }

    if let rect = selectionRect(for: drag) {
      onDecision?(
        .region(displayID: displaySnapshot.displayID, rectInDisplayPoints: rect)
      )
    } else {
      resetInteraction()
      onDecision?(.cancelled(.tooSmall))
    }
  }

  override func rightMouseDown(with event: NSEvent) {
    guard !isInteractionPaused else { return }
    resetInteraction()
    onRequestCancel?(.rightClick)
  }

  // MARK: Drawing

  override func draw(_ dirtyRect: NSRect) {
    super.draw(dirtyRect)
    guard let context = NSGraphicsContext.current?.cgContext else { return }

    context.draw(displaySnapshot.image.cgImage, in: bounds)

    NSColor.black.withAlphaComponent(0.28).setFill()
    bounds.fill()

    let selecting = drag.map { !$0.isClick } ?? false
    let revealRect = selecting ? drag.flatMap(draggedRect) : highlightRect
    if let revealRect, revealRect.width > 0, revealRect.height > 0 {
      context.saveGState()
      context.clip(to: revealRect)
      context.draw(displaySnapshot.image.cgImage, in: bounds)
      context.restoreGState()

      if selecting {
        Self.accent.withAlphaComponent(0.72).setStroke()
        let path = NSBezierPath(rect: revealRect)
        path.lineWidth = 1.5
        path.setLineDash([6, 4], count: 2, phase: 0)
        path.stroke()
      } else {
        // Inside, to be seen around windows that fill the screen too.
        Self.accent.setStroke()
        let path = NSBezierPath(rect: revealRect.insetBy(dx: 1, dy: 1))
        path.lineWidth = 2
        path.stroke()
      }
      let label = sizeLabel(for: revealRect)
      label.text.draw(in: label.frame)
    }

    guard let mousePoint else { return }
    let image = displaySnapshot.image
    let at = CaptureSelectionMath.pixel(
      at: mousePoint, height: bounds.height, pointScale: image.pointScale)
    CaptureLoupe(
      image: image.cgImage,
      x: max(0, min(at.x, image.cgImage.width - 1)),
      y: max(0, min(at.y, image.cgImage.height - 1))
    )?.draw(
      in: CaptureLoupe.frame(mouse: clamped(mousePoint), bounds: bounds),
      context: context,
      accent: Self.accent
    )
  }

  private static let accent = NSColor(
    srgbRed: 0xE9 / 255, green: 0x65 / 255, blue: 0x48 / 255, alpha: 1)

  /// In pixels, like the saved image and the magnifier.
  private func sizeLabel(for rect: CGRect) -> (text: NSAttributedString, frame: CGRect) {
    let scale = displaySnapshot.image.pointScale
    let text = NSAttributedString(
      string: "\(Int((rect.width * scale).rounded())) × \(Int((rect.height * scale).rounded()))",
      attributes: [
        .font: NSFont.monospacedDigitSystemFont(ofSize: 12, weight: .medium),
        .foregroundColor: NSColor.white,
        .backgroundColor: NSColor.black.withAlphaComponent(0.55),
      ])
    let size = text.size()
    var frame = CGRect(
      x: rect.minX,
      y: min(rect.maxY + 6, bounds.maxY - size.height - 4),
      width: size.width + 12,
      height: size.height + 4
    )
    frame.origin.x = max(
      bounds.minX + 2,
      min(frame.minX, bounds.maxX - frame.width - 2)
    )
    return (text, frame)
  }

  // MARK: Helpers

  private func localPoint(from event: NSEvent) -> CGPoint {
    convert(event.locationInWindow, from: nil)
  }

  private func appKitPoint(for localPoint: CGPoint) -> CGPoint {
    let screen = displaySnapshot.frameInAppKitPoints
    return CGPoint(
      x: screen.minX + localPoint.x,
      y: screen.minY + localPoint.y
    )
  }

  private func clamped(_ point: CGPoint) -> CGPoint {
    CGPoint(
      x: max(bounds.minX, min(point.x, bounds.maxX)),
      y: max(bounds.minY, min(point.y, bounds.maxY))
    )
  }

  private func loupeArea(at point: CGPoint) -> CGRect {
    CaptureLoupe.frame(mouse: clamped(point), bounds: bounds).insetBy(dx: -2, dy: -2)
  }

  /// What has to be drawn again when the mouse moves during a drag.
  func changedArea(from old: CaptureDragState, to new: CaptureDragState) -> CGRect {
    // The outline of the window gives way to the selection, or comes back.
    guard old.isClick == new.isClick else { return bounds }
    var area = loupeArea(at: old.currentPoint).union(loupeArea(at: new.currentPoint))
    if !new.isClick {
      for rect in [old, new].compactMap(draggedRect) {
        // The outline is centered on the edge.
        area = area.union(rect.insetBy(dx: -3, dy: -3))
          .union(sizeLabel(for: rect).frame.insetBy(dx: -3, dy: -3))
      }
    }
    return area.integral.intersection(bounds)
  }

  private func selectionRect(for drag: CaptureDragState) -> CGRect? {
    CaptureSelectionMath.pixelSelectionRect(
      start: drag.startPoint,
      end: drag.currentPoint,
      bounds: bounds,
      pointScale: displaySnapshot.image.pointScale
    )
  }

  /// What the drag covers, even while that is still too small to be taken.
  private func draggedRect(_ drag: CaptureDragState) -> CGRect? {
    selectionRect(for: drag)
      ?? CaptureSelectionMath.normalizedRect(
        start: drag.startPoint, end: drag.currentPoint
      ).intersection(bounds)
  }

  private func refreshWindowHover(at point: CGPoint) {
    hoverWindow = windows.hitTest(appKitPoint: appKitPoint(for: point))
    let rect =
      hoverWindow.map {
        CaptureGeometry.localRect(
          fromGlobalRect: $0.frameInAppKitPoints,
          screenFrame: displaySnapshot.frameInAppKitPoints
        ).intersection(bounds)
      } ?? bounds
    if rect != highlightRect {
      highlightRect = rect
      needsDisplay = true
    }
  }

  private func clearHighlight() {
    hoverWindow = nil
    highlightRect = nil
    needsDisplay = true
  }

  private func resetInteraction() {
    drag = nil
    hoverWindow = nil
    highlightRect = nil
    needsDisplay = true
  }
}
