import AppKit
import Combine
import Foundation

@MainActor
final class AppModel: ObservableObject {
  enum PreferenceKey {
    static let interactiveShortcut = "interactiveShortcut"
    static let mainDisplayShortcut = "mainDisplayShortcut"
    static let soundEnabled = "soundEnabled"
    static let shortcutDefaultsVersion = "shortcutDefaultsVersion"
  }

  /// A shortcut change that was rejected, kept with the row it belongs to so
  /// Settings can show the message beside that recorder.
  struct ShortcutError: Equatable {
    let action: HotKeyAction
    let message: String
  }

  private static let currentShortcutDefaultsVersion = 2

  let history: HistoryStore
  let updater: AppUpdater

  @Published private(set) var isCapturing = false
  @Published private(set) var isEditing = false
  @Published private(set) var isIconFlashing = false
  @Published private(set) var statusMessage = "就绪"
  @Published private(set) var statusIsError = false
  @Published private(set) var canOpenPermissionSettings = false
  @Published private(set) var hotKeyPermissionRequired = false
  @Published private(set) var interactiveShortcut: HotKeyShortcut
  @Published private(set) var mainDisplayShortcut: HotKeyShortcut
  @Published private(set) var shortcutError: ShortcutError?
  @Published private(set) var soundEnabled: Bool
  @Published private(set) var launchAtLoginEnabled = false
  @Published private(set) var loginItemRequiresApproval = false
  @Published private(set) var recognizingItemID: UUID?
  @Published private(set) var savingItemID: UUID?
  @Published private(set) var pinCount = 0

  private let captureSession: any InPlaceCapturePresenting
  private let clipboardService: any ClipboardServing
  private let desktopExportService: any DesktopExportServing
  private let permissionService: any ScreenCapturePermissionServing
  private let loginItemService: any LoginItemServing
  private let editorController: any ScreenshotEditing
  private let pinService: any PinServing
  private let ocrGate: OCRExecutionGate
  private let userDefaults: UserDefaults
  private let hotKeyServiceFactory: @MainActor () throws -> any HotKeyServing
  private var hotKeyService: (any HotKeyServing)?
  private var captureTask: Task<Void, Never>?
  private var ocrTask: Task<Void, Never>?
  private var exportTask: Task<Void, Never>?
  private var feedbackTask: Task<Void, Never>?
  private var iconTask: Task<Void, Never>?
  private var didStart = false

  init(
    history: HistoryStore = HistoryStore(),
    captureSession: any InPlaceCapturePresenting = CaptureSessionController(),
    clipboardService: any ClipboardServing = SystemClipboardService(),
    desktopExportService: any DesktopExportServing = DesktopExportService(),
    ocrService: any OCRServing = VisionOCRService(),
    permissionService: any ScreenCapturePermissionServing = ScreenCapturePermissionService(),
    loginItemService: any LoginItemServing = LoginItemService(),
    editorController: any ScreenshotEditing = EditorWindowController(),
    pinService: any PinServing = PinWindowController(),
    ocrGate: OCRExecutionGate? = nil,
    updater: AppUpdater? = nil,
    userDefaults: UserDefaults = .standard,
    hotKeyServiceFactory: @escaping @MainActor () throws -> any HotKeyServing = {
      try HotKeyService()
    }
  ) {
    self.history = history
    self.captureSession = captureSession
    self.clipboardService = clipboardService
    self.desktopExportService = desktopExportService
    self.permissionService = permissionService
    self.loginItemService = loginItemService
    self.editorController = editorController
    self.pinService = pinService
    self.ocrGate = ocrGate ?? OCRExecutionGate(ocrService: ocrService)
    self.updater = updater ?? AppUpdater(userDefaults: userDefaults)
    self.userDefaults = userDefaults
    self.hotKeyServiceFactory = hotKeyServiceFactory

    let storedInteractive = Self.loadShortcut(
      key: PreferenceKey.interactiveShortcut,
      fallback: .interactiveDefault,
      userDefaults: userDefaults
    )
    let storedMainDisplay = Self.loadShortcut(
      key: PreferenceKey.mainDisplayShortcut,
      fallback: .mainDisplayDefault,
      userDefaults: userDefaults
    )
    let shouldMigrateLegacyDefaults =
      userDefaults.integer(forKey: PreferenceKey.shortcutDefaultsVersion)
      < Self.currentShortcutDefaultsVersion
      && storedInteractive == .legacyInteractiveDefault
      && storedMainDisplay == .legacyMainDisplayDefault

    if shouldMigrateLegacyDefaults {
      self.interactiveShortcut = .interactiveDefault
      self.mainDisplayShortcut = .mainDisplayDefault
      Self.saveShortcut(
        .interactiveDefault,
        key: PreferenceKey.interactiveShortcut,
        userDefaults: userDefaults
      )
      Self.saveShortcut(
        .mainDisplayDefault,
        key: PreferenceKey.mainDisplayShortcut,
        userDefaults: userDefaults
      )
    } else {
      self.interactiveShortcut = storedInteractive
      self.mainDisplayShortcut = storedMainDisplay
    }
    userDefaults.set(
      Self.currentShortcutDefaultsVersion,
      forKey: PreferenceKey.shortcutDefaultsVersion
    )

    if userDefaults.object(forKey: PreferenceKey.soundEnabled) == nil {
      self.soundEnabled = true
    } else {
      self.soundEnabled = userDefaults.bool(forKey: PreferenceKey.soundEnabled)
    }
    editorController.sessionDelegate = self
    captureSession.sessionDelegate = self
    pinService.onCopy = { [weak self] data in
      self?.clipboardService.copyImage(pngData: data) ?? false
    }
    pinService.onSave = { data, capturedAt in
      let url = try? await desktopExportService.savePNG(data, capturedAt: capturedAt)
      return url != nil
    }
    pinService.onCountChanged = { [weak self] count in
      self?.pinCount = count
    }
  }

  func start() {
    guard !didStart else { return }
    didStart = true

    updater.start { [weak self] in
      self?.canRestartSilently ?? false
    }

    refreshLoginItemStatus()

    do {
      let service = try hotKeyServiceFactory()
      service.setActionHandler { [weak self] action in
        switch action {
        case .interactiveCapture:
          self?.capture(.interactive)
        case .mainDisplayCapture:
          self?.capture(.mainDisplay)
        }
      }
      hotKeyService = service
      try service.reconfigure([
        .interactiveCapture: interactiveShortcut,
        .mainDisplayCapture: mainDisplayShortcut,
      ])
      hotKeyPermissionRequired = false
    } catch {
      handleHotKeyError(error)
    }
  }

  func capture(_ mode: CaptureMode) {
    guard !isCapturing else { return }
    if editorController.isPresenting {
      editorController.discardActiveSession()
      editorController.shutdown()
    }
    if captureSession.isPresenting {
      captureSession.discardActiveSession()
    }

    guard permissionService.isAuthorized || permissionService.requestAuthorization() else {
      canOpenPermissionSettings = true
      showError("需要屏幕录制权限才能截图。")
      return
    }

    isCapturing = true
    statusMessage = "正在截图…"
    statusIsError = false
    canOpenPermissionSettings = false
    let soundEnabled = soundEnabled

    captureTask = Task { [weak self] in
      guard let self else { return }
      defer {
        isCapturing = false
        captureTask = nil
      }

      do {
        let result = try await captureSession.begin(
          mode: mode,
          soundEnabled: soundEnabled
        )
        switch result {
        case .editorOpened:
          break
        case .cancelled:
          showFeedback("已取消截图", duration: .milliseconds(800))
        }
      } catch {
        showError(error.localizedDescription)
      }
    }
  }

  func copyImage(_ item: ScreenshotItem) {
    if clipboardService.copyImage(pngData: item.pngData) {
      showFeedback("已复制截图")
    } else {
      showError("无法把截图写入剪贴板。")
    }
  }

  func pin(_ item: ScreenshotItem) {
    guard pinService.pin(pngData: item.pngData, capturedAt: item.capturedAt, frame: nil) else {
      showError("无法读取这张截图。")
      return
    }
    showFeedback("已贴到屏幕上")
  }

  func closeAllPins() {
    pinService.closeAll()
  }

  func openPreview(_ item: ScreenshotItem) {
    do {
      try editorController.presentHistoryItem(item)
    } catch {
      showError(error.localizedDescription)
    }
  }

  func saveToDesktop(_ item: ScreenshotItem) {
    guard savingItemID == nil else {
      showError("请等待当前图片保存完成。")
      return
    }

    savingItemID = item.id
    statusMessage = "正在保存到桌面…"
    statusIsError = false

    exportTask = Task { [weak self] in
      guard let self else { return }
      defer {
        savingItemID = nil
        exportTask = nil
      }

      do {
        let destination = try await desktopExportService.savePNG(
          item.pngData,
          capturedAt: item.capturedAt
        )
        guard !Task.isCancelled else { return }
        showFeedback("已保存：\(destination.lastPathComponent)")
      } catch is CancellationError {
        return
      } catch {
        showError("无法保存到桌面：\(error.localizedDescription)")
      }
    }
  }

  func copyRecognizedText(_ item: ScreenshotItem) {
    if let cached = item.recognizedText {
      copyTextAndReport(cached)
      return
    }

    guard recognizingItemID == nil else {
      showError("请等待当前文字识别完成。")
      return
    }
    guard item.ocrState != .recognizing else { return }
    let expectedRevision = item.imageRevision
    recognizingItemID = item.id
    guard history.markRecognizing(
      id: item.id,
      expectedImageRevision: expectedRevision
    ) else {
      recognizingItemID = nil
      return
    }
    statusMessage = "正在识别文字…"
    statusIsError = false
    let requestID = UUID()

    ocrTask = Task { [weak self] in
      guard let self else { return }
      defer {
        recognizingItemID = nil
        ocrTask = nil
      }

      do {
        let text = try await ocrGate.recognize(
          requestID: requestID,
          pngData: item.pngData
        )
        guard history.item(id: item.id) != nil else {
          return
        }
        history.storeRecognizedText(
          text,
          id: item.id,
          expectedImageRevision: expectedRevision
        )
        copyTextAndReport(text)
      } catch is CancellationError {
        return
      } catch {
        guard history.item(id: item.id) != nil else {
          return
        }
        history.markOCRFailed(
          error.localizedDescription,
          id: item.id,
          expectedImageRevision: expectedRevision
        )
        showError(error.localizedDescription)
      }
    }
  }

  func clearHistory() {
    history.clear()
    showFeedback("已清空历史")
  }

  func updateShortcut(_ shortcut: HotKeyShortcut, for action: HotKeyAction) {
    let other = action == .interactiveCapture ? mainDisplayShortcut : interactiveShortcut
    guard shortcut != other else {
      let message = HotKeyRegistrationError.duplicateShortcut.localizedDescription
      shortcutError = ShortcutError(action: action, message: message)
      showError(message)
      return
    }

    do {
      guard let hotKeyService else {
        throw HotKeyRegistrationError.serviceUnavailable
      }
      let newInteractive =
        action == .interactiveCapture ? shortcut : interactiveShortcut
      let newMainDisplay =
        action == .mainDisplayCapture ? shortcut : mainDisplayShortcut
      try hotKeyService.reconfigure([
        .interactiveCapture: newInteractive,
        .mainDisplayCapture: newMainDisplay,
      ])
      hotKeyPermissionRequired = false
      shortcutError = nil
      switch action {
      case .interactiveCapture:
        interactiveShortcut = shortcut
        saveShortcut(shortcut, key: PreferenceKey.interactiveShortcut)
      case .mainDisplayCapture:
        mainDisplayShortcut = shortcut
        saveShortcut(shortcut, key: PreferenceKey.mainDisplayShortcut)
      }
      showFeedback("快捷键已更新")
    } catch {
      if Self.isPermissionError(error) {
        shortcutError = nil
      } else {
        shortcutError = ShortcutError(action: action, message: error.localizedDescription)
      }
      handleHotKeyError(error)
    }
  }

  func setHotKeyRecording(_ active: Bool) {
    do {
      guard let hotKeyService else {
        throw HotKeyRegistrationError.serviceUnavailable
      }
      try hotKeyService.setRecordingMode(active)
    } catch {
      handleHotKeyError(error)
    }
  }

  func setSoundEnabled(_ enabled: Bool) {
    soundEnabled = enabled
    userDefaults.set(enabled, forKey: PreferenceKey.soundEnabled)
  }

  func setLaunchAtLogin(_ enabled: Bool) {
    do {
      try loginItemService.setEnabled(enabled)
      refreshLoginItemStatus()
      showFeedback(enabled ? "已启用登录时启动" : "已关闭登录时启动")
    } catch {
      refreshLoginItemStatus()
      showError("无法更新登录项：\(error.localizedDescription)")
    }
  }

  func refreshLoginItemStatus() {
    switch loginItemService.status {
    case .enabled:
      launchAtLoginEnabled = true
      loginItemRequiresApproval = false
    case .requiresApproval:
      launchAtLoginEnabled = false
      loginItemRequiresApproval = true
    case .disabled, .unavailable:
      launchAtLoginEnabled = false
      loginItemRequiresApproval = false
    }
  }

  func restoreDefaults() {
    if interactiveShortcut == .interactiveDefault,
      mainDisplayShortcut == .mainDisplayDefault,
      soundEnabled,
      !hotKeyPermissionRequired
    {
      showFeedback("当前已是默认设置")
      return
    }

    do {
      guard let hotKeyService else {
        throw HotKeyRegistrationError.serviceUnavailable
      }
      try hotKeyService.reconfigure([
        .interactiveCapture: .interactiveDefault,
        .mainDisplayCapture: .mainDisplayDefault,
      ])
      interactiveShortcut = .interactiveDefault
      mainDisplayShortcut = .mainDisplayDefault
      saveShortcut(.interactiveDefault, key: PreferenceKey.interactiveShortcut)
      saveShortcut(.mainDisplayDefault, key: PreferenceKey.mainDisplayShortcut)
      setSoundEnabled(true)
      hotKeyPermissionRequired = false
      shortcutError = nil
      showFeedback("已恢复默认设置")
    } catch {
      handleHotKeyError(error)
    }
  }

  func requestHotKeyPermission() {
    guard let hotKeyService else {
      handleHotKeyError(HotKeyRegistrationError.serviceUnavailable)
      return
    }

    _ = hotKeyService.requestAccessibilityPermission()
    retryHotKeys()
  }

  func retryHotKeys() {
    do {
      guard let hotKeyService else {
        throw HotKeyRegistrationError.serviceUnavailable
      }
      try hotKeyService.reconfigure([
        .interactiveCapture: interactiveShortcut,
        .mainDisplayCapture: mainDisplayShortcut,
      ])
      hotKeyPermissionRequired = false
      shortcutError = nil
      showFeedback("快捷键已启用")
    } catch {
      handleHotKeyError(error)
    }
  }

  func openAccessibilitySettings() {
    hotKeyService?.openAccessibilitySettings()
  }

  func openScreenCaptureSettings() {
    permissionService.openSystemSettings()
  }

  func openLoginItemSettings() {
    loginItemService.openSystemSettings()
  }

  /// Restarting clears the in-memory history, the pinned screenshots and any
  /// open editor or long capture, so an automatic update may only happen while
  /// there is nothing to lose.
  private var canRestartSilently: Bool {
    !hasWorkToLose && !NSApp.isActive
  }

  var hasWorkToLose: Bool {
    !history.items.isEmpty || pinCount > 0 || isCapturing || isEditing
      || captureSession.isPresenting || savingItemID != nil || recognizingItemID != nil
  }

  func shutdown() {
    updater.stop()
    captureTask?.cancel()
    ocrTask?.cancel()
    exportTask?.cancel()
    feedbackTask?.cancel()
    iconTask?.cancel()
    captureSession.shutdown()
    editorController.shutdown()
    pinService.closeAll()
    hotKeyService?.stop()
    hotKeyService = nil
  }

  private func copyTextAndReport(_ text: String) {
    guard clipboardService.copyText(text) else {
      showError("无法把识别结果写入剪贴板。")
      return
    }
    showFeedback("已复制 \(text.count) 个字符")
  }

  private func flashMenuBarIcon() {
    iconTask?.cancel()
    isIconFlashing = true
    iconTask = Task { [weak self] in
      try? await Task.sleep(for: .milliseconds(450))
      guard !Task.isCancelled else { return }
      self?.isIconFlashing = false
    }
  }

  private func showFeedback(
    _ message: String,
    duration: Duration = .seconds(2)
  ) {
    feedbackTask?.cancel()
    statusMessage = message
    statusIsError = false
    canOpenPermissionSettings = false
    feedbackTask = Task { [weak self] in
      try? await Task.sleep(for: duration)
      guard !Task.isCancelled else { return }
      self?.statusMessage = "就绪"
    }
  }

  private func showError(_ message: String) {
    feedbackTask?.cancel()
    statusMessage = message
    statusIsError = true
  }

  private func handleHotKeyError(_ error: Error) {
    if Self.isPermissionError(error) {
      hotKeyPermissionRequired = true
    }
    showError(error.localizedDescription)
  }

  private static func isPermissionError(_ error: Error) -> Bool {
    guard let registrationError = error as? HotKeyRegistrationError else { return false }
    return registrationError == .accessibilityPermissionRequired
      || registrationError == .eventTapCreationFailed
  }

  private func saveShortcut(_ shortcut: HotKeyShortcut, key: String) {
    Self.saveShortcut(shortcut, key: key, userDefaults: userDefaults)
  }

  private static func saveShortcut(
    _ shortcut: HotKeyShortcut,
    key: String,
    userDefaults: UserDefaults
  ) {
    guard let data = try? JSONEncoder().encode(shortcut) else { return }
    userDefaults.set(data, forKey: key)
  }

  private static func loadShortcut(
    key: String,
    fallback: HotKeyShortcut,
    userDefaults: UserDefaults
  ) -> HotKeyShortcut {
    guard let data = userDefaults.data(forKey: key),
      let shortcut = try? JSONDecoder().decode(HotKeyShortcut.self, from: data)
    else {
      return fallback
    }
    return shortcut
  }
}

extension AppModel: EditorSessionDelegate {
  func editorDidBeginSession() {
    isEditing = true
    statusMessage = "正在编辑截图"
    statusIsError = false
    canOpenPermissionSettings = false
  }

  func editorDidCancelSession() {
    guard isEditing else { return }
    isEditing = false
    showFeedback("已取消截图编辑")
  }

  func editorDidRequestCommit(_ output: EditorOutput) -> EditorCommitResult {
    commit(output, feedback: nil) {
      clipboardService.copyImage(pngData: output.pngData)
        ? nil
        : "截图成功，但无法写入剪贴板。"
    }
  }

  func editorDidRequestPin(_ output: EditorOutput, frame: CGRect?) -> EditorCommitResult {
    commit(output, feedback: "已贴到屏幕上") {
      pinService.pin(
        pngData: output.pngData,
        capturedAt: output.target.capturedAt,
        frame: frame
      ) ? nil : "无法读取这张截图。"
    }
  }

  func editorDidRequestWindow(pngData: Data, capturedAt: Date) -> EditorCommitResult {
    let item = history.insert(pngData: pngData, capturedAt: capturedAt)
    isEditing = false
    // Even if the window fails to open, the image is safe in the history.
    openPreview(item)
    return .accepted
  }

  /// `deliver` returns an error message, in which case history stays as it was.
  private func commit(
    _ output: EditorOutput,
    feedback: String?,
    deliver: () -> String?
  ) -> EditorCommitResult {
    switch output.target {
    case .newCapture(let capturedAt):
      if let message = deliver() {
        return .rejected(message: message)
      }
      history.insert(pngData: output.pngData, capturedAt: capturedAt)
      flashMenuBarIcon()
      isEditing = false
      showFeedback(feedback ?? "已复制截图")
      return .accepted
    case .historyItem(let id, _, let sourceRevision):
      guard let item = history.item(id: id), item.imageRevision == sourceRevision else {
        return .rejected(message: "原历史截图已不存在。")
      }
      if let message = deliver() {
        return .rejected(message: message)
      }
      guard history.commitEditorOutput(
        id: id,
        expectedImageRevision: sourceRevision,
        pngData: output.pngData,
        contentChanged: output.contentChanged,
        ocrCache: output.ocrCache
      ) else {
        return .rejected(message: "原历史截图已不存在。")
      }
      isEditing = false
      showFeedback(feedback ?? "已复制并更新截图")
      return .accepted
    }
  }
}
