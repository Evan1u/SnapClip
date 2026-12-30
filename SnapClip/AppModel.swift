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
  @Published private var status: () -> String = { tr("就绪", "Ready") }
  /// Looked up whenever it is shown, so it follows a change of language.
  var statusMessage: String { status() }
  @Published private(set) var statusIsError = false
  @Published private(set) var canOpenPermissionSettings = false
  @Published private(set) var hotKeyPermissionRequired = false
  @Published private(set) var interactiveShortcut: HotKeyShortcut
  @Published private(set) var mainDisplayShortcut: HotKeyShortcut
  @Published private(set) var shortcutError: ShortcutError?
  @Published private(set) var soundEnabled: Bool
  @Published private(set) var language = AppLanguage.current
  @Published private(set) var hiddenFeatures: Set<EditorFeature>
  @Published private(set) var historyLimit: HistoryLimit
  /// The pictures are being copied to another folder.
  @Published private(set) var isMovingHistory = false
  @Published private(set) var launchAtLoginEnabled = false
  @Published private(set) var loginItemRequiresApproval = false
  @Published private(set) var recognizingItemID: UUID?
  @Published private(set) var savingItemID: UUID?
  @Published private(set) var pinCount = 0
  /// A recording is running or being saved.
  @Published private(set) var isRecording = false
  @Published private(set) var isRecordingPaused = false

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
  private let showWhatsNew: (@MainActor () -> Void)?
  /// No settings were found, so nothing was updated either.
  private let isNewComputer: Bool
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
    // Development builds and test hosts share the settings of the real app.
    showWhatsNew: (@MainActor () -> Void)? =
      AppUpdater.isInstalledCopy(Bundle.main.bundleURL)
      ? { @MainActor in WhatsNewWindow.shared.show(activating: false) } : nil,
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
    self.showWhatsNew = showWhatsNew
    hiddenFeatures = EditorFeature.stored(in: userDefaults)
    history.limit = HistoryLimit.stored(in: userDefaults)
    historyLimit = history.limit
    isNewComputer = userDefaults.object(forKey: PreferenceKey.shortcutDefaultsVersion) == nil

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
    tellWhatsNew()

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

  /// Once after an update.
  private func tellWhatsNew() {
    guard let showWhatsNew else { return }
    let seen = userDefaults.string(forKey: WhatsNew.preferenceKey)
    userDefaults.set(updater.currentVersion, forKey: WhatsNew.preferenceKey)
    if WhatsNew.isDue(seen: seen, isNewComputer: isNewComputer) { showWhatsNew() }
  }

  func capture(_ mode: CaptureMode) {
    guard !isCapturing else { return }
    // The same shortcut ends a recording.
    if captureSession.finishRecording() { return }
    if editorController.isPresenting {
      editorController.discardActiveSession()
      editorController.shutdown()
    }
    if captureSession.isPresenting {
      captureSession.discardActiveSession()
    }

    guard permissionService.isAuthorized || permissionService.requestAuthorization() else {
      canOpenPermissionSettings = true
      showError(tr("需要屏幕录制权限才能截图。", "Screenshots need the Screen Recording permission."))
      return
    }

    isCapturing = true
    status = { tr("正在截图…", "Taking screenshot…") }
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
        case .editorOpened, .recordingOptionsOpened:
          break
        case .cancelled:
          showFeedback(tr("已取消截图", "Screenshot canceled"), duration: .milliseconds(800))
        }
      } catch {
        showError(error.localizedDescription)
      }
    }
  }

  func finishRecording() {
    _ = captureSession.finishRecording()
  }

  func toggleRecordingPause() {
    captureSession.toggleRecordingPause()
  }

  func copyImage(_ item: ScreenshotItem) {
    if clipboardService.copyImage(pngData: item.pngData) {
      showFeedback(tr("已复制截图", "Screenshot copied"))
    } else {
      showError(tr("无法把截图写入剪贴板。", "Couldn't copy the screenshot to the clipboard."))
    }
  }

  func pin(_ item: ScreenshotItem) {
    guard pinService.pin(pngData: item.pngData, capturedAt: item.capturedAt, frame: nil) else {
      showError(tr("无法读取这张截图。", "Couldn't read this screenshot."))
      return
    }
    showFeedback(tr("已贴到屏幕上", "Pinned to the screen"))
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

  func openLibrary() {
    history.sync()
    LibraryWindow.shared.show(model: self)
  }

  func setHistoryLimit(_ limit: HistoryLimit) {
    userDefaults.set(limit.rawValue, forKey: HistoryLimit.preferenceKey)
    history.limit = limit
    historyLimit = limit
  }

  // MARK: - Where the history is

  func chooseHistoryFolder() {
    guard !isMovingHistory, !isEditing, let current = history.folder else { return }
    let panel = NSOpenPanel()
    panel.canChooseFiles = false
    panel.canChooseDirectories = true
    panel.canCreateDirectories = true
    panel.directoryURL = current.url
    panel.message = tr("选择截图仓库的保存位置", "Choose where to keep the screenshot library")
    panel.prompt = tr("存到这里", "Keep Here")
    NSApp.activate(ignoringOtherApps: true)
    guard panel.runModal() == .OK, let picked = panel.url else { return }
    let isCurrent = picked.standardizedFileURL.path == current.url.standardizedFileURL.path
    let url = isCurrent ? current.url : HistoryFolder.place(in: picked)
    let isStandard = url.standardizedFileURL.path == HistoryFolder.standard?.url.standardizedFileURL.path
    askToMoveHistory(to: HistoryFolder(url: url, isChosen: !isStandard))
  }

  func useStandardHistoryFolder() {
    guard !isMovingHistory, !isEditing, let standard = HistoryFolder.standard else { return }
    askToMoveHistory(to: standard)
  }

  private func askToMoveHistory(to folder: HistoryFolder) {
    guard let current = history.folder,
      folder.url.standardizedFileURL.path != current.url.standardizedFileURL.path
    else { return }
    if folder.isChosen, let service = folder.cloudService,
      !confirm(
        tr("这个文件夹看起来会被 \(service) 同步", "\(service) seems to sync this folder"),
        tr(
          "截图没有加密，会随它上传。仍然存到这里吗？\n\(folder.path)",
          "The screenshots are not encrypted and would be uploaded. Keep them here anyway?\n\(folder.path)"),
        button: tr("仍然存到这里", "Keep Here"))
    {
      return
    }
    // The drive may have come back while the user was choosing.
    history.sync()
    if history.isLost,
      !confirm(
        tr("现在找不到原来的位置", "The current folder can't be found"),
        tr(
          "里面的截图没法一起搬走，会留在那里。仍然换到新位置吗？\n\(current.path)",
          "The screenshots in it can't move along and stay there. Change the location anyway?\n\(current.path)"),
        button: tr("仍然更换", "Change Anyway"))
    {
      return
    }
    Task { await moveHistory(to: folder) }
  }

  /// Cancel is the default.
  private func confirm(_ title: String, _ text: String, button: String) -> Bool {
    let alert = NSAlert()
    alert.alertStyle = .warning
    alert.messageText = title
    alert.informativeText = text
    alert.addButton(withTitle: tr("取消", "Cancel"))
    alert.addButton(withTitle: button)
    NSApp.activate(ignoringOtherApps: true)
    return alert.runModal() == .alertSecondButtonReturn
  }

  func moveHistory(to folder: HistoryFolder) async {
    guard !isMovingHistory else { return }
    isMovingHistory = true
    defer { isMovingHistory = false }
    if history.isLost { history.leaveLostFolder() }
    showFeedback(tr("正在搬移历史截图…", "Moving the history…"), duration: .seconds(600))
    let (originals, old) = (history.originals, history.folder?.url)
    do {
      let copies = try await Task.detached(priority: .userInitiated) {
        try HistoryCopies(of: originals, from: old, to: folder)
      }.value
      let (found, left) = try history.move(to: copies) { $0.store(in: userDefaults) }
      // Joining another history must not delete anything.
      if found > 0, history.items.count > history.limit.count {
        setHistoryLimit(.fitting(history.items.count))
      }
      if left > 0 {
        showError(tr(
          "保存位置已更换，但原位置有 \(left) 张没能删掉。",
          "The location was changed, but some files in the old folder couldn't be deleted (\(left))."))
      } else if found > 0 {
        showFeedback(tr(
          "保存位置已更换，并入了那里原有的 \(found) 张",
          "Location changed. Screenshots already there: \(found)"), duration: .seconds(6))
      } else {
        showFeedback(tr("截图仓库的保存位置已更换", "Library location changed"), duration: .seconds(4))
      }
    } catch HistoryMoveError.same {
      showFeedback(tr("截图已经在这个位置", "The screenshots are already there"))
    } catch {
      let reason = error.localizedDescription
      showError(tr(
        "没能换到新位置，截图还在原处。\(reason)",
        "Couldn't change the location. The screenshots are still in the old one. \(reason)"))
    }
  }

  func saveToDesktop(_ item: ScreenshotItem) {
    guard savingItemID == nil else {
      showError(tr("请等待当前图片保存完成。", "Wait for the current image to finish saving."))
      return
    }

    let pngData = item.pngData
    guard !pngData.isEmpty else {
      showError(tr("无法读取这张截图。", "Couldn't read this screenshot."))
      return
    }

    savingItemID = item.id
    status = { tr("正在保存到桌面…", "Saving to the desktop…") }
    statusIsError = false

    exportTask = Task { [weak self] in
      guard let self else { return }
      defer {
        savingItemID = nil
        exportTask = nil
      }

      do {
        let destination = try await desktopExportService.savePNG(
          pngData,
          capturedAt: item.capturedAt
        )
        guard !Task.isCancelled else { return }
        showFeedback(tr(
          "已保存：\(destination.lastPathComponent)",
          "Saved: \(destination.lastPathComponent)"))
      } catch is CancellationError {
        return
      } catch {
        showError(tr(
          "无法保存到桌面：\(error.localizedDescription)",
          "Couldn't save to the desktop: \(error.localizedDescription)"))
      }
    }
  }

  func copyRecognizedText(_ item: ScreenshotItem) {
    if let cached = item.recognizedText {
      copyTextAndReport(cached)
      return
    }

    guard recognizingItemID == nil else {
      showError(tr("请等待当前文字识别完成。", "Wait for the current text recognition to finish."))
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
    status = { tr("正在识别文字…", "Recognizing text…") }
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

  /// The files are gone for good, so it asks first.
  func askToClearHistory() {
    guard !isEditing else { return }
    history.sync()
    guard !history.isLost else {
      showError(tr(
        "现在找不到截图的保存位置，没法清空。请接上硬盘后再试。",
        "The folder with the screenshots can't be found, so they can't be deleted. Connect the drive and try again."))
      return
    }
    let count = history.items.count
    guard count > 0 else { return }
    let alert = NSAlert()
    alert.alertStyle = .warning
    alert.messageText = tr(
      "要删除全部 \(count) 张历史截图吗？", "Delete all screenshots in the history (\(count))?")
    alert.informativeText = tr("删除后无法恢复。", "This can't be undone.")
    alert.addButton(withTitle: tr("取消", "Cancel"))
    alert.addButton(withTitle: tr("全部删除", "Delete All")).hasDestructiveAction = true
    NSApp.activate(ignoringOtherApps: true)
    if alert.runModal() == .alertSecondButtonReturn { clearHistory() }
  }

  func clearHistory() {
    history.clear()
    showFeedback(tr("已清空历史", "History cleared"))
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
      showFeedback(tr("快捷键已更新", "Shortcut updated"))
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

  func setLanguage(_ newLanguage: AppLanguage) {
    userDefaults.set(newLanguage.rawValue, forKey: AppLanguage.preferenceKey)
    AppLanguage.current = newLanguage
    // Describes a rejected change, already put into words.
    shortcutError = nil
    language = newLanguage
  }

  func setFeature(_ feature: EditorFeature, isVisible: Bool) {
    var hidden = hiddenFeatures
    if isVisible {
      hidden.remove(feature)
    } else {
      hidden.insert(feature)
    }
    setHiddenFeatures(hidden)
  }

  func showAllFeatures() {
    setHiddenFeatures([])
  }

  private func setHiddenFeatures(_ hidden: Set<EditorFeature>) {
    EditorFeature.store(hidden, in: userDefaults)
    EditorFeature.hidden = hidden
    hiddenFeatures = hidden
  }

  func setLaunchAtLogin(_ enabled: Bool) {
    do {
      try loginItemService.setEnabled(enabled)
      refreshLoginItemStatus()
      showFeedback(
        enabled
          ? tr("已启用登录时启动", "Launch at login is on")
          : tr("已关闭登录时启动", "Launch at login is off"))
    } catch {
      refreshLoginItemStatus()
      showError(tr(
        "无法更新登录项：\(error.localizedDescription)",
        "Couldn't change the login item: \(error.localizedDescription)"))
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
      showFeedback(tr("当前已是默认设置", "Already using the default settings"))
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
      showFeedback(tr("已恢复默认设置", "Default settings restored"))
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
      showFeedback(tr("快捷键已启用", "Shortcuts are active"))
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

  /// Restarting closes the pinned screenshots and any open editor or long
  /// capture, so an automatic update may only happen while there is nothing to
  /// lose. The history stays, except for what could not be written.
  private var canRestartSilently: Bool {
    !hasWorkToLose && !NSApp.isActive && !LibraryWindow.shared.isOpen
  }

  var hasWorkToLose: Bool {
    history.hasUnsavedItems || isMovingHistory || pinCount > 0 || isCapturing || isEditing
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
      showError(tr("无法把识别结果写入剪贴板。", "Couldn't copy the recognized text to the clipboard."))
      return
    }
    showFeedback(tr("已复制 \(text.count) 个字符", "Characters copied: \(text.count)"))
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
    _ message: @autoclosure @escaping () -> String,
    duration: Duration = .seconds(2)
  ) {
    feedbackTask?.cancel()
    status = message
    statusIsError = false
    canOpenPermissionSettings = false
    feedbackTask = Task { [weak self] in
      try? await Task.sleep(for: duration)
      guard !Task.isCancelled else { return }
      self?.status = { tr("就绪", "Ready") }
    }
  }

  private func showError(_ message: @autoclosure @escaping () -> String) {
    feedbackTask?.cancel()
    status = message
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
    status = { tr("正在编辑截图", "Editing screenshot") }
    statusIsError = false
    canOpenPermissionSettings = false
  }

  func editorDidCancelSession() {
    guard isEditing else { return }
    isEditing = false
    showFeedback(tr("已取消截图编辑", "Editing canceled"))
  }

  func editorDidRequestCommit(_ output: EditorOutput) -> EditorCommitResult {
    commit(output, feedback: nil) {
      clipboardService.copyImage(pngData: output.pngData)
        ? nil
        : tr(
          "截图成功，但无法写入剪贴板。",
          "The screenshot was taken but couldn't be copied to the clipboard.")
    }
  }

  func editorDidRequestPin(_ output: EditorOutput, frame: CGRect?) -> EditorCommitResult {
    commit(output, feedback: tr("已贴到屏幕上", "Pinned to the screen")) {
      pinService.pin(
        pngData: output.pngData,
        capturedAt: output.target.capturedAt,
        frame: frame
      ) ? nil : tr("无法读取这张截图。", "Couldn't read this screenshot.")
    }
  }

  func editorDidRequestWindow(pngData: Data, capturedAt: Date) -> EditorCommitResult {
    let item = history.insert(pngData: pngData, capturedAt: capturedAt)
    isEditing = false
    // Even if the window fails to open, the image is safe in the history.
    openPreview(item)
    return .accepted
  }

  func recordingDidChange(_ phase: RecordingPhase) {
    feedbackTask?.cancel()
    isEditing = false
    isRecording = false
    isRecordingPaused = false
    switch phase {
    case .choosing:
      status = { tr("选择要录的内容", "Choosing what to record") }
      statusIsError = false
      canOpenPermissionSettings = false
    case .recording(let isPaused):
      isRecording = true
      isRecordingPaused = isPaused
      status = {
        isPaused
          ? tr("录屏已暂停", "Recording paused") : tr("正在录屏", "Recording the screen")
      }
      statusIsError = false
    case .saving:
      isRecording = true
      status = { tr("正在保存录屏…", "Saving the recording…") }
    case .saved(let fileName):
      flashMenuBarIcon()
      showFeedback(tr("已保存：\(fileName)", "Saved: \(fileName)"))
    case .failed(let message):
      showError(message)
    case .canceled:
      showFeedback(tr("已取消录屏", "Recording canceled"), duration: .milliseconds(800))
    }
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
      let item = history.insert(pngData: output.pngData, capturedAt: capturedAt)
      flashMenuBarIcon()
      isEditing = false
      if history.isOnDisk, !item.isSaved {
        let isLost = history.isLost
        showError(
          isLost
            ? tr(
              "找不到截图仓库的保存位置，这张没能存进去。接上硬盘后会补存，在那之前退出会丢失。",
              "The screenshot library's folder can't be found. Connect the drive to save this screenshot. Until then, it is lost if you quit.")
            : tr(
              "截图没能存进历史文件夹，可能是磁盘满了。退出后会丢失。",
              "The screenshot couldn't be written to the history folder. The disk may be full. It is gone when you quit."))
      } else {
        showFeedback(feedback ?? tr("已复制截图", "Screenshot copied"))
      }
      return .accepted
    case .historyItem(let id, _, let sourceRevision):
      guard let item = history.item(id: id), item.imageRevision == sourceRevision else {
        return .rejected(message: tr(
          "原历史截图已不存在。",
          "The original screenshot is no longer in the history."))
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
        return .rejected(message: tr(
          "原历史截图已不存在。",
          "The original screenshot is no longer in the history."))
      }
      isEditing = false
      showFeedback(feedback ?? tr("已复制并更新截图", "Screenshot updated and copied"))
      return .accepted
    }
  }
}
