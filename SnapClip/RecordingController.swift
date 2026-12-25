import AppKit
import SwiftUI

/// What happens to a recording, for the menu bar.
enum RecordingPhase: Equatable {
  case choosing
  case recording(isPaused: Bool)
  case saving
  case saved(fileName: String)
  case failed(message: String)
  case canceled
}

@MainActor
final class RecordingControlModel: ObservableObject {
  enum State: Equatable {
    case recording
    case saving
    case saved(URL)
    case failed(String)
  }

  @Published var state = State.recording
  @Published var isPaused = false
  @Published var time = RecordingClock.label(0)
  /// Discarding takes a second click soon after the first.
  @Published var asksToDiscard = false
  @Published var warning: String?
  @Published var isHovered = false
}

/// The small bar next to the recorded area. It stays for a moment afterwards
/// to say where the file is.
struct RecordingControlBar: View {
  static let windowSize = CGSize(width: 460, height: 100)

  @ObservedObject var model: RecordingControlModel
  /// The hint is above the bar instead of below.
  let hintIsAbove: Bool
  let onPause: () -> Void
  let onDiscard: () -> Void
  let onStop: () -> Void
  let onShow: () -> Void
  let onClose: () -> Void
  @State private var hoveredHint: String?
  @Environment(\.colorScheme) private var colorScheme

  var body: some View {
    VStack(spacing: 6) {
      if hintIsAbove {
        Spacer(minLength: 0)
        hint
      }
      bar
      if !hintIsAbove {
        hint
        Spacer(minLength: 0)
      }
    }
    .padding(8)
    .frame(width: Self.windowSize.width, height: Self.windowSize.height)
  }

  private var bar: some View {
    HStack(spacing: 4) {
      switch model.state {
      case .recording:
        Circle()
          .strokeBorder(model.isPaused ? .secondary : SnapClipDesign.recordingRed,
            lineWidth: model.isPaused ? 1.5 : 5)
          .frame(width: 10, height: 10)
          .padding(.trailing, 4)
        Text(model.time)
          .font(.system(size: 14, weight: .semibold).monospacedDigit())
          .opacity(model.isPaused ? 0.6 : 1)
          .padding(.trailing, 6)
        button(
          model.isPaused ? tr("继续", "Resume") : tr("暂停", "Pause"),
          symbol: model.isPaused ? "play.fill" : "pause.fill", action: onPause)
        button(
          tr("放弃录屏", "Discard"), symbol: "xmark",
          fill: model.asksToDiscard ? SnapClipDesign.recordingRed : nil, action: onDiscard)
        button(
          tr("结束并保存到桌面", "Stop and save to the desktop"), symbol: "stop.fill",
          fill: SnapClipDesign.recordingRed, action: onStop)
      case .saving:
        Text(tr("正在保存…", "Saving…")).padding(.trailing, 10)
      case .saved:
        Text(tr("已存到桌面，可以直接粘贴", "Saved to the desktop, ready to paste"))
          .padding(.trailing, 6)
        button(tr("在访达中显示", "Show in Finder"), symbol: "folder", action: onShow)
        button(tr("关闭", "Close"), symbol: "xmark", action: onClose)
      case .failed(let message):
        Text(message).lineLimit(2).padding(.trailing, 6)
        button(tr("关闭", "Close"), symbol: "xmark", action: onClose)
      }
    }
    .font(.system(size: 13, weight: .medium))
    .padding(.leading, 14)
    .padding(.trailing, 7)
    .frame(height: 44)
    .background {
      RoundedRectangle(cornerRadius: SnapClipDesign.radiusM, style: .continuous)
        .fill(SnapClipDesign.surface(for: colorScheme))
        .shadow(color: .black.opacity(0.28), radius: 5, y: 1)
    }
    .foregroundStyle(SnapClipDesign.textPrimary(for: colorScheme))
    .onHover { model.isHovered = $0 }
  }

  private var hintText: String? {
    if model.asksToDiscard {
      return tr("再点一次，放弃这段录屏", "Click again to discard the recording")
    }
    return hoveredHint ?? (model.state == .recording ? model.warning : nil)
  }

  @ViewBuilder private var hint: some View {
    if let hintText {
      Text(hintText)
        .font(.system(size: 11, weight: .medium))
        .foregroundStyle(.white)
        .padding(.horizontal, 10)
        .padding(.vertical, 5)
        .background(
          Color(hex: "1E1E1D").opacity(0.94),
          in: RoundedRectangle(cornerRadius: 7, style: .continuous))
    }
  }

  private func button(
    _ title: String, symbol: String, fill: Color? = nil, action: @escaping () -> Void
  ) -> some View {
    Button {
      hoveredHint = nil
      action()
    } label: {
      Image(systemName: symbol)
        .font(.system(size: 13, weight: .semibold))
        .foregroundStyle(fill == nil ? SnapClipDesign.textPrimary(for: colorScheme) : .white)
        .frame(width: 32, height: 30)
        .background(
          fill ?? (hoveredHint == title ? Color.gray.opacity(0.18) : .clear),
          in: RoundedRectangle(cornerRadius: SnapClipDesign.radiusS, style: .continuous)
        )
        .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .onHover { hoveredHint = $0 ? title : nil }
    .accessibilityLabel(title)
  }
}

// MARK: - Windows

/// A red frame just outside the area.
@MainActor
private final class RecordingFrameView: NSView {
  static let width: CGFloat = 3

  override func draw(_ dirtyRect: NSRect) {
    SnapClipDesign.appKitRecordingRed.setStroke()
    let path = NSBezierPath(rect: bounds.insetBy(dx: Self.width / 2, dy: Self.width / 2))
    path.lineWidth = Self.width - 1
    path.stroke()
  }
}

/// Shows where the mouse is pressed. It is recorded with the screen.
@MainActor
private final class ClickMarkView: NSView {
  private static let radius: CGFloat = 20
  private var mark: CALayer?

  override init(frame frameRect: NSRect) {
    super.init(frame: frameRect)
    wantsLayer = true
  }

  required init?(coder: NSCoder) {
    fatalError("init(coder:) is not supported")
  }

  func handle(_ event: NSEvent) {
    guard let window, let layer else { return }
    let mouse = NSEvent.mouseLocation
    let point = CGPoint(x: mouse.x - window.frame.minX, y: mouse.y - window.frame.minY)
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    defer { CATransaction.commit() }
    switch event.type {
    case .leftMouseDown, .rightMouseDown:
      release()
      let mark = CALayer()
      mark.bounds = CGRect(x: 0, y: 0, width: Self.radius * 2, height: Self.radius * 2)
      mark.position = point
      mark.cornerRadius = Self.radius
      mark.backgroundColor = SnapClipDesign.appKitAccent.withAlphaComponent(0.3).cgColor
      mark.borderColor = SnapClipDesign.appKitAccent.withAlphaComponent(0.75).cgColor
      mark.borderWidth = 2
      layer.addSublayer(mark)
      self.mark = mark
    case .leftMouseDragged, .rightMouseDragged:
      mark?.position = point
    default:
      release()
    }
  }

  /// Fades out, long enough that a quick click can be seen.
  private func release() {
    guard let mark else { return }
    self.mark = nil
    let fade = CABasicAnimation(keyPath: "opacity")
    fade.fromValue = 1
    fade.toValue = 0
    fade.duration = 0.35
    mark.opacity = 0
    mark.add(fade, forKey: "fade")
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) { mark.removeFromSuperlayer() }
  }
}

@MainActor
private final class RecordingPanel: NSPanel {
  init(frame: CGRect, content: NSView, ignoresMouse: Bool) {
    super.init(
      contentRect: frame, styleMask: [.borderless, .nonactivatingPanel],
      backing: .buffered, defer: false)
    isOpaque = false
    backgroundColor = .clear
    hasShadow = false
    level = .screenSaver
    collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
    hidesOnDeactivate = false
    isReleasedWhenClosed = false
    ignoresMouseEvents = ignoresMouse
    contentView = content
    setFrame(frame, display: true)
    orderFrontRegardless()
  }

  // The keyboard stays with the app that is being recorded.
  override var canBecomeKey: Bool { false }
}

// MARK: - Controller

/// Runs one recording: the frame around the area, the control bar, the camera
/// picture, the marks for clicks and the engine behind them.
@MainActor
final class RecordingController {
  private let region: LongCaptureRegion
  private let options: RecordingOptions
  private let folder: URL
  private let startedAt = Date()
  private let playsSound: Bool
  private let onPhase: (RecordingPhase) -> Void
  private let model = RecordingControlModel()

  private var camera: CameraBubbleView?
  private var engine: RecordingEngine?
  private var saving: Task<URL, any Error>?
  private var windows: [NSPanel] = []
  private var controlPanel: NSPanel?
  private var clickMonitors: [Any] = []
  private var observers: [any NSObjectProtocol] = []
  private var ticker: Task<Void, Never>?
  private var noticeTask: Task<Void, Never>?
  private var discardTask: Task<Void, Never>?

  init(
    region: LongCaptureRegion,
    options: RecordingOptions,
    camera: CameraBubbleView?,
    folder: URL,
    playsSound: Bool,
    onPhase: @escaping (RecordingPhase) -> Void
  ) {
    self.region = region
    self.options = options
    self.camera = camera
    self.folder = folder
    self.playsSound = playsSound
    self.onPhase = onPhase
  }

  /// Recording or writing the file, as opposed to telling about it.
  var isBusy: Bool { model.state == .recording || model.state == .saving }

  func start() {
    let recorded = presentPanels()
    let engine = RecordingEngine(
      region: region,
      options: options,
      includedWindows: recorded,
      onInterruption: { [weak self] in
        Task { @MainActor [weak self] in self?.finish() }
      },
      onMicrophoneFailure: { [weak self] in
        Task { @MainActor [weak self] in
          self?.model.warning = tr(
            "麦克风用不了，这段录屏没有麦克风的声音",
            "The microphone doesn't work, so its sound isn't recorded")
        }
      }
    )
    self.engine = engine
    onPhase(.recording(isPaused: false))
    observe()
    ticker = Task { [weak self] in
      while !Task.isCancelled {
        try? await Task.sleep(for: .milliseconds(200))
        guard let self, let engine = self.engine else { return }
        let time = RecordingClock.label(engine.elapsed)
        if time != model.time { model.time = time }
      }
    }
    Task { [weak self] in
      do {
        // The frozen picture has to leave the screen first.
        try await Task.sleep(for: .milliseconds(120))
        try await engine.start()
      } catch is CancellationError {
        return
      } catch {
        await engine.discard()
        self?.end(.failed(tr(
          "无法开始录屏：\(error.localizedDescription)",
          "Couldn't start the recording: \(error.localizedDescription)")))
      }
    }
  }

  func togglePause() {
    guard model.state == .recording, let engine else { return }
    model.isPaused.toggle()
    engine.setPaused(model.isPaused)
    onPhase(.recording(isPaused: model.isPaused))
  }

  func finish() {
    guard model.state == .recording, let engine else { return }
    model.state = .saving
    onPhase(.saving)
    closeRecordingWindows()
    let saving = Task.detached { [folder, startedAt] in
      try await engine.finish(in: folder, at: startedAt)
    }
    self.saving = saving
    Task { [weak self] in
      do {
        let file = try await saving.value
        self?.end(.saved(file))
      } catch {
        self?.end(.failed(tr(
          "录屏失败：\(error.localizedDescription)",
          "The recording failed: \(error.localizedDescription)")))
      }
    }
  }

  /// Before the app ends: waits for the file.
  func finishAndWait() {
    finish()
    guard let saving else { return }
    let done = DispatchSemaphore(value: 0)
    Task.detached {
      _ = try? await saving.value
      done.signal()
    }
    _ = done.wait(timeout: .now() + 10)
  }

  /// Closes the message about a finished recording.
  func dismiss() {
    guard !isBusy else { return }
    noticeTask?.cancel()
    controlPanel?.close()
    controlPanel = nil
  }

  private func discard() {
    guard model.state == .recording, let engine else { return }
    guard model.asksToDiscard else {
      model.asksToDiscard = true
      discardTask = Task { [weak self] in
        try? await Task.sleep(for: .seconds(4))
        guard !Task.isCancelled else { return }
        self?.model.asksToDiscard = false
      }
      return
    }
    model.state = .saving
    self.engine = nil
    closeRecordingWindows()
    controlPanel?.close()
    controlPanel = nil
    Task { await engine.discard() }
    onPhase(.canceled)
  }

  private func end(_ state: RecordingControlModel.State) {
    engine = nil
    closeRecordingWindows()
    model.state = state
    switch state {
    case .saved(let file):
      let pasteboard = NSPasteboard.general
      pasteboard.clearContents()
      pasteboard.writeObjects([file as NSURL])
      if playsSound { NSSound(named: "Pop")?.play() }
      onPhase(.saved(fileName: file.lastPathComponent))
    case .failed(let message):
      onPhase(.failed(message: message))
    case .recording, .saving:
      break
    }
    noticeTask = Task { [weak self] in
      var remaining = 8.0
      while remaining > 0 {
        try? await Task.sleep(for: .milliseconds(250))
        guard !Task.isCancelled, let self else { return }
        remaining = model.isHovered ? 8 : remaining - 0.25
      }
      self?.dismiss()
    }
  }

  // MARK: Windows

  /// Returns the windows that belong in the recording.
  private func presentPanels() -> Set<CGWindowID> {
    let area = region.globalRect
    let width = RecordingFrameView.width
    windows.append(
      RecordingPanel(
        frame: area.insetBy(dx: -width, dy: -width), content: RecordingFrameView(),
        ignoresMouse: true))

    var recorded: Set<CGWindowID> = []
    if let camera {
      camera.dragArea = area
      let panel = RecordingPanel(
        frame: RecordingLayout.cameraFrame(in: area), content: camera, ignoresMouse: false)
      windows.append(panel)
      recorded.insert(CGWindowID(panel.windowNumber))
    }
    if options.marksClicks {
      let view = ClickMarkView()
      let panel = RecordingPanel(frame: area, content: view, ignoresMouse: true)
      windows.append(panel)
      recorded.insert(CGWindowID(panel.windowNumber))
      watchClicks(view)
    }

    let visible =
      NSScreen.screens.first { $0.frame == region.displayFrame }?.visibleFrame
      ?? region.displayFrame
    let size = RecordingControlBar.windowSize
    let bar = EditorOverlayLayout.toolbarFrame(
      relativeTo: area, screenBounds: visible, toolbarSize: CGSize(width: size.width, height: 44))
    let isAbove = bar.midY > area.midY
    let frame = CGRect(
      x: bar.midX - size.width / 2,
      y: isAbove ? bar.minY - 8 : bar.maxY + 8 - size.height,
      width: size.width, height: size.height)
    // Below the area the hint goes below the bar, and the other way round.
    controlPanel = RecordingPanel(
      frame: frame,
      content: FirstMouseHostingView(
        rootView: RecordingControlBar(
          model: model, hintIsAbove: isAbove,
          onPause: { [weak self] in self?.togglePause() },
          onDiscard: { [weak self] in self?.discard() },
          onStop: { [weak self] in self?.finish() },
          onShow: { [weak self] in self?.showInFinder() },
          onClose: { [weak self] in self?.dismiss() }
        )),
      ignoresMouse: false)
    return recorded
  }

  private func showInFinder() {
    if case .saved(let file) = model.state {
      NSWorkspace.shared.activateFileViewerSelecting([file])
    }
    dismiss()
  }

  private func watchClicks(_ view: ClickMarkView) {
    let events: NSEvent.EventTypeMask = [
      .leftMouseDown, .rightMouseDown, .leftMouseUp, .rightMouseUp,
      .leftMouseDragged, .rightMouseDragged,
    ]
    let others = NSEvent.addGlobalMonitorForEvents(matching: events) { [weak view] event in
      MainActor.assumeIsolated { view?.handle(event) }
    }
    let own = NSEvent.addLocalMonitorForEvents(matching: events) { [weak view] event in
      MainActor.assumeIsolated { view?.handle(event) }
      return event
    }
    clickMonitors = [others, own].compactMap { $0 }
  }

  private func observe() {
    let center = NotificationCenter.default
    observers = [
      center.addObserver(
        forName: NSApplication.willTerminateNotification, object: nil, queue: .main
      ) { [weak self] _ in
        MainActor.assumeIsolated { self?.finishAndWait() }
      },
      center.addObserver(
        forName: NSApplication.didChangeScreenParametersNotification, object: nil, queue: .main
      ) { [weak self] _ in
        MainActor.assumeIsolated { self?.finish() }
      },
    ]
  }

  private func closeRecordingWindows() {
    ticker?.cancel()
    discardTask?.cancel()
    observers.forEach(NotificationCenter.default.removeObserver)
    observers = []
    clickMonitors.forEach(NSEvent.removeMonitor)
    clickMonitors = []
    camera?.stop()
    camera = nil
    windows.forEach { $0.close() }
    windows = []
  }
}
