import AppKit
import Foundation

enum PinGeometry {
  static let scaleRange: ClosedRange<CGFloat> = 0.2...5
  static let opacityRange: ClosedRange<CGFloat> = 0.2...1
  static let minimumSide: CGFloat = 24

  /// Scales `frame` around `anchor`, which stays over the same image detail.
  static func zoomed(
    _ frame: CGRect,
    by factor: CGFloat,
    around anchor: CGPoint,
    originalSize: CGSize
  ) -> CGRect {
    guard
      factor.isFinite, factor > 0,
      frame.width > 0, frame.height > 0,
      originalSize.width > 0, originalSize.height > 0
    else {
      return frame
    }
    let current = frame.width / originalSize.width
    let shortSide = min(originalSize.width, originalSize.height)
    // Small captures and long ones shrunk to fit may already sit outside the
    // usual range; never force them to jump back into it.
    let lower = min(max(scaleRange.lowerBound, minimumSide / shortSide), current)
    let upper = max(scaleRange.upperBound, current)
    let scale = min(max(current * factor, lower), upper)
    let ratio = scale / current
    return CGRect(
      x: anchor.x - (anchor.x - frame.minX) * ratio,
      y: anchor.y - (anchor.y - frame.minY) * ratio,
      width: originalSize.width * scale,
      height: originalSize.height * scale
    )
  }

  /// Where a pin without an on-screen origin appears: centred, shrunk to fit.
  static func centeredFrame(imageSize: CGSize, visibleFrame: CGRect) -> CGRect {
    let scale = min(
      1,
      visibleFrame.width * 0.8 / max(imageSize.width, 1),
      visibleFrame.height * 0.8 / max(imageSize.height, 1)
    )
    let size = CGSize(width: imageSize.width * scale, height: imageSize.height * scale)
    return CGRect(
      x: visibleFrame.midX - size.width / 2,
      y: visibleFrame.midY - size.height / 2,
      width: size.width,
      height: size.height
    )
  }
}

@MainActor
protocol PinServing: AnyObject {
  var onCopy: ((Data) -> Bool)? { get set }
  var onSave: (@MainActor (Data, Date) async -> Bool)? { get set }
  var onCountChanged: ((Int) -> Void)? { get set }
  /// `frame` is in AppKit screen points; nil centres the pin on the screen
  /// under the pointer. Returns false when the image cannot be read.
  func pin(pngData: Data, capturedAt: Date, frame: CGRect?) -> Bool
  func closeAll()
}

/// Keeps pinned screenshots floating above other windows.
@MainActor
final class PinWindowController: PinServing {
  var onCopy: ((Data) -> Bool)?
  var onSave: (@MainActor (Data, Date) async -> Bool)?
  var onCountChanged: ((Int) -> Void)?

  private(set) var panels: [PinPanel] = []

  func pin(pngData: Data, capturedAt: Date, frame: CGRect?) -> Bool {
    guard let image = NSBitmapImageRep(data: pngData)?.cgImage else { return false }
    let mouse = NSEvent.mouseLocation
    let screen = NSScreen.screens.first { screen in
      frame.map { screen.frame.intersects($0) } ?? screen.frame.contains(mouse)
    } ?? NSScreen.main
    let scale = screen?.backingScaleFactor ?? 2
    let originalSize = frame?.size ?? CGSize(
      width: CGFloat(image.width) / scale,
      height: CGFloat(image.height) / scale
    )
    let initialFrame = frame ?? PinGeometry.centeredFrame(
      imageSize: originalSize,
      visibleFrame: screen?.visibleFrame ?? CGRect(x: 0, y: 0, width: 1440, height: 900)
    )

    let panel = PinPanel(image: image, frame: initialFrame, originalSize: originalSize)
    panel.onCopy = { [weak self] in
      self?.onCopy?(pngData) ?? false
    }
    panel.onSave = { [weak self] in
      await self?.onSave?(pngData, capturedAt) ?? false
    }
    panel.onRequestClose = { [weak self, weak panel] in
      guard let self, let panel else { return }
      close(panel)
    }
    panel.onRequestCloseAll = { [weak self] in
      self?.closeAll()
    }
    panels.append(panel)
    panel.orderFrontRegardless()
    onCountChanged?(panels.count)
    return true
  }

  func closeAll() {
    let closing = panels
    panels.removeAll()
    closing.forEach { $0.close() }
    if !closing.isEmpty {
      onCountChanged?(0)
    }
  }

  private func close(_ panel: PinPanel) {
    guard let index = panels.firstIndex(where: { $0 === panel }) else { return }
    panels.remove(at: index)
    panel.close()
    onCountChanged?(panels.count)
  }
}

@MainActor
final class PinPanel: NSPanel {
  var onCopy: (() -> Bool)?
  var onSave: (@MainActor () async -> Bool)?
  var onRequestClose: (() -> Void)?
  var onRequestCloseAll: (() -> Void)?

  private let originalSize: CGSize
  let pinView: PinImageView

  init(image: CGImage, frame: CGRect, originalSize: CGSize) {
    self.originalSize = originalSize
    self.pinView = PinImageView(image: image)
    super.init(
      contentRect: frame,
      styleMask: [.borderless, .nonactivatingPanel],
      backing: .buffered,
      defer: false
    )
    isOpaque = false
    backgroundColor = .clear
    hasShadow = true
    level = .floating
    collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
    hidesOnDeactivate = false
    isReleasedWhenClosed = false
    contentView = pinView
    setFrame(frame, display: true)
    setAccessibilityLabel(tr("贴图", "Pin"))
  }

  override var canBecomeKey: Bool { true }

  // Zooming may legitimately push parts of the image off screen.
  override func constrainFrameRect(_ frameRect: NSRect, to screen: NSScreen?) -> NSRect {
    frameRect
  }

  override func becomeKey() {
    super.becomeKey()
    pinView.isHighlighted = true
  }

  override func resignKey() {
    super.resignKey()
    pinView.isHighlighted = false
  }

  // MARK: Actions

  func zoom(by factor: CGFloat, around anchor: CGPoint) {
    let target = PinGeometry.zoomed(
      frame,
      by: factor,
      around: anchor,
      originalSize: originalSize
    )
    setFrame(target, display: true)
    invalidateShadow()
  }

  func changeOpacity(by delta: CGFloat) {
    alphaValue = min(
      max(alphaValue + delta, PinGeometry.opacityRange.lowerBound),
      PinGeometry.opacityRange.upperBound
    )
  }

  @objc func copyPin() {
    pinView.showNotice(onCopy?() == true ? tr("已复制", "Copied") : tr("复制失败", "Couldn't copy"))
  }

  @objc func savePin() {
    Task { [weak self] in
      guard let onSave = self?.onSave else { return }
      let isSaved = await onSave()
      self?.pinView.showNotice(isSaved
        ? tr("已保存到桌面", "Saved to the desktop")
        : tr("保存失败", "Couldn't save"))
    }
  }

  @objc func restoreOriginalSize() {
    alphaValue = 1
    zoom(
      by: originalSize.width / max(frame.width, 1),
      around: CGPoint(x: frame.midX, y: frame.midY)
    )
  }

  @objc func closePin() {
    onRequestClose?()
  }

  @objc func closeAllPins() {
    onRequestCloseAll?()
  }

  func makeMenu() -> NSMenu {
    let menu = NSMenu()
    let items: [(String, Selector, String)?] = [
      (tr("复制", "Copy"), #selector(copyPin), "c"),
      (tr("保存到桌面", "Save to Desktop"), #selector(savePin), "s"),
      (tr("原始大小", "Original Size"), #selector(restoreOriginalSize), ""),
      nil,
      (tr("关闭", "Close"), #selector(closePin), "w"),
      (tr("关闭全部贴图", "Close All Pins"), #selector(closeAllPins), ""),
    ]
    for item in items {
      guard let (title, action, key) = item else {
        menu.addItem(.separator())
        continue
      }
      menu.addItem(withTitle: title, action: action, keyEquivalent: key).target = self
    }
    return menu
  }

  // MARK: Keyboard

  override func keyDown(with event: NSEvent) {
    guard event.keyCode == 53 else {
      super.keyDown(with: event)
      return
    }
    onRequestClose?()
  }

  override func performKeyEquivalent(with event: NSEvent) -> Bool {
    let modifiers = event.modifierFlags.intersection([.command, .shift, .option, .control])
    guard event.type == .keyDown, modifiers == .command else {
      return super.performKeyEquivalent(with: event)
    }
    switch event.charactersIgnoringModifiers?.lowercased() {
    case "c": copyPin()
    case "s": savePin()
    case "w": closePin()
    default: return super.performKeyEquivalent(with: event)
    }
    return true
  }
}

/// A small cross without a background. The soft shadow keeps it visible on
/// light images.
@MainActor
final class PinCloseButton: NSButton {
  static let side: CGFloat = 22
  static let restingOpacity: CGFloat = 0.55

  init(target: AnyObject, action: Selector) {
    super.init(frame: CGRect(x: 0, y: 0, width: Self.side, height: Self.side))
    self.target = target
    self.action = action
    isBordered = false
    imagePosition = .imageOnly
    image = NSImage(systemSymbolName: "xmark", accessibilityDescription: tr("关闭贴图", "Close pin"))?
      .withSymbolConfiguration(.init(pointSize: 9, weight: .bold))
    contentTintColor = .white
    toolTip = tr("关闭贴图", "Close pin")
    alphaValue = Self.restingOpacity
    wantsLayer = true
    let shadow = NSShadow()
    shadow.shadowColor = NSColor.black.withAlphaComponent(0.8)
    shadow.shadowBlurRadius = 2
    shadow.shadowOffset = .zero
    self.shadow = shadow
    addTrackingArea(
      NSTrackingArea(
        rect: .zero,
        options: [.mouseEnteredAndExited, .activeAlways, .inVisibleRect],
        owner: self
      )
    )
  }

  required init?(coder: NSCoder) {
    fatalError("init(coder:) is not supported")
  }

  // Works on the first click, even while another app is active.
  override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

  override func mouseEntered(with event: NSEvent) {
    alphaValue = 1
  }

  override func mouseExited(with event: NSEvent) {
    alphaValue = Self.restingOpacity
  }
}

@MainActor
final class PinImageView: NSView {
  /// Core Animation cannot show a texture larger than this.
  static let maximumTextureSide = 8_192

  private let noticeLabel = NSTextField(labelWithString: "")
  private var noticeTask: Task<Void, Never>?
  private(set) lazy var closeButton = PinCloseButton(
    target: self,
    action: #selector(closeButtonPressed)
  )

  var isHighlighted = false {
    didSet { updateBorder() }
  }

  init(image: CGImage) {
    super.init(frame: .zero)
    wantsLayer = true
    layerContentsRedrawPolicy = .never
    layer?.contents = Self.displayImage(image)
    layer?.contentsGravity = .resize
    layer?.minificationFilter = .trilinear
    updateBorder()

    noticeLabel.font = .systemFont(ofSize: 12, weight: .medium)
    noticeLabel.textColor = .white
    noticeLabel.alignment = .center
    noticeLabel.wantsLayer = true
    noticeLabel.layer?.backgroundColor = NSColor.black.withAlphaComponent(0.65).cgColor
    noticeLabel.layer?.cornerRadius = 5
    noticeLabel.isHidden = true
    addSubview(noticeLabel)
    addSubview(closeButton)
    setAccessibilityLabel(tr("贴图", "Pin"))
  }

  required init?(coder: NSCoder) {
    fatalError("init(coder:) is not supported")
  }

  static func displayImage(_ image: CGImage) -> CGImage {
    let side = max(image.width, image.height)
    guard side > maximumTextureSide else { return image }
    let scale = CGFloat(maximumTextureSide) / CGFloat(side)
    let width = max(1, Int(CGFloat(image.width) * scale))
    let height = max(1, Int(CGFloat(image.height) * scale))
    guard
      let context = CGContext(
        data: nil,
        width: width,
        height: height,
        bitsPerComponent: 8,
        bytesPerRow: 0,
        space: CGColorSpace(name: CGColorSpace.sRGB) ?? CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
      )
    else {
      return image
    }
    context.interpolationQuality = .high
    context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
    return context.makeImage() ?? image
  }

  func showNotice(_ message: String) {
    noticeLabel.stringValue = message
    noticeLabel.isHidden = false
    needsLayout = true
    noticeTask?.cancel()
    noticeTask = Task { [weak self] in
      try? await Task.sleep(for: .milliseconds(1200))
      guard !Task.isCancelled else { return }
      self?.noticeLabel.isHidden = true
    }
  }

  @objc private func closeButtonPressed() {
    panel?.closePin()
  }

  override func layout() {
    super.layout()
    closeButton.setFrameOrigin(
      CGPoint(x: 2, y: bounds.maxY - PinCloseButton.side - 2)
    )
    let size = noticeLabel.fittingSize
    noticeLabel.frame = CGRect(
      x: bounds.midX - (size.width + 16) / 2,
      y: bounds.midY - (size.height + 6) / 2,
      width: size.width + 16,
      height: size.height + 6
    )
  }

  private func updateBorder() {
    layer?.borderWidth = 1
    layer?.borderColor = isHighlighted
      ? SnapClipDesign.appKitAccent.cgColor
      : NSColor.black.withAlphaComponent(0.18).cgColor
  }

  // MARK: Mouse

  private var panel: PinPanel? { window as? PinPanel }

  override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

  override func mouseDown(with event: NSEvent) {
    if event.clickCount == 2 {
      panel?.closePin()
      return
    }
    panel?.makeKey()
    panel?.performDrag(with: event)
  }

  override func scrollWheel(with event: NSEvent) {
    // Leftover momentum would keep resizing after the fingers are lifted.
    guard let panel, event.momentumPhase.isEmpty else { return }
    let delta = event.hasPreciseScrollingDeltas
      ? event.scrollingDeltaY
      : event.scrollingDeltaY * 10
    guard delta != 0 else { return }
    if event.modifierFlags.contains(.command) {
      panel.changeOpacity(by: delta * 0.005)
    } else {
      panel.zoom(by: exp(delta * 0.005), around: NSEvent.mouseLocation)
    }
  }

  override func magnify(with event: NSEvent) {
    panel?.zoom(by: 1 + event.magnification, around: NSEvent.mouseLocation)
  }

  override func menu(for event: NSEvent) -> NSMenu? {
    panel?.makeMenu()
  }
}
