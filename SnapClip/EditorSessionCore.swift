import AppKit
import Combine
import Foundation

enum EditorPresentationError: LocalizedError, Equatable {
  case invalidImage
  case windowUnavailable

  var errorDescription: String? {
    switch self {
    case .invalidImage:
      return tr("无法读取这张截图。", "Couldn't read this screenshot.")
    case .windowUnavailable:
      return tr("无法创建编辑窗口。", "Couldn't create the editor window.")
    }
  }
}

enum EditorCommitResult: Equatable {
  case accepted
  case rejected(message: String)
}

@MainActor
protocol EditorSessionDelegate: AnyObject {
  func editorDidBeginSession()
  func editorDidCancelSession()
  func editorDidRequestCommit(_ output: EditorOutput) -> EditorCommitResult
  /// Keeps the image and floats it on screen without touching the clipboard.
  /// `frame` is in AppKit screen points, nil when it has no place on screen.
  func editorDidRequestPin(_ output: EditorOutput, frame: CGRect?) -> EditorCommitResult
  /// Keeps the image and opens it in the editor window, clipboard untouched.
  func editorDidRequestWindow(pngData: Data, capturedAt: Date) -> EditorCommitResult
  func recordingDidChange(_ phase: RecordingPhase)
}

extension EditorSessionDelegate {
  func recordingDidChange(_ phase: RecordingPhase) {}
}

@MainActor
private struct EditorActiveSession {
  let id: UUID
  /// A new capture is shown at once, while its PNG is still being written.
  let png: Task<Data, any Error>
  let pixelSize: CGSize
  let capturedAt: Date
  let target: EditorTarget
  let sourceRevision: UInt64
}

/// Shared editing session engine used by both the history editor window and
/// the new in-place overlay. It owns all model/undo/OCR/render state and never
/// creates windows itself.
@MainActor
final class EditorSessionCore {
  typealias StatusHandler = @MainActor (_ message: String, _ isError: Bool) -> Void

  private let renderer: any ScreenshotRendering
  private let desktopExporter: any DesktopExportServing
  private let qrCodeService: any QRCodeRecognizing
  private let tableService: any TableRecognizing
  private let passageReader: any TextPassageReading
  private let clipboardService: any ClipboardServing
  private let externalURLOpener: any ExternalURLOpening
  private let styleStore: EditorToolStyleStore
  private let colorPanelCoordinator = ColorPanelCoordinator()
  private let qrPopoverController = QRCodeActionPopoverController()
  private let ocrGate = OCRExecutionGate(ocrService: VisionOCRService())
  private var isOCRWorking = false
  private var isQRCodeWorking = false
  private var qrRequestGeneration: UInt64 = 0
  private let recognitionPanel = RecognitionPanelController()
  private var session: EditorActiveSession? {
    didSet {
      if session == nil { recognitionPanel.close() }
    }
  }
  private var renderTask: Task<Void, Never>?
  private var ocrTask: Task<Void, Never>?
  private var qrTask: Task<Void, Never>?
  private var tableTask: Task<Void, Never>?
  /// The state of the picture that the table was read from.
  private var tableRevision: UInt64 = 0
  private var translationTask: Task<Void, Never>?
  /// The state of the picture that was translated.
  private var translationRevision: UInt64 = 0

  let canvas: EditorCanvasView
  let toolbarModel = EditorToolbarViewModel(
    model: EditorToolbarModel(
      tool: .selection,
      canUndo: false,
      isFrozen: false,
      isSaving: false,
      hasCropDraft: false
    )
  )

  weak var sessionDelegate: EditorSessionDelegate?
  var onRequestClose: (() -> Void)?
  var statusHandler: StatusHandler?
  /// Overlay hosts set this so NSColorPanel stays above `.screenSaver`.
  var forcesPanelOnTop = false
  /// When set and non-nil, the overlay host takes over crop interactions.
  var onCropStart: (() -> Bool)?
  /// Set by hosts whose image still matches a live region of the screen.
  var onLongCaptureStart: (() -> Void)?
  /// Where the edited image sits on screen, for pinning it in place.
  var pinFrameProvider: (() -> CGRect)?
  /// The toolbar on screen, which the recognition panel must not cover.
  var toolbarFrameProvider: (() -> CGRect)?

  init(
    canvas: EditorCanvasView,
    renderer: any ScreenshotRendering = ScreenshotRenderer(),
    desktopExporter: any DesktopExportServing = DesktopExportService(),
    qrCodeService: any QRCodeRecognizing = VisionQRCodeService(),
    tableService: any TableRecognizing = VisionTableService(),
    passageReader: any TextPassageReading = VisionOCRService(),
    clipboardService: any ClipboardServing = SystemClipboardService(),
    externalURLOpener: any ExternalURLOpening = SystemExternalURLOpener()
  ) {
    self.canvas = canvas
    self.styleStore = canvas.styleStore
    self.renderer = renderer
    self.desktopExporter = desktopExporter
    self.qrCodeService = qrCodeService
    self.tableService = tableService
    self.passageReader = passageReader
    self.clipboardService = clipboardService
    self.externalURLOpener = externalURLOpener
    canvas.onStateChanged = { [weak self] in
      self?.updateToolbar()
    }
    canvas.onCanvasInteraction = { [weak self] in
      guard let self else { return }
      toolbarModel.styleMenuPresentedTool = nil
      updateToolbar()
    }
    canvas.onCanvasDoubleClick = { [weak self] in
      self?.handleCanvasDoubleClick()
    }
    canvas.onHighlightCreated = { [weak self] in
      // The slider belongs right after drawing, when the effect is visible.
      self?.toolbarModel.styleMenuPresentedTool = .selection
    }
    canvas.onQRCodeSelected = { [weak self] result, anchorRect in
      self?.presentQRCodeActions(for: result, anchorRect: anchorRect)
    }
    canvas.onQRCodeBackgroundClick = { [weak self] in
      self?.dismissQRCodePopover()
    }
    canvas.onQRCodeExitRequest = { [weak self] in
      self?.handleRightClick()
    }
    qrPopoverController.onCopy = { [weak self] kind in
      self?.handleQRCodeCopy(kind)
    }
    qrPopoverController.onOpen = { [weak self] kind in
      self?.handleQRCodeOpen(kind)
    }
    qrPopoverController.onDismiss = { [weak canvas] in
      canvas?.clearQRCodeSelection()
    }
  }

  var isPresenting: Bool {
    session != nil
  }

  // MARK: Session lifecycle

  /// Opens a capture that exists only as a bitmap so far.
  func begin(image: CaptureImage, capturedAt: Date, target: EditorTarget) throws {
    try begin(
      image: pixelSizedImage(from: NSBitmapImageRep(cgImage: image.cgImage)),
      png: Self.encode(image),
      pixelSize: CGSize(width: image.cgImage.width, height: image.cgImage.height),
      capturedAt: capturedAt,
      target: target,
      sourceRevision: 0,
      pointsToImageScale: image.pointScale
    )
  }

  func begin(
    pngData: Data,
    pixelSize: CGSize,
    capturedAt: Date,
    target: EditorTarget,
    sourceRevision: UInt64,
    pointsToImageScale: CGFloat
  ) throws {
    try begin(
      image: NSBitmapImageRep(data: pngData).map(pixelSizedImage),
      png: Task { pngData },
      pixelSize: pixelSize,
      capturedAt: capturedAt,
      target: target,
      sourceRevision: sourceRevision,
      pointsToImageScale: pointsToImageScale
    )
  }

  private func begin(
    image: NSImage?,
    png: Task<Data, any Error>,
    pixelSize: CGSize,
    capturedAt: Date,
    target: EditorTarget,
    sourceRevision: UInt64,
    pointsToImageScale: CGFloat
  ) throws {
    discard()

    guard
      pixelSize.width > 0,
      pixelSize.height > 0,
      pixelSize.width.isFinite,
      pixelSize.height.isFinite
    else {
      throw EditorPresentationError.invalidImage
    }
    guard let image else {
      throw EditorPresentationError.invalidImage
    }

    session = EditorActiveSession(
      id: UUID(),
      png: png,
      pixelSize: pixelSize,
      capturedAt: capturedAt,
      target: target,
      sourceRevision: sourceRevision
    )
    canvas.setImage(image)
    canvas.setInteractionState(
      EditorInteractionState(
        sourcePixelSize: pixelSize,
        pointsToImageScale: pointsToImageScale
      )
    )
    clearStatus()
    sessionDelegate?.editorDidBeginSession()
    updateToolbar()
  }

  func discard() {
    invalidateTable()
    invalidateTranslation()
    invalidateQRCodeRequest()
    renderTask?.cancel()
    renderTask = nil
    ocrTask?.cancel()
    ocrTask = nil
    canvas.discardCropIfNeeded()
    session = nil
    sessionDelegate?.editorDidCancelSession()
    updateToolbar()
  }

  func shutdown() {
    colorPanelCoordinator.closeIfNeeded()
    invalidateQRCodeRequest()
    invalidateTable()
    invalidateTranslation()
    renderTask?.cancel()
    renderTask = nil
    ocrTask?.cancel()
    ocrTask = nil
    session = nil
  }

  @discardableResult
  func handleEscape() -> Bool {
    guard session != nil else { return false }
    if colorPanelCoordinator.isPresenting {
      colorPanelCoordinator.cancelColorTransaction()
      return true
    }
    if canvas.isInlineTextEditing {
      canvas.cancelInlineText()
      return true
    }
    if canvas.snapshotInteractionState().isCropModeActive {
      canvas.undo()
      return true
    }
    if canvas.snapshotInteractionState().activeTool == .qrCode {
      if qrPopoverController.isShown {
        dismissQRCodePopover()
      } else {
        exitCurrentTool()
      }
      return true
    }
    cancelSession()
    return true
  }

  /// Returns true when the key event was an undo/redo shortcut and is consumed.
  func handleUndoShortcut(_ event: NSEvent) -> Bool {
    guard session != nil, let shortcut = EditorUndoShortcut(event: event) else {
      return false
    }
    guard renderTask == nil, !toolbarModel.model.isFrozen else { return true }
    return canvas.performUndoShortcut(shortcut)
  }

  /// Single-letter shortcuts for the toolbar: L long capture, N number, P pin.
  func handleToolbarShortcut(_ event: NSEvent) -> Bool {
    guard
      session != nil,
      !canvas.isInlineTextEditing,
      event.modifierFlags.intersection([.command, .shift, .option, .control]).isEmpty
    else {
      return false
    }
    if canvas.handleStepNumberKey(event) { return true }
    switch event.charactersIgnoringModifiers?.lowercased() {
    case "l" where onLongCaptureStart != nil && EditorFeature.longCapture.isVisible:
      startLongCapture()
    case "n"
    where renderTask == nil && !toolbarModel.model.isFrozen && EditorFeature.step.isVisible:
      handleToolSelection(.step)
    case "p" where EditorFeature.pin.isVisible:
      pin()
    default:
      return false
    }
    return true
  }

  // MARK: Toolbar state

  func handleRightClick() {
    guard session != nil else { return }
    let state = canvas.snapshotInteractionState()
    if state.activeTool == .qrCode, qrPopoverController.isShown {
      dismissQRCodePopover()
      return
    }
    if state.activeTool != .selection || canvas.isInlineTextEditing
      || state.isCropModeActive || colorPanelCoordinator.isPresenting
      || state.selectedObjectID != nil || state.creationDraft != nil
    {
      exitCurrentTool()
    } else {
      cancelSession()
    }
  }

  func exitCurrentTool() {
    invalidateQRCodeRequest()
    colorPanelCoordinator.cancelColorTransaction()
    canvas.cancelInlineText()
    canvas.discardCropIfNeeded()
    canvas.exitToolInteraction()
    toolbarModel.styleMenuPresentedTool = nil
    NSCursor.arrow.set()
    updateToolbar()
  }

  func updateToolbar() {
    let state = canvas.snapshotInteractionState()
    if state.activeTool != .ocr || state.contentRevision != tableRevision {
      invalidateTable()
    }
    let showsPanel = state.activeTool == .ocr || state.activeTool == .translate
    if !showsPanel || state.contentRevision != translationRevision {
      invalidateTranslation()
    }
    if !showsPanel {
      recognitionPanel.close()
    }
    var selectedIsText = false
    var selectedIsHighlight = false
    var highlight = styleStore.highlightDefaults
    switch state.selectedObjectID.flatMap(state.annotation(withID:)) {
    case .text:
      selectedIsText = true
    case .highlight(let value):
      selectedIsHighlight = true
      highlight.shape = value.style.shape
    default:
      break
    }
    if let existing = state.highlights.last {
      highlight.opacity = existing.style.opacity
    }
    toolbarModel.model = EditorToolbarModel(
      tool: state.activeTool,
      canUndo: state.canUndo,
      isFrozen: renderTask != nil,
      isSaving: false,
      hasCropDraft: state.isCropModeActive,
      showsLongCapture: onLongCaptureStart != nil,
      canLongCapture: state.annotations.isEmpty && !canvas.isInlineTextEditing,
      strokeWidth: styleStore.strokeDefaults.nominalLineWidth,
      strokeColor: styleStore.strokeDefaults.color,
      mosaicWidth: styleStore.mosaicDefaults.nominalBrushWidth,
      mosaicMode: styleStore.mosaicDefaults.mode,
      textFontDesign: styleStore.textDefaults.fontDesign,
      textFontSize: styleStore.textDefaults.nominalFontSize,
      textRotation: styleStore.textDefaults.rotationDegrees,
      textColor: styleStore.textDefaults.color,
      isOCRWorking: isOCRWorking,
      isQRCodeWorking: isQRCodeWorking,
      selectionIsText: selectedIsText,
      highlightShape: highlight.shape,
      highlightOpacity: highlight.opacity,
      selectionIsHighlight: selectedIsHighlight,
      hiddenFeatures: EditorFeature.hidden
    )
  }

  func handleStyleAction(_ action: EditorStyleMenuAction) {
    switch action {
    case .strokeWidth(let width):
      styleStore.setStrokeNominalWidth(width)
      canvas.updateSelectedShapeStroke(nominalLineWidth: width)
    case .strokeColor(let color):
      styleStore.setStrokeColor(color)
      canvas.updateSelectedShapeStroke(color: color)
    case .mosaicWidth(let width):
      styleStore.setMosaicNominalBrushWidth(width)
      canvas.refreshMosaicCursor()
    case .mosaicMode(let mode):
      styleStore.setMosaicMode(mode)
      canvas.refreshMosaicCursor()
    case .highlightShape(let shape):
      styleStore.setHighlightShape(shape)
      canvas.updateSelectedHighlightShape(shape)
    case .highlightOpacity(let opacity):
      styleStore.setHighlightOpacity(opacity)
      canvas.previewHighlightOpacity(opacity)
    case .endHighlightOpacityChange:
      canvas.commitHighlightOpacity()
    case .textFont(let design):
      styleStore.setTextFontDesign(design)
      canvas.updateSelectedTextStyle(
        fontDesign: design,
        fontSize: styleStore.textDefaults.nominalFontSize,
        rotationDegrees: styleStore.textDefaults.rotationDegrees,
        color: styleStore.textDefaults.color
      )
    case .textFontSize(let size):
      styleStore.setTextNominalFontSize(size)
      canvas.updateSelectedTextStyle(
        fontDesign: styleStore.textDefaults.fontDesign,
        fontSize: size,
        rotationDegrees: styleStore.textDefaults.rotationDegrees,
        color: styleStore.textDefaults.color
      )
    case .textRotation(let degrees):
      let normalized = EditorGeometry.normalizedAngle(degrees)
      styleStore.setTextRotationDegrees(normalized)
      canvas.updateSelectedTextStyle(
        fontDesign: styleStore.textDefaults.fontDesign,
        fontSize: styleStore.textDefaults.nominalFontSize,
        rotationDegrees: normalized,
        color: styleStore.textDefaults.color
      )
    case .textColor(let color):
      styleStore.setTextColor(color)
      canvas.updateSelectedTextStyle(
        fontDesign: styleStore.textDefaults.fontDesign,
        fontSize: styleStore.textDefaults.nominalFontSize,
        rotationDegrees: styleStore.textDefaults.rotationDegrees,
        color: color
      )
    case .copyAllOCRText:
      copyAllOCRText()
    case .translate(let direction):
      translate(to: direction)
    case .finishTranslation(let id, let texts):
      guard case .working(let job) = toolbarModel.translation, job.id == id else { return }
      toolbarModel.translation = .done(job, job.filled(with: texts))
    case .failTranslation(let id, let message):
      guard case .working(let job) = toolbarModel.translation, job.id == id else { return }
      toolbarModel.translation = .failed(message, job)
    case .copyTranslation:
      copyTranslation()
    case .copyTable:
      copyTable()
    case .copyTableAsMarkdown:
      copyTableAsMarkdown()
    case .previewStrokeColor(let color):
      canvas.previewSelectedShapeColor(color)
    case .previewTextColor(let color):
      canvas.previewSelectedTextColor(color)
    case .cancelColorTransaction(let color, let isText):
      if isText {
        canvas.previewSelectedTextColor(color)
      } else {
        canvas.previewSelectedShapeColor(color)
      }
    }
    updateToolbar()
  }

  func handleToolSelection(_ tool: EditorTool) {
    if tool == .crop {
      canvas.commitPendingInlineText()
    }
    if tool == .crop, let onCropStart, onCropStart() {
      recognitionPanel.close()
      return
    }
    if tool != .qrCode {
      invalidateQRCodeRequest()
    }
    canvas.activateTool(tool)
    switch tool {
    case .selection:
      toolbarModel.styleMenuPresentedTool =
        canvas.snapshotInteractionState().selectedObjectID != nil ? .selection : nil
    case .rectangle, .ellipse, .line, .arrow, .step, .brush, .text, .mosaic, .highlight:
      toolbarModel.styleMenuPresentedTool = tool
    case .crop, .ocr, .translate, .qrCode:
      toolbarModel.styleMenuPresentedTool = nil
    }
    if tool == .mosaic {
      canvas.refreshMosaicCursor()
    }
    if tool == .ocr {
      // The panel starts with the text alone.
      invalidateTranslation()
      showRecognitionPanel(for: .ocr)
      prepareOCRSelection()
    }
    if tool == .translate {
      translate(to: nil)
      showRecognitionPanel(for: .translate)
    }
    if tool == .qrCode {
      recognizeQRCodes()
    }
  }

  func presentColorPanel(
    initialColor: RGBAColor,
    onColor: @escaping (RGBAColor) -> Void,
    onPreview: @escaping (RGBAColor) -> Void,
    onCancel: @escaping () -> Void
  ) {
    colorPanelCoordinator.present(
      initialColor: initialColor,
      onColor: onColor,
      onPreview: onPreview,
      onCancel: onCancel,
      panelLevel: forcesPanelOnTop ? .screenSaver : nil
    )
  }

  // MARK: OCR

  var recognitionPanelFrame: CGRect? { recognitionPanel.frame }

  private func showRecognitionPanel(for tool: EditorTool) {
    guard session != nil, let window = canvas.window else { return }
    let changes = toolbarModel.$tableSearch.map { _ in () }
      .merge(with: toolbarModel.$translation.map { _ in () })
      .merge(with: toolbarModel.$model.map(\.isOCRWorking).removeDuplicates().map { _ in () })
    recognitionPanel.show(
      RecognitionPanelView(
        viewModel: toolbarModel,
        tool: tool,
        onAction: { [weak self] in self?.handleStyleAction($0) },
        onClose: { [weak self] in self?.recognitionPanel.close() }
      ),
      updatingWith: changes.eraseToAnyPublisher(),
      above: window,
      staysApart: { [weak self] in
        if case .working = self?.toolbarModel.translation { true } else { false }
      },
      places: { [weak self, weak window] in
        guard let self, let window else { return (.zero, .zero, .zero) }
        return (
          canvas.pictureFrameOnScreen,
          toolbarFrameProvider?() ?? .zero,
          // An overlay covers the menu bar, a window doesn't.
          forcesPanelOnTop ? window.frame : (window.screen ?? .main)?.visibleFrame ?? window.frame
        )
      }
    )
  }

  private func copyAllOCRText() {
    guard session != nil, !isOCRWorking else { return }
    isOCRWorking = true
    canvas.commitPendingInlineText()
    canvas.applyCropIfNeeded()
    let state = canvas.snapshotInteractionState()
    guard let session else {
      isOCRWorking = false
      updateToolbar()
      return
    }

    ocrTask = Task { [weak self] in
      guard let self else { return }
      defer {
        self.isOCRWorking = false
        self.ocrTask = nil
        self.updateToolbar()
      }
      do {
        let rendered = try await self.renderer.render(
          sourcePNG: session.png.value,
          cropRect: state.crop.appliedCropRect,
          annotations: state.annotations
        )
        guard !Task.isCancelled else { return }
        let text = try await self.ocrGate.recognize(
          requestID: UUID(),
          pngData: rendered
        )
        if self.clipboardService.copyText(text) {
          self.showStatus(tr(
            "已复制 \(text.count) 个字符",
            "Characters copied: \(text.count)"), isError: false)
        } else {
          self.showStatus(tr(
            "无法把文字写入剪贴板。",
            "Couldn't copy the text to the clipboard."), isError: true)
        }
      } catch is CancellationError {
        return
      } catch {
        self.showStatus(tr(
          "识别失败：\(error.localizedDescription)",
          "Text recognition failed: \(error.localizedDescription)"), isError: true)
      }
    }
  }

  private func prepareOCRSelection() {
    guard let session else { return }
    ocrTask?.cancel()
    canvas.commitPendingInlineText()
    canvas.applyCropIfNeeded()
    let state = canvas.snapshotInteractionState()

    ocrTask = Task { [weak self] in
      guard let self else { return }
      defer { self.ocrTask = nil }
      do {
        let data = try await self.renderer.render(
          sourcePNG: session.png.value,
          cropRect: state.crop.appliedCropRect,
          annotations: state.annotations
        )
        guard !Task.isCancelled else { return }
        let image = NSBitmapImageRep(data: data).map(self.pixelSizedImage)
        self.canvas.showOCRSelection(image: image)
        self.findTable(in: data, sessionID: session.id, revision: state.contentRevision)
      } catch {
        self.showStatus(tr(
          "OCR 合成失败：\(error.localizedDescription)",
          "Couldn't prepare the image for text recognition: \(error.localizedDescription)"), isError: true)
      }
    }
  }

  // MARK: Translation

  private func translate(to direction: TranslationDirection?) {
    guard let session, !toolbarModel.translation.isBusy else { return }
    guard #available(macOS 15, *) else {
      toolbarModel.translation = .failed(
        tr("翻译需要 macOS 15 或更高版本。", "Translation needs macOS 15 or later."), nil)
      translationRevision = canvas.snapshotInteractionState().contentRevision
      return
    }
    canvas.commitPendingInlineText()
    canvas.applyCropIfNeeded()
    let state = canvas.snapshotInteractionState()
    // The text was read before, only the direction changes.
    if let job = toolbarModel.translation.job, state.contentRevision == translationRevision {
      startTranslation(of: job.passages, to: direction ?? job.direction)
      return
    }
    invalidateTranslation()
    translationRevision = state.contentRevision
    toolbarModel.translation = .reading
    translationTask = Task { [weak self, renderer, passageReader] in
      let result: Result<[TextPassage], any Error>
      do {
        let picture = try await renderer.render(
          sourcePNG: session.png.value,
          cropRect: state.crop.appliedCropRect,
          annotations: state.annotations
        )
        result = .success(try await passageReader.readPassages(in: picture))
      } catch {
        result = .failure(error)
      }
      // Leaving the tool or changing the picture cancels this task.
      guard let self, !Task.isCancelled else { return }
      self.translationTask = nil
      switch result {
      case .success(let passages):
        self.startTranslation(of: passages, to: direction ?? .automatic(for: passages))
      case .failure(let error):
        self.toolbarModel.translation = .failed(error.localizedDescription, nil)
      }
    }
  }

  private func startTranslation(of passages: [TextPassage], to direction: TranslationDirection) {
    let job = TranslationJob(passages: passages, direction: direction)
    if !job.pending.isEmpty {
      toolbarModel.translation = .working(job)
    } else if job.hasGlossaryWords {
      toolbarModel.translation = .done(job, job.filled(with: []))
    } else {
      toolbarModel.translation = .failed(
        tr("没有需要翻译的文字。", "There is no text to translate."), job)
    }
  }

  private func invalidateTranslation() {
    translationTask?.cancel()
    translationTask = nil
    if toolbarModel.translation != .none {
      toolbarModel.translation = .none
    }
  }

  private func copyTranslation() {
    guard case .done(_, let passages) = toolbarModel.translation else { return }
    if clipboardService.copyText(TextPassages.layout(passages)) {
      showStatus(tr("已复制译文", "Translation copied"), isError: false)
    } else {
      showStatus(tr(
        "无法把译文写入剪贴板。",
        "Couldn't copy the translation to the clipboard."), isError: true)
    }
  }

  // MARK: Tables

  private func findTable(in pngData: Data, sessionID: UUID, revision: UInt64) {
    let state = canvas.snapshotInteractionState()
    guard session?.id == sessionID, state.activeTool == .ocr, state.contentRevision == revision
    else { return }
    invalidateTable()
    tableRevision = revision
    toolbarModel.tableSearch = .searching
    tableTask = Task { [weak self, tableService] in
      // Copying the text still works, so a failure needs no message.
      let table = try? await tableService.recognizeTable(in: pngData)
      // Leaving the tool or changing the picture cancels this task.
      guard let self, !Task.isCancelled else { return }
      self.tableTask = nil
      self.toolbarModel.tableSearch = table.map(TableSearchState.found) ?? .none
    }
  }

  private func invalidateTable() {
    tableTask?.cancel()
    tableTask = nil
    if toolbarModel.tableSearch != .none {
      toolbarModel.tableSearch = .none
    }
  }

  private func copyTable() {
    guard case .found(let table) = toolbarModel.tableSearch else { return }
    let isCopied = clipboardService.copyTable(
      html: TableExport.html(table.rows), text: TableExport.tsv(table.rows))
    var message = tr("已复制表格，可以粘贴到 Excel", "Table copied. Paste it into Excel.")
    let formulas = table.rows.joined().filter(TableExport.isFormula).count
    if formulas > 0 {
      message += tr(
        "；\(formulas) 格像公式，前面加了空格",
        " Cells that look like formulas got a space in front: \(formulas)")
    }
    showTableStatus(isCopied: isCopied, message)
  }

  private func copyTableAsMarkdown() {
    guard case .found(let table) = toolbarModel.tableSearch else { return }
    let isCopied = clipboardService.copyText(TableExport.markdown(table.rows))
    showTableStatus(isCopied: isCopied, tr("已复制 Markdown 表格", "Markdown table copied"))
  }

  private func showTableStatus(isCopied: Bool, _ message: String) {
    if isCopied {
      showStatus(message, isError: false)
    } else {
      showStatus(tr(
        "无法把表格写入剪贴板。",
        "Couldn't copy the table to the clipboard."), isError: true)
    }
  }

  // MARK: QR codes

  private func recognizeQRCodes() {
    guard let session, !isQRCodeWorking else { return }
    ocrTask?.cancel()
    ocrTask = nil
    invalidateQRCodeRequest()

    canvas.commitPendingInlineText()
    canvas.applyCropIfNeeded()
    let state = canvas.snapshotInteractionState()
    let effectiveCropRect = state.crop.appliedCropRect.integral
      .intersection(state.originalPixelBounds)
    guard effectiveCropRect.width > 0, effectiveCropRect.height > 0 else {
      finishQRCodeFailure(.invalidImage)
      return
    }

    qrRequestGeneration &+= 1
    let generation = qrRequestGeneration
    let sessionID = session.id
    isQRCodeWorking = true
    canvas.beginQRCodeMode()
    showStatus(tr("正在识别二维码…", "Scanning for QR codes…"), isError: false)
    updateToolbar()

    qrTask = Task { [weak self] in
      guard let self else { return }
      do {
        let rendered = try await self.renderer.render(
          sourcePNG: session.png.value,
          cropRect: effectiveCropRect,
          annotations: state.annotations
        )
        guard self.acceptsQRCodeResult(sessionID: sessionID, generation: generation)
        else { return }
        guard
          let bitmap = NSBitmapImageRep(data: rendered),
          bitmap.pixelsWide == Int(effectiveCropRect.width.rounded()),
          bitmap.pixelsHigh == Int(effectiveCropRect.height.rounded())
        else {
          self.finishQRCodeFailure(.invalidImage)
          return
        }

        let results = try await self.qrCodeService.recognizeQRCodes(in: rendered)
        guard self.acceptsQRCodeResult(sessionID: sessionID, generation: generation)
        else { return }

        self.qrTask = nil
        self.isQRCodeWorking = false
        self.canvas.showQRCodes(
          results,
          renderedPixelSize: CGSize(
            width: bitmap.pixelsWide,
            height: bitmap.pixelsHigh
          ),
          effectiveCropRect: effectiveCropRect
        )
        self.showStatus(tr(
          "识别到 \(results.count) 个二维码，点击查看",
          "QR codes found: \(results.count). Click one to view it."), isError: false)
        self.updateToolbar()
      } catch is CancellationError {
        return
      } catch let error as QRCodeRecognitionError {
        guard self.acceptsQRCodeResult(sessionID: sessionID, generation: generation)
        else { return }
        self.finishQRCodeFailure(error)
      } catch {
        guard self.acceptsQRCodeResult(sessionID: sessionID, generation: generation)
        else { return }
        self.finishQRCodeFailure(.visionFailed)
      }
    }
  }

  private func acceptsQRCodeResult(sessionID: UUID, generation: UInt64) -> Bool {
    !Task.isCancelled
      && session?.id == sessionID
      && qrRequestGeneration == generation
      && canvas.snapshotInteractionState().activeTool == .qrCode
  }

  private func finishQRCodeFailure(_ error: QRCodeRecognitionError) {
    qrTask = nil
    isQRCodeWorking = false
    qrPopoverController.dismiss()
    canvas.clearQRCodes()
    canvas.setActiveTool(.selection)
    showStatus(error.localizedDescription, isError: error != .noQRCode)
    updateToolbar()
  }

  private func invalidateQRCodeRequest() {
    qrRequestGeneration &+= 1
    qrTask?.cancel()
    qrTask = nil
    isQRCodeWorking = false
    qrPopoverController.dismiss()
    canvas.clearQRCodes()
  }

  private func presentQRCodeActions(for result: QRCodeResult, anchorRect: CGRect) {
    guard canvas.snapshotInteractionState().activeTool == .qrCode else { return }
    qrPopoverController.present(result: result, relativeTo: anchorRect, of: canvas)
  }

  private func dismissQRCodePopover() {
    qrPopoverController.dismiss()
    canvas.clearQRCodeSelection()
  }

  func handleQRCodeCopy(_ kind: QRCodePayloadKind) {
    guard session != nil else { return }
    let text: String
    switch kind {
    case .link(_, _, let copyValue):
      text = copyValue
    case .text(let rawPayload):
      text = rawPayload
    }
    if clipboardService.copyText(text) {
      qrPopoverController.dismiss()
      showStatus(tr("已复制二维码内容", "QR code content copied"), isError: false)
    } else {
      showStatus(tr(
        "无法把二维码内容写入剪贴板。",
        "Couldn't copy the QR code content to the clipboard."), isError: true)
    }
  }

  func handleQRCodeOpen(_ kind: QRCodePayloadKind) {
    guard session != nil, case .link(let url, _, _) = kind else { return }
    if externalURLOpener.open(url) {
      cancelSession()
    } else {
      showStatus(tr("无法打开链接。", "Couldn't open the link."), isError: true)
    }
  }

  // MARK: Actions

  func saveToDesktop() {
    guard let session else { return }
    if canvas.snapshotInteractionState().activeTool == .qrCode {
      invalidateQRCodeRequest()
      canvas.setActiveTool(.selection)
    }
    canvas.commitPendingInlineText()
    canvas.applyCropIfNeeded()
    let state = canvas.snapshotInteractionState()
    toolbarModel.model.isSaving = true

    renderTask = Task { [weak self] in
      guard let self else { return }
      defer {
        self.renderTask = nil
        self.toolbarModel.model.isSaving = false
        self.updateToolbar()
      }
      do {
        let data = try await self.renderer.render(
          sourcePNG: session.png.value,
          cropRect: state.crop.appliedCropRect,
          annotations: state.annotations
        )
        guard !Task.isCancelled else { return }
        _ = try await self.desktopExporter.savePNG(
          data,
          capturedAt: session.capturedAt
        )
        self.showStatus(tr("已保存到桌面", "Saved to the desktop"), isError: false)
      } catch is CancellationError {
        return
      } catch {
        self.showStatus(tr(
          "保存失败：\(error.localizedDescription)",
          "Couldn't save: \(error.localizedDescription)"), isError: true)
      }
    }
  }

  func startLongCapture() {
    guard session != nil, renderTask == nil else { return }
    let state = canvas.snapshotInteractionState()
    guard state.annotations.isEmpty, !canvas.isInlineTextEditing else {
      showStatus(tr(
        "已有标注，不能再截长图。请先撤销标注。",
        "A long screenshot has to start before you annotate. Undo your annotations first."), isError: true)
      return
    }
    onLongCaptureStart?()
  }

  func confirm() {
    submit { delegate, output in
      delegate.editorDidRequestCommit(output)
    }
  }

  func pin() {
    let frame = pinFrameProvider?()
    submit { delegate, output in
      delegate.editorDidRequestPin(output, frame: frame)
    }
  }

  private func submit(
    _ deliver: @escaping (EditorSessionDelegate, EditorOutput) -> EditorCommitResult
  ) {
    guard let session, renderTask == nil else { return }
    if canvas.snapshotInteractionState().activeTool == .qrCode {
      invalidateQRCodeRequest()
      canvas.setActiveTool(.selection)
    }
    canvas.commitPendingInlineText()
    canvas.applyCropIfNeeded()
    let state = canvas.snapshotInteractionState()

    let contentChanged: Bool
    let ocrCache: OCRCacheDisposition
    switch session.target {
    case .newCapture:
      contentChanged = true
      ocrCache = .clear
    case .historyItem:
      contentChanged = state.contentRevision > 0
      ocrCache = contentChanged ? .clear : .preserve
    }

    toolbarModel.model.isFrozen = true
    renderTask = Task { [weak self] in
      guard let self else { return }
      defer {
        self.renderTask = nil
        self.toolbarModel.model.isFrozen = false
        self.updateToolbar()
      }
      do {
        let data = try await self.renderer.render(
          sourcePNG: session.png.value,
          cropRect: state.crop.appliedCropRect,
          annotations: state.annotations
        )
        guard !Task.isCancelled else { return }
        let output = EditorOutput(
          target: session.target,
          pngData: data,
          contentChanged: contentChanged,
          ocrCache: ocrCache
        )
        guard let delegate = self.sessionDelegate else {
          self.showStatus(tr("无法提交截图。", "Couldn't finish the screenshot."), isError: true)
          return
        }
        let result = deliver(delegate, output)
        if result == .accepted {
          self.discard()
          self.onRequestClose?()
        } else if case .rejected(let message) = result {
          self.showStatus(message, isError: true)
        }
      } catch is CancellationError {
        return
      } catch {
        self.showStatus(tr(
          "渲染失败：\(error.localizedDescription)",
          "Couldn't render the image: \(error.localizedDescription)"), isError: true)
      }
    }
  }

  func cancelSession() {
    colorPanelCoordinator.closeIfNeeded()
    discard()
    onRequestClose?()
  }

  private func handleCanvasDoubleClick() {
    guard
      session != nil,
      renderTask == nil,
      !toolbarModel.model.isFrozen,
      canvas.snapshotInteractionState().activeTool == .selection
    else {
      return
    }
    confirm()
  }

  /// Replaces the source bitmap and re-bases annotations after an in-place
  /// crop adjustment. Keeps the same commit target and capturedAt.
  func replaceSource(
    image: CaptureImage,
    annotations: [EditorAnnotation]
  ) throws {
    guard let current = session else {
      throw EditorPresentationError.invalidImage
    }
    invalidateQRCodeRequest()
    invalidateTable()
    invalidateTranslation()
    let pixelSize = CGSize(width: image.cgImage.width, height: image.cgImage.height)
    session = EditorActiveSession(
      id: current.id,
      png: Self.encode(image),
      pixelSize: pixelSize,
      capturedAt: current.capturedAt,
      target: current.target,
      sourceRevision: current.sourceRevision
    )
    canvas.setImage(pixelSizedImage(from: NSBitmapImageRep(cgImage: image.cgImage)))
    canvas.setInteractionState(
      EditorInteractionState(
        sourcePixelSize: pixelSize,
        pointsToImageScale: image.pointScale,
        annotations: annotations
      )
    )
    updateToolbar()
  }

  // MARK: Helpers

  private static func encode(_ image: CaptureImage) -> Task<Data, any Error> {
    Task.detached(priority: .userInitiated) { try image.pngData() }
  }

  private func pixelSizedImage(from representation: NSBitmapImageRep) -> NSImage {
    let image = NSImage(
      size: NSSize(
        width: representation.pixelsWide,
        height: representation.pixelsHigh
      )
    )
    image.addRepresentation(representation)
    return image
  }

  private func showStatus(_ message: String, isError: Bool) {
    statusHandler?(message, isError)
  }

  private func clearStatus() {
    statusHandler?("", false)
  }
}
