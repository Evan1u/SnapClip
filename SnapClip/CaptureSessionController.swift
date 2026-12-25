import AppKit
import Combine
import Foundation
import SwiftUI

@MainActor
private final class CaptureOverlayPanel: NSPanel {
  init(contentRect: NSRect) {
    super.init(
      contentRect: contentRect,
      styleMask: [.borderless],
      backing: .buffered,
      defer: false
    )
    isFloatingPanel = true
    becomesKeyOnlyIfNeeded = false
    hidesOnDeactivate = false
  }

  override var canBecomeKey: Bool { true }
  override var canBecomeMain: Bool { false }
}

enum CaptureFlowResult: Equatable {
  case editorOpened
  case recordingOptionsOpened
  case cancelled
}

@MainActor
protocol InPlaceCapturePresenting: AnyObject {
  var isPresenting: Bool { get }
  var sessionDelegate: EditorSessionDelegate? { get set }
  func begin(mode: CaptureMode, soundEnabled: Bool) async throws -> CaptureFlowResult
  func discardActiveSession()
  /// Ends a running recording and saves it. False if there is none.
  func finishRecording() -> Bool
  func toggleRecordingPause()
  func shutdown()
}

extension InPlaceCapturePresenting {
  func finishRecording() -> Bool { false }
  func toggleRecordingPause() {}
}

/// Owns one new-capture session from frozen snapshot through in-place editing.
@MainActor
final class CaptureSessionController: InPlaceCapturePresenting {
  private enum Phase {
    case idle
    case snapshotting
    case selecting
    case preparingImage
    case editing
    case cropping
    case scrolling
    case recordingSetup
    case recording
    case finished
  }

  private struct EditorPresentation {
    let core: EditorSessionCore
    let hostView: InPlaceEditorOverlayView
    let displayID: CGDirectDisplayID
    var editorRect: CGRect
    let scale: CGFloat
    let capturedAt: Date
    let sourceImage: CaptureImage
    let sourceFrame: CGRect
  }

  private let snapshotter: any DisplaySnapshotting
  private var phase: Phase = .idle
  private var panels: [NSWindow] = []
  private var panelViews: [CaptureOverlayView] = []
  private var editorPresentation: EditorPresentation?
  private var selectionContinuation: CheckedContinuation<CaptureSelectionDecision, Never>?
  private var cropContinuation: CheckedContinuation<CropResizeDecision, Never>?
  private var cropView: CropResizeOverlayView?
  private var cropTask: Task<Void, Never>?
  private var inputMonitor: Any?
  private var frozenScreens: [FrozenDisplaySnapshot] = []
  private var sessionUUID = UUID()
  private var longCapture: LongCaptureController?
  private var previousApplication: NSRunningApplication?
  private var modeBar: CaptureModeBar?
  private var modeObservation: AnyCancellable?
  private var recordingSetup: RecordingSetupView?
  private var recording: RecordingController?
  private var soundEnabled = true

  weak var sessionDelegate: EditorSessionDelegate?

  init(snapshotter: any DisplaySnapshotting = SCKDisplaySnapshotter()) {
    self.snapshotter = snapshotter
  }

  var isPresenting: Bool {
    switch phase {
    case .idle, .finished:
      return false
    case .snapshotting, .selecting, .preparingImage, .editing, .cropping, .scrolling,
      .recordingSetup, .recording:
      return true
    }
  }

  func begin(
    mode: CaptureMode,
    soundEnabled: Bool
  ) async throws -> CaptureFlowResult {
    guard phase == .idle || phase == .finished else {
      throw CaptureGeometryError.platformFailure(0)
    }
    phase = .snapshotting
    sessionUUID = UUID()
    self.soundEnabled = soundEnabled
    // The message about the last recording must not be in the picture.
    recording?.dismiss()
    recording = nil
    let frontmost = NSWorkspace.shared.frontmostApplication
    previousApplication = frontmost?.processIdentifier == getpid() ? nil : frontmost

    let screens: [FrozenDisplaySnapshot]
    do {
      screens = try await snapshotter.captureFrozenScreens()
    } catch {
      teardownPanels()
      phase = .idle
      throw error
    }
    frozenScreens = screens
    guard !screens.isEmpty else {
      phase = .idle
      throw CaptureGeometryError.noDisplays
    }

    try Task.checkCancellation()
    presentSelectionPanels(screens: screens, showsModes: mode == .interactive)
    phase = .selecting

    let decision: CaptureSelectionDecision
    if mode == .mainDisplay,
      let main = screens.first(where: {
        $0.displayID == CGMainDisplayID()
      })
    {
      decision = .region(
        displayID: main.displayID,
        rectInDisplayPoints: CGRect(
          origin: .zero,
          size: main.frameInAppKitPoints.size
        )
      )
    } else {
      decision = await withCheckedContinuation { continuation in
        selectionContinuation = continuation
      }
      selectionContinuation = nil
    }

    do {
      switch decision {
      case .cancelled:
        teardownPanels()
        phase = .idle
        return .cancelled

      case .region(let displayID, let rect):
        guard let display = screens.first(where: { $0.displayID == displayID }) else {
          throw CaptureGeometryError.displayUnavailable(displayID)
        }
        if modeBar?.model.kind == .recording {
          return presentRecordingSetup(display: display, area: rect)
        }
        let result = try await enterEditing(
          display: display,
          displayRect: rect,
          soundEnabled: soundEnabled
        )
        continueInEditor()
        return result

      case .window(let descriptor):
        let fallbackDisplay = screens.first(where: {
          $0.displayID == descriptor.primaryDisplayID
        })
        if modeBar?.model.kind == .recording {
          guard
            let display = fallbackDisplay,
            let rect = fallbackRect(for: descriptor, display: display)
          else {
            throw CaptureGeometryError.windowUnavailable(descriptor.windowID)
          }
          return presentRecordingSetup(display: display, area: rect)
        }
        let result: CaptureFlowResult
        do {
          let image = try await snapshotter.captureWindow(descriptor: descriptor)
          result = try await enterEditing(
            displayImage: image,
            display: fallbackDisplay,
            descriptor: descriptor,
            soundEnabled: soundEnabled
          )
        } catch {
          guard
            let display = fallbackDisplay,
            let rect = fallbackRect(for: descriptor, display: display)
          else {
            throw CaptureGeometryError.windowUnavailable(descriptor.windowID)
          }
          result = try await enterEditing(
            display: display,
            displayRect: rect,
            soundEnabled: soundEnabled
          )
        }
        continueInEditor()
        return result
      }
    } catch {
      teardownPanels()
      frozenScreens = []
      phase = .idle
      throw error
    }
  }

  func discardActiveSession() {
    if let longCapture {
      longCapture.cancel()
      return
    }
    if phase == .recordingSetup {
      cancelRecordingSetup()
      return
    }
    if phase == .recording {
      recording?.finish()
      return
    }
    if let continuation = selectionContinuation {
      self.selectionContinuation = nil
      continuation.resume(returning: .cancelled(.escape))
      return
    }
    if let continuation = cropContinuation {
      self.cropContinuation = nil
      continuation.resume(returning: .cancelled)
      finishEditing()
      return
    }
    editorPresentation?.core.discard()
    finishEditing()
  }

  func shutdown() {
    if phase == .recording {
      recording?.finishAndWait()
    } else {
      discardActiveSession()
    }
  }

  // MARK: Selection panels

  private func presentSelectionPanels(screens: [FrozenDisplaySnapshot], showsModes: Bool) {
    teardownPanels()
    panelViews.removeAll(keepingCapacity: true)

    for screen in screens {
      let frame = screen.frameInAppKitPoints
      let panel = CaptureOverlayPanel(contentRect: frame)
      panel.isOpaque = false
      panel.backgroundColor = .clear
      panel.hasShadow = false
      panel.level = .screenSaver
      panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
      panel.isReleasedWhenClosed = false
      panel.acceptsMouseMovedEvents = true

      let view = CaptureOverlayView(
        frame: NSRect(origin: .zero, size: frame.size),
        displaySnapshot: screen
      )
      view.onDecision = { [weak self] decision in
        self?.finishSelection(decision)
      }
      view.onRequestCancel = { [weak self] reason in
        self?.finishSelection(.cancelled(reason))
      }
      if showsModes {
        view.onMouse = { [weak self, weak view] isDragging in
          guard let self, let view, let modeBar else { return }
          if !isDragging { attachModeBar(to: view, display: view.displaySnapshot) }
          modeBar.isHidden = isDragging
        }
      }

      panel.contentView = view
      panel.setFrame(frame, display: false)
      panelViews.append(view)
      panels.append(panel)
    }

    for panel in panels {
      panel.orderFrontRegardless()
    }
    NSApp.activate(ignoringOtherApps: true)
    installInputMonitor()
    if showsModes {
      modeBar = CaptureModeBar { [weak self] in self?.choose($0) }
    }
    let mouse = NSEvent.mouseLocation
    let anchorIndex = panels.firstIndex { $0.frame.contains(mouse) } ?? panels.indices.first
    if let anchorIndex {
      let panel = panels[anchorIndex]
      panel.makeKeyAndOrderFront(nil)
      panel.makeFirstResponder(panel.contentView)
      panelViews[anchorIndex].trackMouse(
        at: CGPoint(x: mouse.x - panel.frame.minX, y: mouse.y - panel.frame.minY))
    }
  }

  private func finishSelection(_ decision: CaptureSelectionDecision) {
    guard let selectionContinuation else { return }
    self.selectionContinuation = nil
    selectionContinuation.resume(returning: decision)
  }

  private func installInputMonitor() {
    removeInputMonitor()
    inputMonitor = NSEvent.addLocalMonitorForEvents(
      matching: [.keyDown, .rightMouseDown]
    ) {
      [weak self] event in
      guard
        let self,
        let eventWindow = event.window
      else {
        return event
      }

      // The tool style popover is a child window and may hold key focus.
      if event.type == .keyDown, self.phase == .editing,
        self.panels.contains(where: { eventWindow.isSameOrDescendant(of: $0) }),
        self.editorPresentation?.core.handleUndoShortcut(event) == true
      {
        return nil
      }
      if event.type == .keyDown, self.phase == .editing,
        self.panels.contains(where: { $0 === eventWindow }),
        self.editorPresentation?.core.handleToolbarShortcut(event) == true
      {
        return nil
      }
      guard self.panels.contains(where: { $0 === eventWindow }) else {
        return event
      }

      if event.type == .rightMouseDown {
        switch self.phase {
        case .selecting:
          self.finishSelection(.cancelled(.rightClick))
        case .editing:
          self.editorPresentation?.core.handleRightClick()
        case .recordingSetup:
          self.cancelRecordingSetup()
        case .cropping:
          if let continuation = self.cropContinuation {
            self.cropContinuation = nil
            continuation.resume(returning: .cancelled)
          }
          self.editorPresentation?.core.exitCurrentTool()
        default:
          return event
        }
        return nil
      }

      switch self.phase {
      case .selecting:
        switch event.keyCode {
        case 53:
          self.finishSelection(.cancelled(.escape))
          return nil
        default:
          return event
        }
      case .editing:
        guard event.keyCode == 53 else { return event }
        if self.editorPresentation?.core.handleEscape() == true {
          return nil
        }
        return event
      case .recordingSetup:
        switch event.keyCode {
        case 53:
          if self.recordingSetup?.closeMenu() != true { self.cancelRecordingSetup() }
          return nil
        case 36, 76:
          self.startRecording()
          return nil
        default:
          return event
        }
      default:
        return event
      }
    }
  }

  private func removeInputMonitor() {
    if let inputMonitor {
      NSEvent.removeMonitor(inputMonitor)
    }
    inputMonitor = nil
  }

  // MARK: Enter editing

  private func enterEditing(
    display: FrozenDisplaySnapshot,
    displayRect: CGRect,
    soundEnabled: Bool
  ) async throws -> CaptureFlowResult {
    phase = .preparingImage
    let alignedRect = CaptureGeometry.displayRectAlignedToPixels(
      displayRect,
      pointScale: display.image.pointScale
    )
    let image = try await Task.detached(priority: .userInitiated) {
      let cropped = try CaptureGeometry.croppedCGImage(
        display.image,
        displayRect: alignedRect
      )
      return try CaptureImage(
        cgImage: cropped,
        pointScale: display.image.pointScale
      )
    }.value
    return try await mountEditor(
      display: display,
      image: image,
      editorRect: alignedRect,
      cropSourceImage: display.image,
      cropSourceFrame: CGRect(
        origin: .zero,
        size: display.image.sizeInPoints
      ),
      soundEnabled: soundEnabled
    )
  }

  private func enterEditing(
    displayImage: CaptureImage,
    display: FrozenDisplaySnapshot?,
    descriptor: CaptureWindowDescriptor,
    soundEnabled: Bool
  ) async throws -> CaptureFlowResult {
    phase = .preparingImage
    guard let display else {
      teardownPanels()
      phase = .idle
      throw CaptureGeometryError.displayUnavailable(descriptor.primaryDisplayID)
    }
    let editorRect = CaptureGeometry.localRect(
      fromGlobalRect: descriptor.frameInAppKitPoints,
      screenFrame: display.frameInAppKitPoints
    )
    guard editorRect.width > 0, editorRect.height > 0 else {
      teardownPanels()
      phase = .idle
      throw CaptureGeometryError.invalidGeometry
    }
    let imagePointSize = displayImage.sizeInPoints
    guard
      abs(editorRect.width - imagePointSize.width) <= 2,
      abs(editorRect.height - imagePointSize.height) <= 2
    else {
      throw CaptureGeometryError.invalidGeometry
    }
    return try await mountEditor(
      display: display,
      image: displayImage,
      editorRect: editorRect,
      cropSourceImage: displayImage,
      cropSourceFrame: editorRect,
      soundEnabled: soundEnabled
    )
  }

  private func mountEditor(
    display: FrozenDisplaySnapshot,
    image: CaptureImage,
    editorRect: CGRect,
    cropSourceImage: CaptureImage,
    cropSourceFrame: CGRect,
    soundEnabled: Bool
  ) async throws -> CaptureFlowResult {
    let capturedAt = Date()
    let data: Data
    do {
      data = try await Task.detached(priority: .userInitiated) {
        try image.pngData()
      }.value
    } catch {
      teardownPanels()
      phase = .idle
      throw error
    }

    guard let panel = panel(of: display.displayID) else {
      teardownPanels()
      phase = .idle
      throw CaptureGeometryError.displayUnavailable(display.displayID)
    }
    for view in panelViews {
      view.pauseInteraction()
    }

    let canvas = EditorCanvasView(
      frame: editorRect,
      sourcePixelSize: CGSize(
        width: image.cgImage.width,
        height: image.cgImage.height
      ),
      styleStore: EditorToolStyleStore()
    )
    let core = EditorSessionCore(canvas: canvas)
    core.sessionDelegate = sessionDelegate
    core.forcesPanelOnTop = true
    core.onCropStart = { [weak self] in
      self?.startCropResize() ?? false
    }
    core.onLongCaptureStart = { [weak self] in
      self?.startLongCapture()
    }
    core.pinFrameProvider = { [weak self] in
      let rect = self?.editorPresentation?.editorRect ?? editorRect
      return rect.offsetBy(
        dx: display.frameInAppKitPoints.minX,
        dy: display.frameInAppKitPoints.minY
      )
    }

    let host: InPlaceEditorOverlayView
    do {
      let toolbar = EditorToolbarView(
        viewModel: core.toolbarModel,
        onSelectTool: { [weak core] tool in
          core?.handleToolSelection(tool)
        },
        onUndo: { [weak core] in
          core?.canvas.undo()
        },
        onLongCapture: { [weak core] in
          core?.startLongCapture()
        },
        onPin: { [weak core] in
          core?.pin()
        },
        onSaveToDesktop: { [weak core] in
          core?.saveToDesktop()
        },
        onCancel: { [weak core] in
          core?.cancelSession()
        },
        onConfirm: { [weak core] in
          core?.confirm()
        },
        onStyleAction: { [weak core] action in
          core?.handleStyleAction(action)
        },
        onPresentColorPanel: { [weak core] initialColor, preview, completion, cancel in
          core?.presentColorPanel(
            initialColor: initialColor,
            onColor: completion,
            onPreview: preview,
            onCancel: cancel
          )
        }
      )
      let toolbarHost = NSHostingView(rootView: toolbar)
      host = InPlaceEditorOverlayView(
        displaySnapshot: display,
        selectionRectInDisplayPoints: editorRect,
        canvas: canvas,
        toolbarHost: toolbarHost
      )
    }

    core.onRequestClose = { [weak self] in
      self?.finishEditing()
    }
    core.statusHandler = { [weak host] message, isError in
      host?.showStatus(message, isError: isError)
    }
    editorPresentation = EditorPresentation(
      core: core,
      hostView: host,
      displayID: display.displayID,
      editorRect: editorRect,
      scale: image.pointScale,
      capturedAt: capturedAt,
      sourceImage: cropSourceImage,
      sourceFrame: cropSourceFrame
    )

    panel.contentView = host
    panel.setFrame(display.frameInAppKitPoints, display: false)
    panel.orderFrontRegardless()
    panel.makeKeyAndOrderFront(nil)
    panel.makeFirstResponder(canvas)

    do {
      try core.begin(
        pngData: data,
        pixelSize: CGSize(
          width: image.cgImage.width,
          height: image.cgImage.height
        ),
        capturedAt: capturedAt,
        target: .newCapture(capturedAt: capturedAt),
        sourceRevision: 0,
        pointsToImageScale: image.pointScale
      )
    } catch {
      finishEditing()
      throw error
    }
    phase = .editing
    observeModes(core: core, host: host, display: display)
    if soundEnabled {
      playCaptureSound()
    }
    return .editorOpened
  }

  private func playCaptureSound() {
    if let sound = NSSound(named: NSSound.Name("Pop")) {
      sound.play()
    } else {
      NSSound.beep()
    }
  }

  private func fallbackRect(
    for descriptor: CaptureWindowDescriptor,
    display: FrozenDisplaySnapshot
  ) -> CGRect? {
    let rect = CaptureGeometry.localRect(
      fromGlobalRect: descriptor.frameInAppKitPoints,
      screenFrame: display.frameInAppKitPoints
    )
    return CaptureSelectionMath.validSelectionRect(
      start: CGPoint(x: rect.minX, y: rect.minY),
      end: CGPoint(x: rect.maxX, y: rect.maxY),
      bounds: CGRect(origin: .zero, size: display.frameInAppKitPoints.size)
    )
  }

  // MARK: In-place crop adjustment

  @discardableResult
  private func startCropResize() -> Bool {
    guard cropTask == nil, let editorPresentation else { return false }
    guard
      let panel = panels.first(where: { $0.contentView === editorPresentation.hostView })
    else {
      return false
    }

    let view = CropResizeOverlayView(
      sourceImage: editorPresentation.sourceImage,
      sourceFrame: editorPresentation.sourceFrame,
      currentRect: editorPresentation.editorRect,
      frame: NSRect(origin: .zero, size: panel.frame.size)
    )
    view.onDecision = { [weak self] decision in
      guard let self, let continuation = self.cropContinuation else { return }
      self.cropContinuation = nil
      continuation.resume(returning: decision)
    }

    phase = .cropping
    cropView = view
    panel.contentView = view
    panel.makeKeyAndOrderFront(nil)
    panel.makeFirstResponder(view)

    cropTask = Task { @MainActor [weak self] in
      let decision = await withCheckedContinuation { continuation in
        self?.cropContinuation = continuation
      }
      guard let self, cropTask != nil else { return }
      cropTask = nil
      handleCropDecision(decision)
    }
    return true
  }

  private func handleCropDecision(_ decision: CropResizeDecision) {
    guard let editorPresentation else {
      cropView = nil
      phase = .idle
      return
    }
    guard
      let panel = panels.first(where: { $0.contentView === cropView })
    else {
      cropView = nil
      return
    }

    cropView = nil
    panel.contentView = editorPresentation.hostView
    panel.makeKeyAndOrderFront(nil)
    panel.makeFirstResponder(editorPresentation.core.canvas)
    phase = .editing

    if case .applied(let rect) = decision {
      applyCropResult(rect)
    }
  }

  private func applyCropResult(_ rect: CGRect) {
    guard let editorPresentation else { return }
    let alignedRect = CaptureGeometry.displayRectAlignedToPixels(
      rect,
      pointScale: editorPresentation.scale
    )
    let sourceFrame = editorPresentation.sourceFrame
    let oldLocalRect = editorPresentation.editorRect.offsetBy(
      dx: -sourceFrame.minX,
      dy: -sourceFrame.minY
    )
    let newLocalRect = alignedRect.offsetBy(
      dx: -sourceFrame.minX,
      dy: -sourceFrame.minY
    )
    guard
      let oldPixel = try? CaptureGeometry.pixelCropRect(
        forDisplayRect: oldLocalRect,
        in: editorPresentation.sourceImage
      ),
      let newPixel = try? CaptureGeometry.pixelCropRect(
        forDisplayRect: newLocalRect,
        in: editorPresentation.sourceImage
      )
    else {
      editorPresentation.core.statusHandler?(tr(
        "裁剪区域无效，请重试",
        "Invalid crop area. Try again."), true)
      return
    }

    let offset = CGSize(
      width: oldPixel.minX - newPixel.minX,
      height: oldPixel.minY - newPixel.minY
    )
    let annotations = editorPresentation.core.canvas
      .snapshotInteractionState().annotations
    let transformed = CropAnnotationMath.offsetAnnotations(annotations, offset: offset)

    do {
      let cropped = try CaptureGeometry.croppedCGImage(
        editorPresentation.sourceImage,
        displayRect: newLocalRect
      )
      let image = try CaptureImage(
        cgImage: cropped,
        pointScale: editorPresentation.scale
      )
      let data = try image.pngData()
      try editorPresentation.core.replaceSource(
        pngData: data,
        pixelSize: CGSize(width: cropped.width, height: cropped.height),
        pointsToImageScale: editorPresentation.scale,
        annotations: transformed
      )
      editorPresentation.hostView.updateSelectionRect(alignedRect)
      self.editorPresentation?.editorRect = alignedRect
    } catch {
      editorPresentation.core.statusHandler?(
        tr("裁剪失败：\(error.localizedDescription)", "Crop failed: \(error.localizedDescription)"),
        true
      )
    }
  }

  // MARK: Long capture

  /// Swaps the frozen editor for a live view of the same region.
  private func startLongCapture() {
    guard
      phase == .editing,
      let presentation = editorPresentation,
      let display = frozenScreens.first(where: { $0.displayID == presentation.displayID })
    else {
      return
    }
    let region = LongCaptureRegion(
      displayID: display.displayID,
      displayFrame: display.frameInAppKitPoints,
      rect: presentation.editorRect,
      pointScale: display.image.pointScale
    )
    // Not a cancellation: the session goes on without the editor.
    presentation.core.shutdown()
    finishEditing()
    phase = .scrolling

    let capturedAt = Date()
    let controller = LongCaptureController(
      region: region,
      deliver: { [weak self] data, destination in
        guard let delegate = self?.sessionDelegate else {
          return .rejected(message: tr("无法提交截图。", "Couldn't finish the screenshot."))
        }
        switch destination {
        case .editor:
          return delegate.editorDidRequestWindow(pngData: data, capturedAt: capturedAt)
        case .clipboard:
          return delegate.editorDidRequestCommit(
            EditorOutput(
              target: .newCapture(capturedAt: capturedAt),
              pngData: data,
              contentChanged: true,
              ocrCache: .clear
            )
          )
        }
      },
      onClose: { [weak self] isFinished in
        guard let self else { return }
        longCapture = nil
        phase = .idle
        if !isFinished {
          sessionDelegate?.editorDidCancelSession()
        }
      }
    )
    longCapture = controller
    // Give the page its focus back so it scrolls and looks as usual.
    if let previousApplication {
      NSApp.yieldActivation(to: previousApplication)
      previousApplication.activate()
    }
    controller.start()
  }

  // MARK: Kinds of captures

  private func attachModeBar(to view: NSView, display: FrozenDisplaySnapshot) {
    guard let modeBar, modeBar.superview !== view else { return }
    let screen = NSScreen.screens.first { $0.frame == display.frameInAppKitPoints }
    let menuBar = screen.map { $0.frame.maxY - $0.visibleFrame.maxY } ?? 0
    modeBar.attach(to: view, topInset: max(menuBar, screen?.safeAreaInsets.top ?? 0))
  }

  /// A click on the bar. An area that is already chosen stays.
  private func choose(_ kind: CaptureKind) {
    guard let modeBar, modeBar.model.kind != kind else { return }
    switch phase {
    case .selecting:
      modeBar.model.kind = kind
    case .editing:
      if kind == .recording {
        switchToRecording()
      } else {
        modeBar.model.kind = kind
        continueInEditor()
      }
    case .recordingSetup:
      modeBar.model.kind = kind
      leaveRecordingSetup()
    default:
      break
    }
  }

  /// Does in the editor what the bar says.
  private func continueInEditor() {
    guard phase == .editing, let core = editorPresentation?.core, let modeBar else { return }
    switch modeBar.model.kind {
    case .screenshot:
      if core.canvas.snapshotInteractionState().activeTool != .selection {
        core.handleToolSelection(.selection)
      }
    case .long: core.startLongCapture()
    case .text: core.handleToolSelection(.ocr)
    case .recording: break
    }
  }

  /// The bar goes away once there is work that another kind of capture would
  /// lose, or when the toolbar needs its place.
  private func observeModes(
    core: EditorSessionCore, host: InPlaceEditorOverlayView, display: FrozenDisplaySnapshot
  ) {
    guard let modeBar else { return }
    attachModeBar(to: host, display: display)
    host.layoutSubtreeIfNeeded()
    // The kind chosen before still has to be carried out.
    modeObservation = core.toolbarModel.$model.dropFirst().sink {
      [weak modeBar, weak host] model in
      guard let modeBar, let host else { return }
      modeBar.isHidden =
        !model.canLongCapture || host.toolbarHost.frame.intersects(modeBar.frame)
      modeBar.model.kind = model.tool == .ocr ? .text : .screenshot
    }
    modeBar.isHidden = host.toolbarHost.frame.intersects(modeBar.frame)
  }

  // MARK: Recording

  private func presentRecordingSetup(
    display: FrozenDisplaySnapshot, area: CGRect
  ) -> CaptureFlowResult {
    for view in panelViews { view.pauseInteraction() }
    guard let panel = panel(of: display.displayID) else {
      teardownPanels()
      phase = .idle
      return .cancelled
    }
    modeObservation = nil
    let view = RecordingSetupView(
      displaySnapshot: display, area: area, options: .load())
    view.onStart = { [weak self] in self?.startRecording() }
    view.onCancel = { [weak self] in self?.cancelRecordingSetup() }
    view.onSystemPrompt = { [weak self] isShown in
      guard let self else { return }
      for panel in panels { panel.level = isShown ? .normal : .screenSaver }
      if !isShown {
        NSApp.activate(ignoringOtherApps: true)
        panel.makeKeyAndOrderFront(nil)
      }
    }
    recordingSetup = view
    panel.contentView = view
    panel.makeKeyAndOrderFront(nil)
    panel.makeFirstResponder(view)
    attachModeBar(to: view, display: display)
    modeBar?.isHidden = false
    modeBar?.model.kind = .recording
    phase = .recordingSetup
    sessionDelegate?.recordingDidChange(.choosing)
    return .recordingOptionsOpened
  }

  /// From the editor, before anything has been drawn.
  private func switchToRecording() {
    guard
      let presentation = editorPresentation,
      presentation.core.canvas.snapshotInteractionState().annotations.isEmpty,
      let display = frozenScreens.first(where: { $0.displayID == presentation.displayID })
    else {
      return
    }
    // Not a cancellation: the session goes on without the editor.
    presentation.core.shutdown()
    editorPresentation = nil
    _ = presentRecordingSetup(display: display, area: presentation.editorRect)
  }

  /// Back to a screenshot of the same area.
  private func leaveRecordingSetup() {
    guard let setup = recordingSetup else { return }
    setup.model.options.save()
    setup.tearDown()
    recordingSetup = nil
    phase = .preparingImage
    Task { [weak self] in
      guard let self else { return }
      do {
        _ = try await enterEditing(
          display: setup.displaySnapshot, displayRect: setup.area, soundEnabled: false)
        continueInEditor()
      } catch {
        finishEditing()
        sessionDelegate?.recordingDidChange(
          .failed(message: error.localizedDescription))
      }
    }
  }

  private func cancelRecordingSetup() {
    guard phase == .recordingSetup else { return }
    recordingSetup?.model.options.save()
    finishEditing()
    sessionDelegate?.recordingDidChange(.canceled)
  }

  private func startRecording() {
    guard phase == .recordingSetup, let setup = recordingSetup else { return }
    let options = setup.model.options
    options.save()
    let display = setup.displaySnapshot
    let region = LongCaptureRegion(
      displayID: display.displayID,
      displayFrame: display.frameInAppKitPoints,
      rect: CaptureGeometry.displayRectAlignedToPixels(
        setup.area, pointScale: display.image.pointScale),
      pointScale: display.image.pointScale
    )
    guard
      let desktop = FileManager.default.urls(for: .desktopDirectory, in: .userDomainMask).first
    else {
      setup.model.error = DesktopExportError.desktopUnavailable.localizedDescription
      return
    }
    let camera = setup.takeCamera()
    finishEditing()
    phase = .recording
    let recording = RecordingController(
      region: region, options: options, camera: camera, folder: desktop,
      playsSound: soundEnabled,
      onPhase: { [weak self] phase in
        guard let self else { return }
        switch phase {
        case .saved, .failed, .canceled: self.phase = .idle
        case .choosing, .recording, .saving: break
        }
        sessionDelegate?.recordingDidChange(phase)
      }
    )
    self.recording = recording
    // The recorded app gets its focus back.
    if let previousApplication {
      NSApp.yieldActivation(to: previousApplication)
      previousApplication.activate()
    }
    recording.start()
  }

  func finishRecording() -> Bool {
    guard phase == .recording, let recording else { return false }
    recording.finish()
    return true
  }

  func toggleRecordingPause() {
    recording?.togglePause()
  }

  // MARK: Teardown

  private func finishEditing() {
    cropTask?.cancel()
    cropTask = nil
    cropContinuation = nil
    cropView = nil
    editorPresentation = nil
    teardownPanels()
    frozenScreens = []
    phase = .idle
  }

  private func panel(of displayID: CGDirectDisplayID) -> NSWindow? {
    guard
      let index = panelViews.firstIndex(where: { $0.displaySnapshot.displayID == displayID }),
      panels.indices.contains(index)
    else {
      return nil
    }
    return panels[index]
  }

  private func teardownPanels() {
    removeInputMonitor()
    modeObservation = nil
    modeBar?.removeFromSuperview()
    modeBar = nil
    recordingSetup?.tearDown()
    recordingSetup = nil
    for panel in panels {
      panel.delegate = nil
      panel.orderOut(nil)
      panel.close()
    }
    panels.removeAll()
    panelViews.removeAll()
    NSCursor.arrow.set()
  }
}
