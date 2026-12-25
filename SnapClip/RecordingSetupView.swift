import AppKit
@preconcurrency import AVFoundation
import Combine
import SwiftUI

/// Red as the light of a camera, also in dark mode.
extension SnapClipDesign {
  static let recordingRed = Color(hex: "E5372A")
  static let appKitRecordingRed = NSColor(
    srgbRed: 0xE5 / 255, green: 0x37 / 255, blue: 0x2A / 255, alpha: 1)
}

enum RecordingMenu: Equatable {
  case microphone
  case camera
  case mouse
}

struct RecordingMenuRow: Identifiable {
  let id: Int
  let title: String
  var isOn = false
  var isEnabled = true
  var action: @MainActor () -> Void = {}
}

@MainActor
final class RecordingSetupModel: ObservableObject {
  @Published var options: RecordingOptions
  @Published var openMenu: RecordingMenu?
  @Published var error: String?

  init(options: RecordingOptions) {
    self.options = options
  }
}

/// The chosen area on top of the frozen screen, with everything there is to
/// decide before a recording. Coordinates are display-local points.
@MainActor
final class RecordingSetupView: NSView {
  let displaySnapshot: FrozenDisplaySnapshot
  let model: RecordingSetupModel
  var onStart: (() -> Void)?
  var onCancel: (() -> Void)?
  /// Called around questions of the system, which this overlay would cover.
  var onSystemPrompt: ((_ isShown: Bool) -> Void)?

  private(set) var area: CGRect
  private var camera: CameraBubbleView?
  private var panel: FirstMouseHostingView<RecordingSetupPanel>?
  private var menuList: FirstMouseHostingView<RecordingMenuList>?
  private var observation: AnyCancellable?
  private var trackingAreaReference: NSTrackingArea?

  /// Where the panel was dragged to, else it follows the area.
  private var movedPanelOrigin: CGPoint?

  private enum Drag {
    case move
    case panel(CGRect)
    case resize(RecordingGrip)
  }

  private var drag: (kind: Drag, start: CGPoint, area: CGRect)?

  init(displaySnapshot: FrozenDisplaySnapshot, area: CGRect, options: RecordingOptions) {
    self.displaySnapshot = displaySnapshot
    let bounds = CGRect(origin: .zero, size: displaySnapshot.frameInAppKitPoints.size)
    self.area = RecordingMetrics.recordableRect(area.intersection(bounds), bounds: bounds)
    model = RecordingSetupModel(options: options)
    super.init(frame: bounds)

    let panel = FirstMouseHostingView(
      rootView: RecordingSetupPanel(
        model: model,
        onStart: { [weak self] in self?.onStart?() },
        onMicrophone: { [weak self] in self?.toggleMicrophone() },
        onCamera: { [weak self] in self?.toggleCamera() }
      ))
    addSubview(panel)
    self.panel = panel
    observation = model.objectWillChange.sink { [weak self] in
      // The new values are in place once this has returned.
      DispatchQueue.main.async { [weak self] in
        MainActor.assumeIsolated { self?.needsLayout = true }
      }
    }
  }

  required init?(coder: NSCoder) {
    fatalError("init(coder:) is not supported")
  }

  /// Hands the running camera over to the recording.
  func takeCamera() -> CameraBubbleView? {
    defer { camera = nil }
    camera?.removeFromSuperview()
    return camera
  }

  func tearDown() {
    camera?.stop()
    camera?.removeFromSuperview()
    camera = nil
  }

  /// Returns true if Escape closed the menu instead of everything.
  func closeMenu() -> Bool {
    guard model.openMenu != nil else { return false }
    model.openMenu = nil
    return true
  }

  override var acceptsFirstResponder: Bool { true }
  override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

  // MARK: Layout and drawing

  override func layout() {
    super.layout()
    if let camera {
      camera.frame = RecordingLayout.cameraFrame(in: area)
    }
    guard let panel else { return }
    // Out of the way while the area changes.
    switch drag?.kind {
    case .move, .resize: panel.isHidden = true
    case .panel, nil: panel.isHidden = false
    }
    panel.frame = RecordingLayout.panelFrame(
      size: panel.fittingSize, area: area, bounds: bounds, movedTo: movedPanelOrigin)
    layoutMenu(below: panel.frame)
  }

  private func layoutMenu(below panel: CGRect) {
    menuList?.removeFromSuperview()
    menuList = nil
    guard let open = model.openMenu, drag == nil else { return }
    let view = FirstMouseHostingView(rootView: RecordingMenuList(rows: rows(of: open)))
    let size = view.fittingSize
    let column: CGFloat =
      switch open {
      case .microphone: 1
      case .camera: 2
      case .mouse: 3
      }
    let center = panel.minX + RecordingSetupPanel.columnCenter(column)
    // Under the names of the switches, or above the switches without room.
    var y = panel.minY + 8 - size.height
    if y < bounds.minY + 4 { y = panel.minY + 72 }
    view.frame = CGRect(
      x: min(max(center - 20, bounds.minX + 4), bounds.maxX - 4 - size.width),
      y: y, width: size.width, height: size.height)
    addSubview(view)
    menuList = view
  }

  override func draw(_ dirtyRect: NSRect) {
    guard let context = NSGraphicsContext.current?.cgContext else { return }
    context.draw(displaySnapshot.image.cgImage, in: bounds)
    NSColor.black.withAlphaComponent(0.45).setFill()
    bounds.fill()
    context.saveGState()
    context.clip(to: area)
    context.draw(displaySnapshot.image.cgImage, in: bounds)
    context.restoreGState()

    SnapClipDesign.appKitRecordingRed.setStroke()
    let border = NSBezierPath(rect: area)
    border.lineWidth = 2
    border.stroke()
    for grip in RecordingGrip.all {
      let point = grip.point(on: area)
      let dot = NSBezierPath(
        ovalIn: CGRect(x: point.x - 4.5, y: point.y - 4.5, width: 9, height: 9))
      dot.lineWidth = 1.5
      NSColor.white.setFill()
      dot.fill()
      dot.stroke()
    }
    drawSize()
  }

  private func drawSize() {
    let scale = displaySnapshot.image.pointScale
    let text =
      "\(Int((area.width * scale).rounded())) × \(Int((area.height * scale).rounded()))"
      as NSString
    let attributes: [NSAttributedString.Key: Any] = [
      .font: NSFont.monospacedDigitSystemFont(ofSize: 12, weight: .medium),
      .foregroundColor: NSColor.white,
    ]
    let size = text.size(withAttributes: attributes)
    var label = CGRect(
      x: area.minX, y: area.maxY + 8, width: size.width + 12, height: size.height + 4)
    if label.maxY > bounds.maxY - 4 { label.origin.y = area.maxY - 8 - label.height }
    label.origin.x = min(max(label.minX, bounds.minX + 4), bounds.maxX - 4 - label.width)
    NSColor.black.withAlphaComponent(0.62).setFill()
    NSBezierPath(roundedRect: label, xRadius: 4, yRadius: 4).fill()
    text.draw(at: CGPoint(x: label.minX + 6, y: label.minY + 2), withAttributes: attributes)
  }

  // MARK: Mouse

  override func updateTrackingAreas() {
    super.updateTrackingAreas()
    if let trackingAreaReference { removeTrackingArea(trackingAreaReference) }
    let area = NSTrackingArea(
      rect: .zero, options: [.mouseMoved, .cursorUpdate, .activeAlways, .inVisibleRect],
      owner: self, userInfo: nil)
    addTrackingArea(area)
    trackingAreaReference = area
  }

  override func cursorUpdate(with event: NSEvent) { updateCursor(event) }
  override func mouseMoved(with event: NSEvent) { updateCursor(event) }

  private func updateCursor(_ event: NSEvent) {
    let point = convert(event.locationInWindow, from: nil)
    if hitTest(convert(point, to: superview)) !== self {
      NSCursor.arrow.set()
    } else if let grip = RecordingGrip.hit(area, at: point) {
      Self.cursor(for: grip).set()
    } else {
      (area.contains(point) ? NSCursor.openHand : .arrow).set()
    }
  }

  private static func cursor(for grip: RecordingGrip) -> NSCursor {
    if #available(macOS 15.0, *) {
      let position: NSCursor.FrameResizePosition =
        switch (grip.x, grip.y) {
        case (-1, 1): .topLeft
        case (0, 1): .top
        case (1, 1): .topRight
        case (-1, 0): .left
        case (1, 0): .right
        case (-1, -1): .bottomLeft
        case (0, -1): .bottom
        default: .bottomRight
        }
      return .frameResize(position: position, directions: .all)
    }
    return grip.x == 0 ? .resizeUpDown : grip.y == 0 ? .resizeLeftRight : .crosshair
  }

  override func mouseDown(with event: NSEvent) {
    if closeMenu() { return }
    let point = convert(event.locationInWindow, from: nil)
    // Clicks between its controls, handed on by the background.
    if let panel, panel.frame.contains(point) {
      drag = (.panel(panel.frame), point, area)
      NSCursor.closedHand.set()
      return
    }
    if let grip = RecordingGrip.hit(area, at: point) {
      drag = (.resize(grip), point, area)
    } else if area.contains(point) {
      drag = (.move, point, area)
      NSCursor.closedHand.set()
    }
  }

  override func mouseDragged(with event: NSEvent) {
    guard let drag else { return }
    let point = convert(event.locationInWindow, from: nil)
    let delta = CGSize(width: point.x - drag.start.x, height: point.y - drag.start.y)
    switch drag.kind {
    case .resize(let grip):
      area = grip.resize(drag.area, by: delta, bounds: bounds)
    case .move:
      area.origin = CGPoint(
        x: min(max(drag.area.minX + delta.width, bounds.minX), bounds.maxX - area.width),
        y: min(max(drag.area.minY + delta.height, bounds.minY), bounds.maxY - area.height))
    case .panel(let frame):
      movedPanelOrigin = CGPoint(x: frame.minX + delta.width, y: frame.minY + delta.height)
      needsLayout = true
      return
    }
    needsLayout = true
    needsDisplay = true
  }

  override func mouseUp(with event: NSEvent) {
    guard let ended = drag else { return }
    drag = nil
    if case .panel = ended.kind {
      needsLayout = true
      return updateCursor(event)
    }
    area = CaptureGeometry.displayRectAlignedToPixels(
      area, pointScale: displaySnapshot.image.pointScale
    ).intersection(bounds)
    needsLayout = true
    needsDisplay = true
    updateCursor(event)
  }

  // MARK: Devices

  private func toggleMicrophone() {
    setMicrophone(!model.options.recordsMicrophone, deviceID: model.options.microphoneID)
  }

  private func setMicrophone(_ isOn: Bool, deviceID: String?) {
    model.error = nil
    guard isOn else {
      model.options.recordsMicrophone = false
      return
    }
    Task {
      guard await isAllowed(.audio) else {
        model.options.recordsMicrophone = false
        model.error = tr(
          "没有麦克风权限，点麦克风旁的箭头去打开",
          "No microphone permission. Use the arrow next to it to allow it")
        return
      }
      guard AVCaptureDevice.default(for: .audio) != nil else {
        model.error = tr("没有找到麦克风", "No microphone found")
        return
      }
      model.options.microphoneID = deviceID
      model.options.recordsMicrophone = true
    }
  }

  private func toggleCamera() {
    setCamera(!model.options.showsCamera, deviceID: model.options.cameraID)
  }

  private func setCamera(_ isOn: Bool, deviceID: String?) {
    model.error = nil
    tearDown()
    model.options.showsCamera = false
    guard isOn else { return }
    Task {
      guard await isAllowed(.video) else {
        model.error = tr(
          "没有摄像头权限，点摄像头旁的箭头去打开",
          "No camera permission. Use the arrow next to it to allow it")
        return
      }
      // The overlay may have been closed in the meantime.
      guard window != nil, camera == nil else { return }
      do {
        let camera = try CameraBubbleView(deviceID: deviceID)
        self.camera = camera
        addSubview(camera, positioned: .below, relativeTo: panel)
        model.options.cameraID = deviceID
        model.options.showsCamera = true
      } catch {
        model.error = tr(
          "摄像头打不开：\(error.localizedDescription)",
          "The camera couldn't be opened: \(error.localizedDescription)")
      }
    }
  }

  private func isAllowed(_ type: AVMediaType) async -> Bool {
    switch AVCaptureDevice.authorizationStatus(for: type) {
    case .authorized:
      return true
    case .notDetermined:
      onSystemPrompt?(true)
      defer { onSystemPrompt?(false) }
      return await AVCaptureDevice.requestAccess(for: type)
    default:
      return false
    }
  }

  private func rows(of menu: RecordingMenu) -> [RecordingMenuRow] {
    let options = model.options
    switch menu {
    case .mouse:
      return [
        RecordingMenuRow(
          id: 0, title: tr("录下鼠标指针", "Record the Pointer"), isOn: options.showsPointer
        ) { [weak self] in self?.model.options.showsPointer.toggle() },
        RecordingMenuRow(
          id: 1, title: tr("标出鼠标点击", "Highlight Clicks"), isOn: options.marksClicks
        ) { [weak self] in self?.model.options.marksClicks.toggle() },
      ]
    case .microphone:
      return deviceRows(
        type: .audio, deviceTypes: [.microphone], chosen: options.microphoneID,
        isOn: options.recordsMicrophone, missing: tr("没有找到麦克风", "No microphone found"),
        settings: "Privacy_Microphone"
      ) { [weak self] in self?.setMicrophone(true, deviceID: $0) }
    case .camera:
      return deviceRows(
        type: .video, deviceTypes: [.builtInWideAngleCamera, .external, .continuityCamera],
        chosen: options.cameraID, isOn: options.showsCamera,
        missing: tr("没有找到摄像头", "No camera found"), settings: "Privacy_Camera"
      ) { [weak self] in self?.setCamera(true, deviceID: $0) }
    }
  }

  private func deviceRows(
    type: AVMediaType, deviceTypes: [AVCaptureDevice.DeviceType], chosen: String?, isOn: Bool,
    missing: String, settings: String, choose: @escaping @MainActor (String?) -> Void
  ) -> [RecordingMenuRow] {
    let status = AVCaptureDevice.authorizationStatus(for: type)
    if status == .denied || status == .restricted {
      return [
        RecordingMenuRow(id: 0, title: tr("打开系统设置…", "Open System Settings…")) {
          [weak self] in
          self?.model.openMenu = nil
          let link = "x-apple.systempreferences:com.apple.preference.security?\(settings)"
          if let url = URL(string: link) { NSWorkspace.shared.open(url) }
          // Makes room for the settings window.
          self?.onCancel?()
        }
      ]
    }
    let devices = AVCaptureDevice.DiscoverySession(
      deviceTypes: deviceTypes, mediaType: type, position: .unspecified
    ).devices
    guard !devices.isEmpty else {
      return [RecordingMenuRow(id: 0, title: missing, isEnabled: false)]
    }
    let isKnown = devices.contains { $0.uniqueID == chosen }
    let standard = RecordingMenuRow(
      id: 0, title: tr("系统默认", "System Default"), isOn: isOn && !isKnown
    ) { [weak self] in
      self?.model.openMenu = nil
      choose(nil)
    }
    return [standard]
      + devices.enumerated().map { index, device in
        let id = device.uniqueID
        return RecordingMenuRow(
          id: index + 1, title: device.localizedName, isOn: isOn && id == chosen
        ) { [weak self] in
          self?.model.openMenu = nil
          choose(id)
        }
      }
  }
}

// MARK: - Controls

/// SwiftUI keeps all clicks on its views to itself, except those on AppKit
/// views. This one, behind the controls, lets the panel be dragged.
private struct PanelBackground: NSViewRepresentable {
  final class Background: NSView {
    private var setup: RecordingSetupView? {
      var view = superview
      while let current = view {
        if let setup = current as? RecordingSetupView { return setup }
        view = current.superview
      }
      return nil
    }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with event: NSEvent) { setup?.mouseDown(with: event) }
    override func mouseDragged(with event: NSEvent) { setup?.mouseDragged(with: event) }
    override func mouseUp(with event: NSEvent) { setup?.mouseUp(with: event) }
  }

  func makeNSView(context: Context) -> Background { Background() }
  func updateNSView(_ view: Background, context: Context) {}
}

struct RecordingSetupPanel: View {
  private static let width: CGFloat = 336
  private static let padding: CGFloat = 12

  /// Middle of one of the four switches, from the left edge.
  static func columnCenter(_ column: CGFloat) -> CGFloat {
    padding + (width - 2 * padding) / 4 * (column + 0.5)
  }

  @ObservedObject var model: RecordingSetupModel
  let onStart: () -> Void
  let onMicrophone: () -> Void
  let onCamera: () -> Void
  @Environment(\.colorScheme) private var colorScheme

  private var canRecordSound: Bool { model.options.format == .mp4 }

  var body: some View {
    VStack(spacing: 10) {
      Button(action: onStart) {
        Text(tr("开始录制", "Start Recording"))
          .font(.system(size: 14, weight: .semibold))
          .foregroundStyle(.white)
          .frame(maxWidth: .infinity)
          .frame(height: 40)
          .background(
            SnapClipDesign.accent,
            in: RoundedRectangle(cornerRadius: SnapClipDesign.radiusS, style: .continuous)
          )
          .contentShape(Rectangle())
      }
      .buttonStyle(.plain)
      .padding(.horizontal, 4)

      HStack(spacing: 18) {
        Text(tr("格式", "Format"))
          .foregroundStyle(SnapClipDesign.textSecondary(for: colorScheme))
          .allowsHitTesting(false)
        ForEach(RecordingFormat.allCases, id: \.self) { format in
          formatButton(format)
        }
        Spacer(minLength: 0)
        if !canRecordSound {
          Text(tr("没有声音", "No sound"))
            .font(.system(size: 11))
            .foregroundStyle(SnapClipDesign.textSecondary(for: colorScheme))
            .allowsHitTesting(false)
        }
      }
      .font(.system(size: 13))
      .padding(.horizontal, 8)
      .frame(height: 24)

      HStack(spacing: 0) {
        toggle(
          tr("电脑声音", "Sound"), symbol: "speaker.wave.2",
          isOn: model.options.recordsSystemSound, isEnabled: canRecordSound
        ) { model.options.recordsSystemSound.toggle() }
        toggle(
          tr("麦克风", "Microphone"), symbol: "mic",
          isOn: model.options.recordsMicrophone, isEnabled: canRecordSound, menu: .microphone,
          action: onMicrophone)
        toggle(
          tr("摄像头", "Camera"), symbol: "video", isOn: model.options.showsCamera,
          menu: .camera, action: onCamera)
        toggle(
          tr("鼠标", "Mouse"), symbol: "cursorarrow.rays", isOn: model.options.showsMouse,
          menu: .mouse
        ) { model.options.toggleMouse() }
      }

      if let error = model.error {
        Text(error)
          .font(.system(size: 11))
          .foregroundStyle(SnapClipDesign.recordingRed)
          .multilineTextAlignment(.center)
          .fixedSize(horizontal: false, vertical: true)
          .allowsHitTesting(false)
      }
    }
    .padding(Self.padding)
    .frame(width: Self.width)
    .background(PanelBackground())
    .background {
      RoundedRectangle(cornerRadius: 14, style: .continuous)
        .fill(SnapClipDesign.surface(for: colorScheme))
        .shadow(color: .black.opacity(0.25), radius: 8, y: 2)
    }
    .foregroundStyle(SnapClipDesign.textPrimary(for: colorScheme))
  }

  private func formatButton(_ format: RecordingFormat) -> some View {
    let isSelected = model.options.format == format
    return Button {
      model.options.format = format
    } label: {
      HStack(spacing: 6) {
        Circle()
          .strokeBorder(
            isSelected
              ? SnapClipDesign.accent
              : SnapClipDesign.textSecondary(for: colorScheme).opacity(0.6),
            lineWidth: isSelected ? 5 : 1.3
          )
          .frame(width: 15, height: 15)
        Text(format.title)
      }
      .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .accessibilityAddTraits(isSelected ? .isSelected : [])
  }

  private func toggle(
    _ title: String, symbol: String, isOn: Bool, isEnabled: Bool = true,
    menu: RecordingMenu? = nil, action: @escaping () -> Void
  ) -> some View {
    let isShownOn = isOn && isEnabled
    return VStack(spacing: 5) {
      HStack(spacing: 1) {
        Button(action: action) {
          Image(systemName: symbol)
            .font(.system(size: 17))
            .foregroundStyle(
              isShownOn ? SnapClipDesign.accent : SnapClipDesign.textSecondary(for: colorScheme)
            )
            .frame(width: 30, height: 28)
            .overlay {
              if !isShownOn { slash }
            }
            .contentShape(Rectangle())
        }
        .accessibilityLabel(title)
        .accessibilityValue(isShownOn ? tr("开", "On") : tr("关", "Off"))
        if let menu {
          Button {
            model.openMenu = model.openMenu == menu ? nil : menu
          } label: {
            Image(systemName: "chevron.down")
              .font(.system(size: 9, weight: .semibold))
              .frame(width: 16, height: 28)
              .contentShape(Rectangle())
          }
          .accessibilityLabel(tr("\(title)选项", "\(title) options"))
        }
      }
      Button(action: action) {
        Text(title).font(.system(size: 11.5)).lineLimit(1).fixedSize()
      }
    }
    .buttonStyle(.plain)
    .frame(maxWidth: .infinity)
    .disabled(!isEnabled)
    .opacity(isEnabled ? 1 : 0.35)
  }

  /// A gap next to the stroke keeps it apart from the symbol.
  private var slash: some View {
    ZStack {
      DiagonalLine().stroke(SnapClipDesign.surface(for: colorScheme), lineWidth: 4.5)
      DiagonalLine().stroke(
        SnapClipDesign.recordingRed, style: StrokeStyle(lineWidth: 1.6, lineCap: .round))
    }
    .frame(width: 20, height: 20)
  }
}

private struct DiagonalLine: Shape {
  func path(in rect: CGRect) -> Path {
    Path {
      $0.move(to: CGPoint(x: rect.minX, y: rect.minY))
      $0.addLine(to: CGPoint(x: rect.maxX, y: rect.maxY))
    }
  }
}

/// Drawn here because the menus of the system stay below this overlay.
struct RecordingMenuList: View {
  let rows: [RecordingMenuRow]
  @State private var hovered: Int?
  @Environment(\.colorScheme) private var colorScheme

  var body: some View {
    VStack(alignment: .leading, spacing: 0) {
      ForEach(rows) { row in
        Button(action: row.action) {
          HStack(spacing: 6) {
            Image(systemName: "checkmark")
              .font(.system(size: 10, weight: .bold))
              .opacity(row.isOn ? 1 : 0)
            Text(row.title)
              .font(.system(size: 12.5))
              .lineLimit(1)
            Spacer(minLength: 8)
          }
          .padding(.horizontal, 8)
          .frame(height: 26)
          .frame(minWidth: 150, maxWidth: 280, alignment: .leading)
          .background(
            hovered == row.id && row.isEnabled
              ? SnapClipDesign.accent.opacity(0.18) : .clear,
            in: RoundedRectangle(cornerRadius: 5, style: .continuous)
          )
          .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(!row.isEnabled)
        .onHover { hovered = $0 ? row.id : nil }
        .accessibilityAddTraits(row.isOn ? .isSelected : [])
      }
    }
    .fixedSize()
    .padding(5)
    .background {
      RoundedRectangle(cornerRadius: SnapClipDesign.radiusS, style: .continuous)
        .fill(SnapClipDesign.surfaceRaised(for: colorScheme))
        .shadow(color: .black.opacity(0.3), radius: 6, y: 2)
    }
    .foregroundStyle(SnapClipDesign.textPrimary(for: colorScheme))
  }
}
