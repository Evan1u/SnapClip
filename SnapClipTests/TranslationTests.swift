import AppKit
import Combine
import SwiftUI
import XCTest

@testable import SnapClip

private struct StubPassageReader: TextPassageReading {
  let passages: [TextPassage]

  func readPassages(in pngData: Data) async throws -> [TextPassage] { passages }
}

private struct PlainRenderer: ScreenshotRendering {
  func render(
    source: CGImage, cropRect: CGRect, annotations: [EditorAnnotation]
  ) async throws -> Data { try CaptureImage(cgImage: source, pointScale: 1).pngData() }
}

@MainActor
private final class TextClipboardSpy: ClipboardServing {
  private(set) var text: String?

  func copyImage(pngData: Data) -> Bool { true }

  func copyText(_ text: String) -> Bool {
    self.text = text
    return true
  }

  func copyTable(html: String, text: String) -> Bool { true }
}

@MainActor
private final class PanelSize: ObservableObject {
  @Published var height: CGFloat = 100
}

private struct ResizingView: View {
  @ObservedObject var size: PanelSize

  var body: some View { Color.clear.frame(width: 320, height: size.height) }
}

@MainActor
final class TranslationTests: XCTestCase {
  private static let folder = URL(fileURLWithPath: #filePath)
    .deletingLastPathComponent().deletingLastPathComponent()
    .appendingPathComponent("fixtures/tables")

  override func setUp() {
    AppLanguage.current = .chinese
  }

  /// Lines as (text, x, y, width), 20 pixels high in a picture of 1000 × 1000.
  private func passages(_ lines: [(String, CGFloat, CGFloat, CGFloat)]) -> [TextPassage] {
    TextPassages.make(
      from: lines.map { text, x, y, width in
        OCRLine(
          text: text,
          boundingBox: CGRect(
            x: x / 1000, y: 1 - (y + 20) / 1000, width: width / 1000, height: 0.02))
      },
      imageSize: CGSize(width: 1000, height: 1000))
  }

  func testJoinsWrappedLinesIntoParagraphs() {
    let result = passages([
      ("The quick brown fox jumps over the", 100, 100, 340),
      ("lazy dog and keeps running until", 100, 130, 320),
      ("night.", 100, 160, 60),
      ("A new paragraph starts after a gap.", 100, 220, 350),
    ])
    XCTAssertEqual(
      result.map(\.text),
      [
        "The quick brown fox jumps over the lazy dog and keeps running until night.",
        "A new paragraph starts after a gap.",
      ])
    XCTAssertEqual(result.map(\.row), [0, 1])
  }

  func testKeepsListsAndShortLinesApart() {
    let list = passages([
      ("1. Open the settings window and choose", 100, 100, 380),
      ("the language that you want", 124, 130, 260),
      ("2. Restart the application right away", 100, 160, 370),
      ("• Save", 100, 190, 60),
    ])
    XCTAssertEqual(
      list.map(\.text),
      [
        "1. Open the settings window and choose the language that you want",
        "2. Restart the application right away", "• Save",
      ])
    let menu = passages([
      ("Copy", 100, 100, 50), ("Paste", 100, 128, 55), ("Select All", 100, 156, 90),
    ])
    XCTAssertEqual(menu.map(\.text), ["Copy", "Paste", "Select All"])
  }

  func testKeepsColumnsApartAndInRows() {
    let result = passages([
      ("Name", 100, 100, 50), ("Status", 500, 102, 60),
      ("Export", 100, 160, 60), ("Done", 500, 160, 50),
    ])
    XCTAssertEqual(TextPassages.layout(result), "Name\tStatus\nExport\tDone")
  }

  func testKeepsCellsNextToWrappedTextInTheirRow() {
    let result = passages([
      ("1", 100, 115, 10), ("Exported files can't be opened in", 200, 100, 330),
      ("an older version", 200, 130, 160), ("Open", 700, 115, 50),
      ("2", 100, 190, 10), ("Blank page", 200, 190, 100), ("Done", 700, 190, 50),
    ])
    XCTAssertEqual(
      TextPassages.layout(result),
      "1\tExported files can't be opened in an older version\tOpen\n2\tBlank page\tDone")
  }

  func testReadsEnglishLetters() async throws {
    let lines = [
      "Photos and Videos", "If you forget your recovery password, nobody",
      "can restore your files.",
    ]
    let image = NSImage(size: CGSize(width: 460, height: 130), flipped: true) { rect in
      NSColor.white.setFill()
      rect.fill()
      for (index, line) in lines.enumerated() {
        (line as NSString).draw(
          at: CGPoint(x: 20, y: 15 + 32 * index),
          withAttributes: [.font: NSFont.systemFont(ofSize: 16), .foregroundColor: NSColor.black])
      }
      return true
    }
    let bitmap = try XCTUnwrap(image.tiffRepresentation.flatMap(NSBitmapImageRep.init(data:)))
    let png = try XCTUnwrap(bitmap.representation(using: .png, properties: [:]))
    let text = try await VisionOCRService().recognizeText(in: png)
    XCTAssertEqual(text, lines.joined(separator: "\n"))
  }

  func testReadsParagraphsFromPictures() async throws {
    func read(_ name: String) async throws -> [String] {
      let data = try Data(contentsOf: Self.folder.appendingPathComponent(name + ".png"))
      return try await VisionOCRService().readPassages(in: data).map(\.text)
    }
    let paragraphs = try await read("paragraph")
    XCTAssertEqual(paragraphs.count, 2, "\(paragraphs)")
    XCTAssertTrue(paragraphs[0].contains("整理工作"), paragraphs[0])
    let table = try await read("wrapped")
    XCTAssertTrue(table.contains { $0.contains("打不开") }, "\(table)")
    XCTAssertTrue(table.contains("登录页偶尔空白"), "\(table)")
    let chat = try await read("chat")
    XCTAssertEqual(chat.count, 6, "\(chat)")
  }

  func testPicksTheDirection() {
    func direction(_ texts: String...) -> TranslationDirection {
      .automatic(for: texts.map { TextPassage(text: $0, row: 0) })
    }
    XCTAssertEqual(direction("今天上午我们讨论了 SnapClip 的计划"), .toEnglish)
    XCTAssertEqual(direction("The settings of 微信 are here"), .toChinese)
    XCTAssertTrue(TranslationDirection.toChinese.needsTranslation("Save changes"))
    XCTAssertFalse(TranslationDirection.toChinese.needsTranslation("A3-128 28.54%"))
    XCTAssertFalse(TranslationDirection.toChinese.needsTranslation("打开 Settings"))
    XCTAssertFalse(TranslationDirection.toEnglish.needsTranslation("Settings"))
  }

  func testWordsOnTheirOwnComeFromTheGlossary() {
    func passages(_ texts: String...) -> [TextPassage] {
      texts.enumerated().map { TextPassage(text: $1, row: $0) }
    }
    let job = TranslationJob(
      passages: passages("Back up automatically", "On", "Work on it", "42"),
      direction: .toChinese)
    XCTAssertEqual(job.pending, [0, 2])
    XCTAssertEqual(
      job.filled(with: ["自动备份。 每天", "继续"]).map(\.text), ["自动备份。每天", "开", "继续", "42"])
    let reversed = TranslationJob(passages: passages("状态", "收到"), direction: .toEnglish)
    XCTAssertEqual(reversed.pending, [])
    XCTAssertEqual(reversed.filled(with: []).map(\.text), ["Status", "Got it"])
  }

  func testTraditionalChineseHasItsOwnLanguage() {
    func source(_ text: String) -> Locale.Language {
      TranslationJob(passages: [TextPassage(text: text, row: 0)], direction: .toEnglish)
        .languages.source
    }
    XCTAssertEqual(source("這個檔案無法開啟，請聯絡管理員"), .init(identifier: "zh-Hant"))
    XCTAssertEqual(source("这个文件无法打开，请联系管理员"), .init(identifier: "zh-Hans"))
  }

  func testTranslatesCopiesAndForgets() async throws {
    let clipboard = TextClipboardSpy()
    let core = EditorSessionCore(
      canvas: EditorCanvasView(
        frame: CGRect(x: 0, y: 0, width: 400, height: 300),
        sourcePixelSize: CGSize(width: 464, height: 318),
        styleStore: EditorToolStyleStore()
      ),
      renderer: PlainRenderer(),
      passageReader: StubPassageReader(passages: [
        TextPassage(text: "Total amount", row: 0), TextPassage(text: "28.54", row: 0),
        TextPassage(text: "Save changes", row: 1),
      ]),
      clipboardService: clipboard
    )
    let data = try Data(contentsOf: Self.folder.appendingPathComponent("list.png"))
    try core.begin(
      pngData: data, pixelSize: CGSize(width: 464, height: 318), capturedAt: Date(),
      target: .newCapture(capturedAt: Date()), sourceRevision: 0, pointsToImageScale: 2)
    // The text panel translates on request, the tool of its own at once.
    core.handleToolSelection(.ocr)
    XCTAssertEqual(core.toolbarModel.translation, .none)
    core.handleStyleAction(.translate(nil))
    XCTAssertNotEqual(core.toolbarModel.translation, .none)
    core.handleToolSelection(.ocr)
    XCTAssertEqual(core.toolbarModel.translation, .none)
    core.handleToolSelection(.translate)
    XCTAssertNotEqual(core.toolbarModel.translation, .none)
    guard #available(macOS 15, *) else {
      guard case .failed = core.toolbarModel.translation else { return XCTFail("needs macOS 15") }
      return
    }
    for _ in 0..<200 where core.toolbarModel.translation.job == nil {
      try await Task.sleep(for: .milliseconds(10))
    }
    guard case .working(let job) = core.toolbarModel.translation else {
      return XCTFail("\(core.toolbarModel.translation)")
    }
    XCTAssertEqual(job.direction, .toChinese)
    XCTAssertEqual(job.pending, [0, 2])

    // An answer to an older request is ignored.
    core.handleStyleAction(.finishTranslation(UUID(), ["旧", "旧"]))
    XCTAssertEqual(core.toolbarModel.translation, .working(job))
    core.handleStyleAction(.finishTranslation(job.id, ["总金额", "保存更改"]))
    core.handleStyleAction(.copyTranslation)
    XCTAssertEqual(clipboard.text, "总金额\t28.54\n保存更改")

    core.handleStyleAction(.translate(.toEnglish))
    guard case .failed(_, let reversed?) = core.toolbarModel.translation else {
      return XCTFail("English needs no translation to English")
    }
    XCTAssertEqual(reversed.direction, .toEnglish)

    core.handleToolSelection(.rectangle)
    XCTAssertEqual(core.toolbarModel.translation, .none)
    core.shutdown()
  }

  func testToolbarGetsWiderWithItsButtons() async throws {
    let model = EditorToolbarViewModel(
      model: EditorToolbarModel(
        tool: .selection, canUndo: false, isFrozen: false, isSaving: false, hasCropDraft: false))
    let toolbar = NSHostingView(
      rootView: EditorToolbarView(
        viewModel: model, onSelectTool: { _ in }, onUndo: {}, onLongCapture: {}, onPin: {},
        onSaveToDesktop: {}, onCancel: {}, onConfirm: {}, onStyleAction: { _ in },
        onPresentColorPanel: { _, _, _, _ in }))
    let context = try XCTUnwrap(
      CGContext(
        data: nil, width: 8, height: 8, bitsPerComponent: 8, bytesPerRow: 0,
        space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
    let host = InPlaceEditorOverlayView(
      displaySnapshot: FrozenDisplaySnapshot(
        displayID: 1, frameInAppKitPoints: CGRect(x: 0, y: 0, width: 1280, height: 800),
        image: try CaptureImage(cgImage: XCTUnwrap(context.makeImage()), pointScale: 1)),
      selectionRectInDisplayPoints: CGRect(x: 400, y: 300, width: 300, height: 200),
      canvas: EditorCanvasView(
        frame: CGRect(x: 0, y: 0, width: 300, height: 200),
        sourcePixelSize: CGSize(width: 300, height: 200), styleStore: EditorToolStyleStore()),
      toolbarHost: toolbar)
    host.followWidth(of: model)
    let window = NSWindow(
      contentRect: CGRect(x: 0, y: 0, width: 1280, height: 800), styleMask: .borderless,
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = host
    host.layoutSubtreeIfNeeded()
    let width = toolbar.frame.width

    model.model.showsLongCapture = true
    for _ in 0..<100 where toolbar.frame.width == width {
      try await Task.sleep(for: .milliseconds(10))
      host.layoutSubtreeIfNeeded()
    }
    XCTAssertEqual(toolbar.frame.width, width + 40, accuracy: 0.5)
  }

  func testPanelStandsAloneWhileTranslating() async throws {
    let screen = try XCTUnwrap(NSScreen.main).frame
    let window = NSWindow(
      contentRect: CGRect(x: screen.midX - 150, y: screen.midY, width: 300, height: 200),
      styleMask: .borderless, backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.orderFrontRegardless()
    defer { window.orderOut(nil) }
    let changes = PassthroughSubject<Void, Never>()
    let controller = RecognitionPanelController()
    var isTranslating = false
    controller.show(
      Color.clear.frame(width: 320, height: 100), updatingWith: changes.eraseToAnyPublisher(),
      above: window, staysApart: { isTranslating },
      places: { (window.frame, .zero, screen) })
    let panel = try XCTUnwrap(window.childWindows?.first)
    let placed = panel.frame

    isTranslating = true
    changes.send()
    for _ in 0..<100 where panel.parent != nil { try await Task.sleep(for: .milliseconds(10)) }
    XCTAssertNil(panel.parent)
    XCTAssertTrue(panel.isVisible)

    // The system made room for its question.
    panel.setFrameOrigin(CGPoint(x: placed.minX, y: placed.minY + 60))
    isTranslating = false
    changes.send()
    for _ in 0..<100 where panel.parent == nil { try await Task.sleep(for: .milliseconds(10)) }
    XCTAssertEqual(panel.parent, window)
    XCTAssertEqual(panel.frame, placed)
    controller.close()
    XCTAssertFalse(panel.isVisible)
  }

  func testPanelGrowsWithoutCoveringThePicture() async throws {
    let screen = try XCTUnwrap(NSScreen.main).frame
    // There is room for the small panel below the picture, not for the large.
    let picture = CGRect(x: screen.midX - 150, y: screen.minY + 220, width: 300, height: 200)
    let window = NSWindow(
      contentRect: picture, styleMask: .borderless, backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.orderFrontRegardless()
    defer { window.orderOut(nil) }
    let changes = PassthroughSubject<Void, Never>()
    let controller = RecognitionPanelController()
    defer { controller.close() }
    let size = PanelSize()
    var isTranslating = false
    controller.show(
      ResizingView(size: size), updatingWith: changes.eraseToAnyPublisher(), above: window,
      staysApart: { isTranslating },
      places: { (picture, CGRect(x: picture.minX, y: picture.maxY + 12, width: 300, height: 56), screen) })
    let panel = try XCTUnwrap(window.childWindows?.first)

    isTranslating = true
    size.height = 160
    changes.send()
    for _ in 0..<100 where panel.parent != nil { try await Task.sleep(for: .milliseconds(10)) }
    isTranslating = false
    size.height = 340
    changes.send()
    for _ in 0..<100 where panel.parent == nil || panel.frame.height < 340 {
      try await Task.sleep(for: .milliseconds(10))
    }
    XCTAssertEqual(panel.frame.height, 340)
    XCTAssertFalse(panel.frame.intersects(picture), "\(panel.frame)")

    // A panel that was dragged stays where it is.
    let dragged = CGPoint(x: screen.minX + 40, y: screen.maxY - 60)
    panel.setFrameTopLeftPoint(dragged)
    isTranslating = true
    changes.send()
    for _ in 0..<100 where panel.parent != nil { try await Task.sleep(for: .milliseconds(10)) }
    isTranslating = false
    changes.send()
    for _ in 0..<100 where panel.parent == nil { try await Task.sleep(for: .milliseconds(10)) }
    XCTAssertEqual(CGPoint(x: panel.frame.minX, y: panel.frame.maxY), dragged)
  }

  func testPanelShowsTheTranslation() throws {
    let passages = (0..<30).map { TextPassage(text: "Line \($0) of the text", row: $0) }
    let job = TranslationJob(passages: passages, direction: .toChinese)
    let model = EditorToolbarViewModel(
      model: EditorToolbarModel(
        tool: .translate, canUndo: false, isFrozen: false, isSaving: false, hasCropDraft: false))
    func size(_ count: Int) -> CGSize {
      model.translation = .done(job, Array(passages.prefix(count)))
      return NSHostingView(
        rootView: RecognitionPanelView(
          viewModel: model, tool: .translate, onAction: { _ in }, onClose: {})
      ).fittingSize
    }
    XCTAssertEqual(size(2).width, 400)
    XCTAssertGreaterThan(size(5).height, size(2).height)
    // A long text scrolls.
    XCTAssertEqual(size(30).height, size(20).height)
  }
}
