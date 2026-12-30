import Foundation
import XCTest

@testable import SnapClip

@MainActor
private final class StubClipboardService: ClipboardServing {
  var imageWriteSucceeds = true
  private(set) var copiedImages: [Data] = []
  private(set) var copiedTexts: [String] = []

  func copyImage(pngData: Data) -> Bool {
    copiedImages.append(pngData)
    return imageWriteSucceeds
  }

  func copyText(_ text: String) -> Bool {
    copiedTexts.append(text)
    return true
  }
}

private struct StubOCRService: OCRServing {
  func recognizeText(in pngData: Data) async throws -> String {
    "stub"
  }
}

@MainActor
private final class StubEditorController: ScreenshotEditing {
  var sessionDelegate: EditorSessionDelegate?
  private(set) var isPresenting = false

  func presentHistoryItem(_ item: ScreenshotItem) throws {
    isPresenting = true
    sessionDelegate?.editorDidBeginSession()
  }

  func discardActiveSession() {
    isPresenting = false
    sessionDelegate?.editorDidCancelSession()
  }

  func shutdown() {}
}

@MainActor
private final class StubCaptureSession: InPlaceCapturePresenting {
  var sessionDelegate: EditorSessionDelegate?
  private(set) var isPresenting = false
  private(set) var requestedModes: [CaptureMode] = []
  private(set) var soundEnabledValues: [Bool] = []

  let flowResult: CaptureFlowResult

  init(flowResult: CaptureFlowResult) {
    self.flowResult = flowResult
  }

  func begin(
    mode: CaptureMode,
    soundEnabled: Bool
  ) async throws -> CaptureFlowResult {
    requestedModes.append(mode)
    soundEnabledValues.append(soundEnabled)
    switch flowResult {
    case .editorOpened:
      isPresenting = true
      sessionDelegate?.editorDidBeginSession()
    case .recordingOptionsOpened:
      isPresenting = true
      sessionDelegate?.recordingDidChange(.choosing)
    case .cancelled:
      isPresenting = false
    }
    return flowResult
  }

  func finishRecording() -> Bool {
    guard isPresenting, flowResult == .recordingOptionsOpened else { return false }
    isPresenting = false
    sessionDelegate?.recordingDidChange(.saved(fileName: "a.mp4"))
    return true
  }

  func discardActiveSession() {
    isPresenting = false
    sessionDelegate?.editorDidCancelSession()
  }

  func shutdown() {
    discardActiveSession()
  }
}

@MainActor
private final class StubPinService: PinServing {
  var onCopy: ((Data) -> Bool)?
  var onSave: (@MainActor (Data, Date) async -> Bool)?
  var onCountChanged: ((Int) -> Void)?
  var succeeds = true
  private(set) var pins: [(data: Data, frame: CGRect?)] = []

  func pin(pngData: Data, capturedAt: Date, frame: CGRect?) -> Bool {
    guard succeeds else { return false }
    pins.append((pngData, frame))
    onCountChanged?(pins.count)
    return true
  }

  func closeAll() {
    pins.removeAll()
    onCountChanged?(0)
  }
}

private struct StubDesktopExportService: DesktopExportServing {
  let destination: URL
  var error: DesktopExportError?

  func savePNG(_ pngData: Data, capturedAt: Date) async throws -> URL {
    if let error {
      throw error
    }
    return destination
  }
}

@MainActor
private final class AuthorizedPermissionService: ScreenCapturePermissionServing {
  var isAuthorized = true

  func requestAuthorization() -> Bool { true }
  func openSystemSettings() {}
}

@MainActor
private final class DisabledLoginItemService: LoginItemServing {
  var status: LoginItemStatus { .disabled }

  func setEnabled(_ enabled: Bool) throws {}
  func openSystemSettings() {}
}

@MainActor
private final class StubHotKeyService: HotKeyServing {
  var accessibilityPermissionGranted = true
  var nextError: Error?
  private(set) var configurations: [[HotKeyAction: HotKeyShortcut]] = []

  func setActionHandler(_ handler: @escaping (HotKeyAction) -> Void) {}

  func reconfigure(_ newShortcuts: [HotKeyAction: HotKeyShortcut]) throws {
    if let nextError {
      self.nextError = nil
      throw nextError
    }
    configurations.append(newShortcuts)
  }

  func setRecordingMode(_ active: Bool) throws {}

  func requestAccessibilityPermission() -> Bool {
    accessibilityPermissionGranted
  }

  func openAccessibilitySettings() {}
  func stop() {}
}

@MainActor
final class AppModelTests: XCTestCase {
  override func setUp() async throws {
    AppLanguage.current = .chinese
  }

  func testChangingTheLanguageAppliesAtOnceAndIsStored() {
    let defaults = UserDefaults(suiteName: UUID().uuidString)!
    let model = makeModel(clipboard: StubClipboardService(), defaults: defaults)
    XCTAssertEqual(model.statusMessage, "就绪")

    model.setLanguage(.english)

    XCTAssertEqual(model.language, .english)
    XCTAssertEqual(model.statusMessage, "Ready")
    XCTAssertEqual(model.updater.statusText.contains("更新"), false)
    XCTAssertEqual(AppLanguage.stored(in: defaults), .english)
  }

  func testHiddenFeaturesApplyAtOnceAndAreStored() throws {
    let original = EditorFeature.hidden
    defer { EditorFeature.hidden = original }
    let suiteName = UUID().uuidString
    let defaults = try XCTUnwrap(UserDefaults(suiteName: suiteName))
    defer { defaults.removePersistentDomain(forName: suiteName) }
    let model = makeModel(clipboard: StubClipboardService(), defaults: defaults)
    XCTAssertEqual(model.hiddenFeatures, [])

    model.setFeature(.step, isVisible: false)
    model.setFeature(.pin, isVisible: false)
    model.setFeature(.step, isVisible: true)

    XCTAssertEqual(model.hiddenFeatures, [.pin])
    XCTAssertEqual(EditorFeature.hidden, [.pin])
    let restarted = makeModel(clipboard: StubClipboardService(), defaults: defaults)
    XCTAssertEqual(restarted.hiddenFeatures, [.pin])

    restarted.showAllFeatures()
    XCTAssertEqual(EditorFeature.stored(in: defaults), [])
  }

  func testTheHistoryLimitIsStored() throws {
    let suiteName = UUID().uuidString
    let defaults = try XCTUnwrap(UserDefaults(suiteName: suiteName))
    defer { defaults.removePersistentDomain(forName: suiteName) }
    let model = makeModel(clipboard: StubClipboardService(), defaults: defaults)
    XCTAssertEqual(model.historyLimit, .twenty)

    model.setHistoryLimit(.unlimited)
    XCTAssertEqual(model.history.limit, .unlimited)

    let restarted = makeModel(clipboard: StubClipboardService(), defaults: defaults)
    XCTAssertEqual(restarted.historyLimit, .unlimited)
    XCTAssertEqual(restarted.history.limit, .unlimited)
  }

  func testTheHistoryFolderIsStored() async throws {
    let suiteName = UUID().uuidString
    let defaults = try XCTUnwrap(UserDefaults(suiteName: suiteName))
    let root = FileManager.default.temporaryDirectory.appendingPathComponent(suiteName)
    defer {
      defaults.removePersistentDomain(forName: suiteName)
      try? FileManager.default.removeItem(at: root)
    }
    XCTAssertEqual(HistoryFolder.stored(in: defaults), HistoryFolder.standard)
    // An earlier history that is larger than the limit.
    let earlier = HistoryStore(folder: root.appendingPathComponent("new"), limit: .fifty)
    for _ in 0..<30 { earlier.insert(pngData: Data([1])) }
    let store = HistoryStore(folder: root.appendingPathComponent("old"))
    store.insert(pngData: Data([2]))
    let model = AppModel(history: store, userDefaults: defaults, showWhatsNew: nil)

    let folder = HistoryFolder(url: root.appendingPathComponent("new", isDirectory: true), isChosen: true)
    await model.moveHistory(to: folder)
    XCTAssertFalse(model.statusIsError || model.isMovingHistory)
    XCTAssertEqual(HistoryFolder.stored(in: defaults)?.url.path, folder.url.path)
    XCTAssertEqual(store.items.count, 31)
    XCTAssertEqual(model.historyLimit, .fifty, "joining must not delete anything")

    // A place that can't be used.
    let blocked = root.appendingPathComponent("file")
    try Data([0]).write(to: blocked)
    await model.moveHistory(to: HistoryFolder(url: blocked, isChosen: true))
    XCTAssertTrue(model.statusIsError)
    XCTAssertEqual(store.folder, folder)
    XCTAssertEqual(HistoryFolder.stored(in: defaults)?.url.path, folder.url.path)
  }

  func testSuccessfulCaptureOpensInPlaceEditingWithoutWriting() async {
    let clipboard = StubClipboardService()
    let model = makeModel(clipboard: clipboard)

    model.capture(.mainDisplay)
    await waitForCaptureToFinish(model)

    XCTAssertTrue(clipboard.copiedImages.isEmpty)
    XCTAssertTrue(model.history.items.isEmpty)
    XCTAssertTrue(model.isEditing)
  }

  func testNewCaptureCommitCopiesBeforeAddingToHistory() async {
    let data = Data([1, 2, 3])
    let clipboard = StubClipboardService()
    let model = makeModel(clipboard: clipboard)
    let capturedAt = Date(timeIntervalSince1970: 100)

    let result = model.editorDidRequestCommit(
      EditorOutput(
        target: .newCapture(capturedAt: capturedAt),
        pngData: data,
        contentChanged: true,
        ocrCache: .clear
      )
    )

    XCTAssertEqual(result, .accepted)
    XCTAssertEqual(clipboard.copiedImages, [data])
    XCTAssertEqual(model.history.items.map(\.pngData), [data])
  }

  func testPinAddsToHistoryWithoutTouchingTheClipboard() {
    let clipboard = StubClipboardService()
    let pins = StubPinService()
    let model = makeModel(clipboard: clipboard, pins: pins)
    let frame = CGRect(x: 10, y: 20, width: 30, height: 40)
    let output = EditorOutput(
      target: .newCapture(capturedAt: Date()),
      pngData: Data([1, 2]),
      contentChanged: true,
      ocrCache: .clear
    )

    XCTAssertEqual(model.editorDidRequestPin(output, frame: frame), .accepted)
    XCTAssertEqual(pins.pins.map(\.frame), [frame])
    XCTAssertEqual(model.history.items.map(\.pngData), [Data([1, 2])])
    XCTAssertTrue(clipboard.copiedImages.isEmpty)
    XCTAssertEqual(model.pinCount, 1)

    model.pin(model.history.items[0])
    XCTAssertEqual(model.pinCount, 2)
    XCTAssertEqual(model.history.items.count, 1)
    model.closeAllPins()
    XCTAssertEqual(model.pinCount, 0)
  }

  func testPinsAndRunningCapturesHoldBackAutomaticRestarts() async throws {
    let session = StubCaptureSession(flowResult: .editorOpened)
    let model = makeModel(clipboard: StubClipboardService(), captureSession: session)
    XCTAssertFalse(model.hasWorkToLose)

    let output = EditorOutput(
      target: .newCapture(capturedAt: Date()),
      pngData: Data([1]),
      contentChanged: true,
      ocrCache: .clear
    )
    XCTAssertEqual(model.editorDidRequestPin(output, frame: nil), .accepted)
    model.clearHistory()
    XCTAssertTrue(model.hasWorkToLose, "a pin is left")
    model.closeAllPins()
    XCTAssertFalse(model.hasWorkToLose)

    _ = try await session.begin(mode: .interactive, soundEnabled: false)
    XCTAssertTrue(model.hasWorkToLose, "a capture is open")
    session.discardActiveSession()
    XCTAssertFalse(model.hasWorkToLose)
  }

  func testWhatsNewIsToldOnceAfterAnUpdate() throws {
    let suite = "SnapClipTests.whatsNew"
    let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
    defaults.removePersistentDomain(forName: suite)
    defer { defaults.removePersistentDomain(forName: suite) }
    var shown = 0
    func launch() {
      let model = AppModel(
        captureSession: StubCaptureSession(flowResult: .cancelled),
        clipboardService: StubClipboardService(),
        loginItemService: DisabledLoginItemService(),
        userDefaults: defaults,
        showWhatsNew: { shown += 1 },
        hotKeyServiceFactory: { StubHotKeyService() })
      model.start()
      model.shutdown()
    }
    launch()
    XCTAssertEqual(shown, 0, "a new computer")
    // 2.2.1 and older did not store their version.
    defaults.removeObject(forKey: WhatsNew.preferenceKey)
    launch()
    launch()
    XCTAssertEqual(shown, 1)
    XCTAssertTrue(WhatsNew.isDue(seen: "2.2.99", isNewComputer: false))
    XCTAssertFalse(WhatsNew.isDue(seen: WhatsNew.version, isNewComputer: false))
    XCTAssertFalse(WhatsNew.isDue(seen: "2.10.0", isNewComputer: false))
  }

  func testTheCaptureShortcutEndsARecording() async throws {
    let session = StubCaptureSession(flowResult: .recordingOptionsOpened)
    let model = makeModel(clipboard: StubClipboardService(), captureSession: session)
    model.capture(.interactive)
    await waitForCaptureToFinish(model)
    XCTAssertFalse(model.isEditing)
    model.recordingDidChange(.recording(isPaused: true))
    XCTAssertTrue(model.isRecording)
    XCTAssertTrue(model.isRecordingPaused)
    XCTAssertTrue(model.hasWorkToLose)

    model.capture(.interactive)
    XCTAssertFalse(model.isRecording)
    XCTAssertFalse(model.isRecordingPaused)
    XCTAssertFalse(model.statusIsError)
    XCTAssertEqual(session.requestedModes, [.interactive], "no new capture was started")
    XCTAssertFalse(model.hasWorkToLose)
  }

  func testEditingALongCaptureKeepsItAndOpensTheWindow() {
    let clipboard = StubClipboardService()
    let editor = StubEditorController()
    let model = makeModel(clipboard: clipboard, editor: editor)
    let capturedAt = Date(timeIntervalSince1970: 100)

    XCTAssertEqual(
      model.editorDidRequestWindow(pngData: Data([5]), capturedAt: capturedAt), .accepted)
    XCTAssertTrue(editor.isPresenting)
    XCTAssertTrue(clipboard.copiedImages.isEmpty)
    XCTAssertEqual(model.history.items.map(\.pngData), [Data([5])])
    XCTAssertEqual(model.history.items.first?.capturedAt, capturedAt)
    XCTAssertTrue(model.isEditing)
  }

  func testFailedPinLeavesHistoryUntouched() {
    let pins = StubPinService()
    pins.succeeds = false
    let model = makeModel(clipboard: StubClipboardService(), pins: pins)
    let result = model.editorDidRequestPin(
      EditorOutput(
        target: .newCapture(capturedAt: Date()),
        pngData: Data([1]),
        contentChanged: true,
        ocrCache: .clear
      ),
      frame: nil
    )
    XCTAssertEqual(result, .rejected(message: "无法读取这张截图。"))
    XCTAssertTrue(model.history.items.isEmpty)
  }

  func testClipboardFailureDoesNotAddScreenshotToHistory() async {
    let clipboard = StubClipboardService()
    clipboard.imageWriteSucceeds = false
    let model = makeModel(clipboard: clipboard)

    let result = model.editorDidRequestCommit(
      EditorOutput(
        target: .newCapture(capturedAt: Date()),
        pngData: Data([7]),
        contentChanged: true,
        ocrCache: .clear
      )
    )

    XCTAssertEqual(result, .rejected(message: "截图成功，但无法写入剪贴板。"))
    XCTAssertTrue(model.history.items.isEmpty)
  }

  func testDesktopExportUsesReadableNameAndNeverOverwrites() async throws {
    let directory = FileManager.default.temporaryDirectory
      .appendingPathComponent(UUID().uuidString, isDirectory: true)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: directory) }

    let service = DesktopExportService(
      desktopDirectory: directory,
      timeZone: TimeZone(secondsFromGMT: 0)!
    )
    let capturedAt = Date(timeIntervalSince1970: 0)
    let firstData = Data([1, 2, 3])
    let secondData = Data([4, 5, 6])

    let firstURL = try await service.savePNG(firstData, capturedAt: capturedAt)
    let secondURL = try await service.savePNG(secondData, capturedAt: capturedAt)

    XCTAssertEqual(firstURL.lastPathComponent, "SnapClip 1970-01-01 00.00.00.png")
    XCTAssertEqual(secondURL.lastPathComponent, "SnapClip 1970-01-01 00.00.00 2.png")
    XCTAssertEqual(try Data(contentsOf: firstURL), firstData)
    XCTAssertEqual(try Data(contentsOf: secondURL), secondData)
  }

  func testDesktopExportSuccessReportsFinalFilename() async {
    let destination = URL(fileURLWithPath: "/Desktop/SnapClip 2026-08-23 16.05.30.png")
    let exporter = StubDesktopExportService(destination: destination)
    let model = makeModel(
      clipboard: StubClipboardService(),
      desktopExporter: exporter
    )

    model.saveToDesktop(ScreenshotItem(pngData: Data([1, 2, 3])))
    await waitForSaveToFinish(model)

    XCTAssertEqual(model.statusMessage, "已保存：SnapClip 2026-08-23 16.05.30.png")
    XCTAssertFalse(model.statusIsError)
  }

  func testDesktopExportFailureReportsError() async {
    let exporter = StubDesktopExportService(
      destination: URL(fileURLWithPath: "/Desktop/unused.png"),
      error: .desktopUnavailable
    )
    let model = makeModel(
      clipboard: StubClipboardService(),
      desktopExporter: exporter
    )

    model.saveToDesktop(ScreenshotItem(pngData: Data([1, 2, 3])))
    await waitForSaveToFinish(model)

    XCTAssertEqual(model.statusMessage, "无法保存到桌面：无法找到桌面文件夹。")
    XCTAssertTrue(model.statusIsError)
  }

  func testCancellationLeavesClipboardAndHistoryUntouched() async {
    let clipboard = StubClipboardService()
    let model = makeModel(cancelled: true, clipboard: clipboard)

    model.capture(.interactive)
    await waitForCaptureToFinish(model)

    XCTAssertTrue(clipboard.copiedImages.isEmpty)
    XCTAssertTrue(model.history.items.isEmpty)
  }

  func testLegacyDefaultShortcutsMigrateToSystemShortcuts() throws {
    let defaults = UserDefaults(suiteName: UUID().uuidString)!
    try store(.legacyInteractiveDefault, key: "interactiveShortcut", in: defaults)
    try store(.legacyMainDisplayDefault, key: "mainDisplayShortcut", in: defaults)

    let model = makeModel(
      clipboard: StubClipboardService(),
      defaults: defaults
    )

    XCTAssertEqual(model.interactiveShortcut, .interactiveDefault)
    XCTAssertEqual(model.mainDisplayShortcut, .mainDisplayDefault)
  }

  func testCustomShortcutIsNotOverwrittenByMigration() throws {
    let defaults = UserDefaults(suiteName: UUID().uuidString)!
    let custom = HotKeyShortcut(
      keyCode: 12,
      modifiers: HotKeyModifier.command | HotKeyModifier.option,
      keyLabel: "Q"
    )
    try store(custom, key: "interactiveShortcut", in: defaults)
    try store(.legacyMainDisplayDefault, key: "mainDisplayShortcut", in: defaults)

    let model = makeModel(
      clipboard: StubClipboardService(),
      defaults: defaults
    )

    XCTAssertEqual(model.interactiveShortcut, custom)
    XCTAssertEqual(model.mainDisplayShortcut, .legacyMainDisplayDefault)
  }

  func testRestoreDefaultsUpdatesRuntimeAndPreferences() throws {
    let defaults = UserDefaults(suiteName: UUID().uuidString)!
    defaults.set(2, forKey: "shortcutDefaultsVersion")
    defaults.set(false, forKey: "soundEnabled")
    let customInteractive = HotKeyShortcut(
      keyCode: 12,
      modifiers: HotKeyModifier.command | HotKeyModifier.option,
      keyLabel: "Q"
    )
    let customMain = HotKeyShortcut(
      keyCode: 13,
      modifiers: HotKeyModifier.command | HotKeyModifier.option,
      keyLabel: "W"
    )
    try store(customInteractive, key: "interactiveShortcut", in: defaults)
    try store(customMain, key: "mainDisplayShortcut", in: defaults)
    let hotKeys = StubHotKeyService()
    let model = makeModel(
      clipboard: StubClipboardService(),
      defaults: defaults,
      hotKeys: hotKeys
    )
    model.start()

    model.restoreDefaults()

    XCTAssertEqual(model.interactiveShortcut, .interactiveDefault)
    XCTAssertEqual(model.mainDisplayShortcut, .mainDisplayDefault)
    XCTAssertTrue(model.soundEnabled)
    XCTAssertEqual(hotKeys.configurations.last?[.interactiveCapture], .interactiveDefault)
    XCTAssertEqual(hotKeys.configurations.last?[.mainDisplayCapture], .mainDisplayDefault)
    XCTAssertEqual(model.statusMessage, "已恢复默认设置")
  }

  func testRestoreDefaultsReportsNoChange() {
    let hotKeys = StubHotKeyService()
    let model = makeModel(
      clipboard: StubClipboardService(),
      hotKeys: hotKeys
    )
    model.start()
    let configurationCount = hotKeys.configurations.count

    model.restoreDefaults()

    XCTAssertEqual(hotKeys.configurations.count, configurationCount)
    XCTAssertEqual(model.statusMessage, "当前已是默认设置")
  }

  func testRestoreDefaultsRetriesWhenDefaultShortcutsNeedPermission() {
    let hotKeys = StubHotKeyService()
    hotKeys.nextError = HotKeyRegistrationError.accessibilityPermissionRequired
    let model = makeModel(
      clipboard: StubClipboardService(),
      hotKeys: hotKeys
    )
    model.start()
    XCTAssertTrue(model.hotKeyPermissionRequired)

    model.restoreDefaults()

    XCTAssertFalse(model.hotKeyPermissionRequired)
    XCTAssertEqual(hotKeys.configurations.count, 1)
    XCTAssertEqual(model.statusMessage, "已恢复默认设置")
  }

  func testDuplicateShortcutReportsErrorOnTheEditedRow() {
    let hotKeys = StubHotKeyService()
    let model = makeModel(clipboard: StubClipboardService(), hotKeys: hotKeys)
    model.start()
    let configurationCount = hotKeys.configurations.count

    model.updateShortcut(.interactiveDefault, for: .mainDisplayCapture)

    XCTAssertEqual(model.shortcutError?.action, .mainDisplayCapture)
    XCTAssertEqual(
      model.shortcutError?.message,
      HotKeyRegistrationError.duplicateShortcut.localizedDescription
    )
    XCTAssertEqual(model.mainDisplayShortcut, .mainDisplayDefault)
    XCTAssertEqual(hotKeys.configurations.count, configurationCount)
    XCTAssertTrue(model.statusIsError)
  }

  func testSuccessfulShortcutChangeClearsRowError() {
    let model = makeModel(clipboard: StubClipboardService())
    model.start()
    model.updateShortcut(.interactiveDefault, for: .mainDisplayCapture)
    XCTAssertNotNil(model.shortcutError)

    let custom = HotKeyShortcut(
      keyCode: 13,
      modifiers: HotKeyModifier.command | HotKeyModifier.option,
      keyLabel: "W"
    )
    model.updateShortcut(custom, for: .mainDisplayCapture)

    XCTAssertNil(model.shortcutError)
    XCTAssertEqual(model.mainDisplayShortcut, custom)
  }

  func testPermissionFailureUsesNoticeInsteadOfRowError() {
    let hotKeys = StubHotKeyService()
    let model = makeModel(clipboard: StubClipboardService(), hotKeys: hotKeys)
    model.start()
    hotKeys.nextError = HotKeyRegistrationError.accessibilityPermissionRequired

    let custom = HotKeyShortcut(
      keyCode: 13,
      modifiers: HotKeyModifier.command | HotKeyModifier.option,
      keyLabel: "W"
    )
    model.updateShortcut(custom, for: .interactiveCapture)

    XCTAssertNil(model.shortcutError)
    XCTAssertTrue(model.hotKeyPermissionRequired)
  }

  func testRestoreDefaultsRollsBackWhenRegistrationFails() throws {
    let defaults = UserDefaults(suiteName: UUID().uuidString)!
    defaults.set(2, forKey: "shortcutDefaultsVersion")
    let customInteractive = HotKeyShortcut(
      keyCode: 12,
      modifiers: HotKeyModifier.command | HotKeyModifier.option,
      keyLabel: "Q"
    )
    let customMain = HotKeyShortcut(
      keyCode: 13,
      modifiers: HotKeyModifier.command | HotKeyModifier.option,
      keyLabel: "W"
    )
    try store(customInteractive, key: "interactiveShortcut", in: defaults)
    try store(customMain, key: "mainDisplayShortcut", in: defaults)
    let hotKeys = StubHotKeyService()
    let model = makeModel(
      clipboard: StubClipboardService(),
      defaults: defaults,
      hotKeys: hotKeys
    )
    model.start()
    hotKeys.nextError = HotKeyRegistrationError.registrationFailed(-9878)

    model.restoreDefaults()

    XCTAssertEqual(model.interactiveShortcut, customInteractive)
    XCTAssertEqual(model.mainDisplayShortcut, customMain)
    XCTAssertTrue(model.statusIsError)
  }

  private func makeModel(
    cancelled: Bool = false,
    clipboard: StubClipboardService,
    editor: (any ScreenshotEditing)? = nil,
    captureSession: StubCaptureSession? = nil,
    defaults: UserDefaults = UserDefaults(suiteName: UUID().uuidString)!,
    hotKeys: StubHotKeyService? = nil,
    pins: StubPinService? = nil,
    desktopExporter: any DesktopExportServing = StubDesktopExportService(
      destination: URL(fileURLWithPath: "/Desktop/SnapClip.png")
    )
  ) -> AppModel {
    let hotKeys = hotKeys ?? StubHotKeyService()
    let flowResult: CaptureFlowResult = cancelled ? .cancelled : .editorOpened
    return AppModel(
      captureSession: captureSession ?? StubCaptureSession(flowResult: flowResult),
      clipboardService: clipboard,
      desktopExportService: desktopExporter,
      ocrService: StubOCRService(),
      permissionService: AuthorizedPermissionService(),
      loginItemService: DisabledLoginItemService(),
      editorController: editor ?? StubEditorController(),
      pinService: pins ?? StubPinService(),
      userDefaults: defaults,
      hotKeyServiceFactory: { hotKeys }
    )
  }

  private func store(
    _ shortcut: HotKeyShortcut,
    key: String,
    in defaults: UserDefaults
  ) throws {
    defaults.set(try JSONEncoder().encode(shortcut), forKey: key)
  }

  private func waitForCaptureToFinish(_ model: AppModel) async {
    for _ in 0..<100 where model.isCapturing {
      try? await Task.sleep(for: .milliseconds(5))
    }
    XCTAssertFalse(model.isCapturing)
  }

  private func waitForSaveToFinish(_ model: AppModel) async {
    for _ in 0..<100 where model.savingItemID != nil {
      try? await Task.sleep(for: .milliseconds(5))
    }
    XCTAssertNil(model.savingItemID)
  }
}

final class PreviewAnalysisRequestGateTests: XCTestCase {
  func testNewRequestRejectsPreviousResult() {
    var gate = PreviewAnalysisRequestGate()
    let first = UUID()
    let second = UUID()

    gate.begin(id: first)
    gate.begin(id: second)

    XCTAssertFalse(gate.accepts(first))
    XCTAssertTrue(gate.accepts(second))
  }

  func testInvalidationRejectsCurrentResult() {
    var gate = PreviewAnalysisRequestGate()
    let request = gate.begin()

    gate.invalidate()

    XCTAssertFalse(gate.accepts(request))
    XCTAssertNil(gate.currentID)
  }
}
