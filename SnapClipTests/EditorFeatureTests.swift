import AppKit
import SwiftUI
import XCTest

@testable import SnapClip

@MainActor
final class EditorFeatureTests: XCTestCase {
  private var originalHidden: Set<EditorFeature> = []
  private var originalLanguage = AppLanguage.system

  override func setUp() async throws {
    originalHidden = EditorFeature.hidden
    originalLanguage = AppLanguage.current
    EditorFeature.hidden = []
  }

  override func tearDown() async throws {
    EditorFeature.hidden = originalHidden
    AppLanguage.current = originalLanguage
  }

  func testEveryFeatureIsListedOnceWithASymbol() {
    let listed = EditorFeature.drawing + EditorFeature.others
    XCTAssertEqual(listed.count, EditorFeature.allCases.count)
    XCTAssertEqual(Set(listed), Set(EditorFeature.allCases))
    for feature in listed {
      XCTAssertNotNil(
        NSImage(systemSymbolName: feature.symbol, accessibilityDescription: nil), feature.symbol)
    }
  }

  func testRemembersWhatIsHidden() throws {
    let suiteName = "EditorFeatureTests.\(UUID().uuidString)"
    let defaults = try XCTUnwrap(UserDefaults(suiteName: suiteName))
    defer { defaults.removePersistentDomain(forName: suiteName) }

    XCTAssertEqual(EditorFeature.stored(in: defaults), [])
    EditorFeature.store([.step, .pin], in: defaults)
    XCTAssertEqual(EditorFeature.stored(in: defaults), [.step, .pin])
    defaults.set(["pin", "from a later version"], forKey: EditorFeature.preferenceKey)
    XCTAssertEqual(EditorFeature.stored(in: defaults), [.pin])
  }

  func testTheBarOffersOnlyVisibleKinds() {
    XCTAssertEqual(CaptureKind.visibleCases, CaptureKind.allCases)
    EditorFeature.hidden = [.longCapture, .ocr]
    XCTAssertEqual(CaptureKind.visibleCases, [.screenshot, .recording])
    EditorFeature.hidden.insert(.recording)
    XCTAssertEqual(CaptureKind.visibleCases, [.screenshot])
  }

  func testTheToolbarShrinks() throws {
    func width(_ hidden: Set<EditorFeature>) throws -> CGFloat {
      let view = EditorToolbarView(
        viewModel: EditorToolbarViewModel(
          model: EditorToolbarModel(
            tool: .selection, canUndo: true, isFrozen: false, isSaving: false,
            hasCropDraft: false, showsLongCapture: true, canLongCapture: true,
            hiddenFeatures: hidden)),
        onSelectTool: { _ in }, onUndo: {}, onLongCapture: {}, onPin: {},
        onSaveToDesktop: {}, onCancel: {}, onConfirm: {}, onStyleAction: { _ in },
        onPresentColorPanel: { _, _, _, _ in })
      try render(view, name: "toolbar-hidden-\(hidden.count)")
      return NSHostingView(rootView: view).fittingSize.width
    }
    let full = try width([])
    // A button is 38 wide with a gap of 2, a divider 7 with a gap of 2.
    XCTAssertEqual(try width([.step, .crop]), full - 2 * 40, accuracy: 0.5)
    XCTAssertEqual(
      try width([.ocr, .translate, .qrCode, .longCapture, .pin]), full - 5 * 40 - 9, accuracy: 0.5)
    XCTAssertEqual(try width([.recording]), full, accuracy: 0.5)
    XCTAssertEqual(try width(Set(EditorFeature.allCases)), full - 16 * 40 - 9, accuracy: 0.5)
  }

  func testKeysOfHiddenFeaturesDoNothing() throws {
    let size = CGSize(width: 200, height: 100)
    let bitmap = try XCTUnwrap(
      NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: 200, pixelsHigh: 100, bitsPerSample: 8,
        samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
        bytesPerRow: 0, bitsPerPixel: 0))
    let canvas = EditorCanvasView(
      frame: CGRect(origin: .zero, size: size), sourcePixelSize: size,
      styleStore: EditorToolStyleStore())
    let core = EditorSessionCore(canvas: canvas)
    var longCaptures = 0
    core.onLongCaptureStart = { longCaptures += 1 }
    try core.begin(
      pngData: try XCTUnwrap(bitmap.representation(using: .png, properties: [:])),
      pixelSize: size, capturedAt: Date(), target: .newCapture(capturedAt: Date()),
      sourceRevision: 0, pointsToImageScale: 1)

    func press(_ key: String) throws -> Bool {
      core.handleToolbarShortcut(
        try XCTUnwrap(
          NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: 0,
            context: nil, characters: key, charactersIgnoringModifiers: key, isARepeat: false,
            keyCode: 0)))
    }

    EditorFeature.hidden = [.step, .longCapture, .pin]
    for key in ["n", "l", "p"] { XCTAssertFalse(try press(key), key) }
    XCTAssertEqual(canvas.interactionState.activeTool, .selection)
    XCTAssertEqual(longCaptures, 0)

    EditorFeature.hidden = []
    XCTAssertTrue(try press("n"))
    XCTAssertEqual(canvas.interactionState.activeTool, .step)
  }

  func testDrawsTheSettings() throws {
    for language in [AppLanguage.chinese, .english] {
      AppLanguage.current = language
      try render(
        FeatureSettings(hidden: [.step, .qrCode], onChange: { _, _ in }, onShowAll: {})
          .padding(28)
          .frame(width: 543)
          .background(SnapClipDesign.background(for: .light)),
        name: "settings-features-\(language)")
    }
  }

  func testDrawsTheHistory() throws {
    let folder = FileManager.default.temporaryDirectory
      .appendingPathComponent("SnapClipHistory-\(UUID().uuidString)")
    defer { try? FileManager.default.removeItem(at: folder) }
    let store = HistoryStore(folder: folder)
    let desktop = "/System/Library/CoreServices/DefaultDesktop.heic"
    let source = NSImage(contentsOfFile: desktop) ?? NSImage(systemSymbolName: "photo", accessibilityDescription: nil)!
    let cgImage = try XCTUnwrap(source.cgImage(forProposedRect: nil, context: nil, hints: nil))
    for index in 0..<8 {
      let part = CGRect(
        x: cgImage.width / 16 * index, y: 0, width: cgImage.width / 2, height: cgImage.height / 2)
      store.insert(pngData: try CaptureImage(cgImage: try XCTUnwrap(cgImage.cropping(to: part)), pointScale: 1).pngData())
    }
    let suiteName = UUID().uuidString
    let defaults = try XCTUnwrap(UserDefaults(suiteName: suiteName))
    defer { defaults.removePersistentDomain(forName: suiteName) }
    let model = AppModel(
      // As after a restart: nothing is in memory.
      history: HistoryStore(folder: folder), userDefaults: defaults, showWhatsNew: nil)
    for language in [AppLanguage.chinese, .english] {
      AppLanguage.current = language
      try render(
        LibraryView(model: model) { _ in }.frame(width: 780, height: 620),
        name: "library-\(language)", after: 1.5)
      try render(MenuBarContentView(model: model), name: "menu-\(language)", after: 1)
      try render(
        HistorySettings(model: model).padding(28).frame(width: 543)
          .background(SnapClipDesign.background(for: .light)),
        name: "settings-history-\(language)")
      let lost = AppModel(
        history: HistoryStore(
          in: HistoryFolder(
            url: URL(fileURLWithPath: "/Volumes/Backup/Pictures/SnapClip"), isChosen: true)),
        userDefaults: defaults, showWhatsNew: nil)
      try render(MenuBarContentView(model: lost), name: "menu-lost-\(language)")
      try render(
        HistorySettings(model: lost).padding(28).frame(width: 543)
          .background(SnapClipDesign.background(for: .light)),
        name: "settings-lost-\(language)")
    }
  }

  private func render(_ view: some View, name: String, after delay: TimeInterval = 0.1) throws {
    let host = NSHostingView(rootView: view)
    host.frame = CGRect(origin: .zero, size: host.fittingSize)
    let window = NSWindow(
      contentRect: host.frame, styleMask: [.borderless], backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.appearance = NSAppearance(named: .aqua)
    window.contentView = host
    defer { window.close() }
    host.layoutSubtreeIfNeeded()
    RunLoop.main.run(until: Date().addingTimeInterval(delay))
    let bitmap = try XCTUnwrap(host.bitmapImageRepForCachingDisplay(in: host.bounds))
    host.cacheDisplay(in: host.bounds, to: bitmap)
    guard let directory = ProcessInfo.processInfo.environment["SNAPCLIP_SHOT_DIR"] else { return }
    let png = try XCTUnwrap(bitmap.representation(using: .png, properties: [:]))
    try png.write(to: URL(fileURLWithPath: directory).appendingPathComponent("\(name).png"))
  }
}
