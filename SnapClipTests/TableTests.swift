import AppKit
import SwiftUI
import XCTest

@testable import SnapClip

private struct StubTableService: TableRecognizing {
  let table: RecognizedTable?
  var delay = Duration.zero

  func recognizeTable(in pngData: Data) async throws -> RecognizedTable? {
    try await Task.sleep(for: delay)
    return table
  }
}

private struct StubRenderer: ScreenshotRendering {
  func render(
    source: CGImage, cropRect: CGRect, annotations: [EditorAnnotation]
  ) async throws -> Data { try CaptureImage(cgImage: source, pointScale: 1).pngData() }
}

@MainActor
private final class TableClipboardSpy: ClipboardServing {
  private(set) var html: String?
  private(set) var text: String?

  func copyImage(pngData: Data) -> Bool { true }

  func copyText(_ text: String) -> Bool {
    (html, self.text) = (nil, text)
    return true
  }

  func copyTable(html: String, text: String) -> Bool {
    (self.html, self.text) = (html, text)
    return true
  }
}

/// The pictures and results in fixtures/tables are shared with Windows.
@MainActor
final class TableTests: XCTestCase {
  private static let folder = URL(fileURLWithPath: #filePath)
    .deletingLastPathComponent().deletingLastPathComponent()
    .appendingPathComponent("fixtures/tables")

  override func setUp() {
    AppLanguage.current = .chinese
  }

  private func json(_ name: String) throws -> [String: Any] {
    let data = try Data(contentsOf: Self.folder.appendingPathComponent(name + ".json"))
    return try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
  }

  /// What the picture shows, with the system's own reading mistakes, which are
  /// listed by text or by "row,column".
  private func expectedRows(_ name: String, misread: [String: Any]) throws -> [[String]]? {
    let base = String(name.split(separator: "@")[0])
    let mistakes = misread[name] as? [String: String] ?? [:]
    let rows = try json("expected")[base] as? [[String]]
    return rows?.enumerated().map { row, cells in
      cells.enumerated().map { mistakes["\(row),\($0)"] ?? mistakes[$1] ?? $1 }
    }
  }

  func testRebuildsTablesFromRecordedResults() throws {
    let file = try json("mac")
    let misread = try XCTUnwrap(file["misread"] as? [String: Any])
    let pictures = try XCTUnwrap(file["words"] as? [String: [[Any]]])
    XCTAssertGreaterThan(pictures.count, 12)
    for (name, found) in pictures {
      let expected = try expectedRows(name, misread: misread)
      let words = found.map { word in
        let box = word[1...4].map { ($0 as! NSNumber).doubleValue }
        return OCRWord(
          text: word[0] as! String,
          rect: CGRect(x: box[0], y: box[1], width: box[2], height: box[3]),
          line: word[5] as! Int
        )
      }
      XCTAssertEqual(TableExtractor.extract(words)?.rows, expected, name)
      XCTAssertEqual(TableExtractor.extract(words.reversed())?.rows, expected, name)
    }
  }

  /// Runs Vision itself. Its versions differ in single characters, so only the
  /// rows, the columns and the plain numbers have to be right.
  func testReadsThePictures() throws {
    let expected = try json("expected")
    for (name, value) in expected {
      let data = try Data(contentsOf: Self.folder.appendingPathComponent(name + ".png"))
      let table = try VisionTableService.readTable(in: data)
      guard let rows = value as? [[String]] else {
        XCTAssertNil(table, name)
        continue
      }
      let found = try XCTUnwrap(table, name).rows
      print("DISPUTED \(name): \(table?.disputed.sorted { $0[0] < $1[0] } ?? [])")
      XCTAssertEqual(found.map(\.count), rows.map(\.count), name)
      guard found.map(\.count) == rows.map(\.count) else { continue }
      for (row, cells) in rows.enumerated() {
        for (column, text) in cells.enumerated() where found[row][column] != text {
          print("MISREAD \(name) \(row),\(column): \(text) -> \(found[row][column])")
          XCTAssertNil(
            text.range(of: "^[-+(]?[0-9][0-9,.%)]*$", options: .regularExpression),
            "\(name): \(text) was read as \(found[row][column])")
        }
      }
    }
  }

  func testMarksCellsThatWereReadDifferently() {
    let first = RecognizedTable(
      rows: [["Name", "Rate"], ["MaryAnn", "28.54%"], ["1月2月", ""]], isUncertain: false)
    let second = RecognizedTable(
      rows: [["Name", "Rate"], ["Mary Ann", "2854%"], ["1月", "2月"]], isUncertain: false)
    let checked = first.checked(against: second)
    XCTAssertEqual(checked.rows, [["Name", "Rate"], ["Mary Ann", "28.54%"], ["1月2月", ""]])
    XCTAssertEqual(checked.disputed, [[1, 1]])
    XCTAssertEqual(first.checked(against: nil), first)
  }

  func testWritesTheSharedExamples() throws {
    let file = try json("export")
    let rows = try XCTUnwrap(file["rows"] as? [[String]])
    let marked = { (marks: [[Bool]]) in
      zip(rows.joined(), marks.joined()).filter(\.1).map(\.0)
    }
    XCTAssertEqual(marked(TableExport.textCells(rows)), file["text"] as? [String])
    XCTAssertEqual(marked(TableExport.doubtfulCells(rows)), file["doubtful"] as? [String])
    XCTAssertEqual(rows.joined().filter(TableExport.isFormula), file["formula"] as? [String])
    XCTAssertEqual(
      TableExport.tsv(rows).components(separatedBy: "\n"), file["tsv"] as? [String])
    XCTAssertEqual(
      TableExport.markdown(rows).components(separatedBy: "\n"), file["markdown"] as? [String])
    XCTAssertEqual(
      TableExport.html(rows).replacingOccurrences(of: "</tr>", with: "</tr>\n")
        .components(separatedBy: "\n"),
      file["html"] as? [String])
  }

  func testCopiesTheTableAndForgetsItWithTheTool() async throws {
    let table = RecognizedTable(
      rows: [["编号", "公式"], ["007", "=1+1"]], isUncertain: false)
    let clipboard = TableClipboardSpy()
    let core = EditorSessionCore(
      canvas: EditorCanvasView(
        frame: CGRect(x: 0, y: 0, width: 400, height: 300),
        sourcePixelSize: CGSize(width: 464, height: 318),
        styleStore: EditorToolStyleStore()
      ),
      renderer: StubRenderer(),
      tableService: StubTableService(table: table),
      clipboardService: clipboard
    )
    var status = ""
    core.statusHandler = { message, _ in status = message }
    let data = try Data(contentsOf: Self.folder.appendingPathComponent("list.png"))
    try core.begin(
      pngData: data, pixelSize: CGSize(width: 464, height: 318), capturedAt: Date(),
      target: .newCapture(capturedAt: Date()), sourceRevision: 0, pointsToImageScale: 2)
    core.handleToolSelection(.ocr)
    for _ in 0..<200 where core.toolbarModel.tableSearch != .found(table) {
      try await Task.sleep(for: .milliseconds(10))
    }
    XCTAssertEqual(core.toolbarModel.tableSearch, .found(table))

    core.handleStyleAction(.copyTable)
    XCTAssertEqual(clipboard.html, TableExport.html(table.rows))
    XCTAssertEqual(clipboard.text, "编号\t公式\n007\t =1+1")
    XCTAssertEqual(status, "已复制表格，可以粘贴到 Excel；1 格像公式，前面加了空格")
    core.handleStyleAction(.copyTableAsMarkdown)
    XCTAssertNil(clipboard.html)
    XCTAssertEqual(clipboard.text, "| 编号 | 公式 |\n| --- | --- |\n| 007 | =1+1 |")

    core.handleToolSelection(.rectangle)
    XCTAssertEqual(core.toolbarModel.tableSearch, .none)
    core.handleStyleAction(.copyTable)
    XCTAssertNil(clipboard.html)
    core.shutdown()
  }

  func testPutsBothFormatsOnTheClipboard() {
    let pasteboard = NSPasteboard.withUniqueName()
    defer { pasteboard.releaseGlobally() }
    XCTAssertTrue(SystemClipboardService(pasteboard: pasteboard).copyTable(html: "<table></table>", text: "甲\t乙"))
    XCTAssertEqual(pasteboard.string(forType: .string), "甲\t乙")
    XCTAssertEqual(pasteboard.string(forType: .tabularText), "甲\t乙")
    XCTAssertEqual(
      pasteboard.string(forType: .html), "<meta charset=\"utf-8\"><table></table>")
  }

  func testPanelStaysOffThePictureAndWhereItIsDragged() async throws {
    let rows = [["编号", "数量"], ["007", "3"], ["008", "4"]]
    let canvas = EditorCanvasView(
      frame: CGRect(x: 0, y: 0, width: 300, height: 200),
      sourcePixelSize: CGSize(width: 464, height: 318), styleStore: EditorToolStyleStore())
    let screen = try XCTUnwrap(NSScreen.main).frame
    let window = NSWindow(
      contentRect: CGRect(x: screen.midX - 150, y: screen.midY, width: 300, height: 200),
      styleMask: .borderless, backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = canvas
    window.orderFrontRegardless()
    defer { window.orderOut(nil) }
    let core = EditorSessionCore(
      canvas: canvas,
      renderer: StubRenderer(),
      tableService: StubTableService(table: RecognizedTable(rows: rows, isUncertain: false)),
      clipboardService: TableClipboardSpy())
    let data = try Data(contentsOf: Self.folder.appendingPathComponent("list.png"))
    try core.begin(
      pngData: data, pixelSize: CGSize(width: 464, height: 318), capturedAt: Date(),
      target: .newCapture(capturedAt: Date()), sourceRevision: 0, pointsToImageScale: 2)

    core.handleToolSelection(.ocr)
    XCTAssertNil(core.toolbarModel.styleMenuPresentedTool)
    let first = try XCTUnwrap(core.recognitionPanelFrame)
    XCTAssertFalse(first.intersects(window.frame))
    for _ in 0..<200 where core.recognitionPanelFrame?.width != 500 {
      try await Task.sleep(for: .milliseconds(10))
    }
    let found = try XCTUnwrap(core.recognitionPanelFrame)
    XCTAssertEqual(found.width, 500)
    XCTAssertFalse(found.intersects(window.frame))

    // After a drag it only changes its size.
    let panel = try XCTUnwrap(window.childWindows?.first)
    panel.setFrameOrigin(CGPoint(x: found.minX + 30, y: found.minY + 20))
    core.toolbarModel.tableSearch = .none
    for _ in 0..<200 where core.recognitionPanelFrame?.width == 500 {
      try await Task.sleep(for: .milliseconds(10))
    }
    let moved = try XCTUnwrap(core.recognitionPanelFrame)
    XCTAssertEqual(moved.minX, found.minX + 30)
    XCTAssertEqual(moved.maxY, found.maxY + 20)

    core.handleToolSelection(.rectangle)
    XCTAssertNil(core.recognitionPanelFrame)
    XCTAssertEqual(window.childWindows?.count ?? 0, 0)
    core.handleToolSelection(.ocr)
    XCTAssertNotNil(core.recognitionPanelFrame)
    core.shutdown()
    XCTAssertNil(core.recognitionPanelFrame)
  }

  func testPanelStaysOffThePictureWhenTheTableAppearsLater() async throws {
    let rows = Array(repeating: ["编号", "数量"], count: 8)
    let canvas = EditorCanvasView(
      frame: CGRect(x: 0, y: 0, width: 300, height: 200),
      sourcePixelSize: CGSize(width: 464, height: 318), styleStore: EditorToolStyleStore())
    let screen = try XCTUnwrap(NSScreen.main).visibleFrame
    // At the lower edge, with the toolbar above.
    let window = NSWindow(
      contentRect: CGRect(x: screen.midX - 150, y: screen.minY + 10, width: 300, height: 200),
      styleMask: .borderless, backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = canvas
    window.orderFrontRegardless()
    defer { window.orderOut(nil) }
    let toolbar = CGRect(
      x: window.frame.midX - 380, y: window.frame.maxY + 12, width: 760, height: 56)
    let core = EditorSessionCore(
      canvas: canvas,
      renderer: StubRenderer(),
      tableService: StubTableService(
        table: RecognizedTable(rows: rows, isUncertain: false), delay: .milliseconds(600)),
      clipboardService: TableClipboardSpy())
    core.toolbarFrameProvider = { toolbar }
    let data = try Data(contentsOf: Self.folder.appendingPathComponent("list.png"))
    try core.begin(
      pngData: data, pixelSize: CGSize(width: 464, height: 318), capturedAt: Date(),
      target: .newCapture(capturedAt: Date()), sourceRevision: 0, pointsToImageScale: 2)
    core.handleToolSelection(.ocr)
    for _ in 0..<300 where core.recognitionPanelFrame?.width != 500 {
      try await Task.sleep(for: .milliseconds(10))
    }
    // The window may have grown before it is placed again.
    try await Task.sleep(for: .milliseconds(100))
    let panel = try XCTUnwrap(core.recognitionPanelFrame)
    XCTAssertEqual(panel.width, 500)
    XCTAssertFalse(panel.intersects(window.frame))
    XCTAssertFalse(panel.intersects(toolbar))
    core.shutdown()
  }

  func testPanelFitsTheTable() throws {
    let rows = try XCTUnwrap(json("expected")["codes"] as? [[String]])
    let model = EditorToolbarViewModel(
      model: EditorToolbarModel(
        tool: .ocr, canUndo: false, isFrozen: false, isSaving: false, hasCropDraft: false))
    model.tableSearch = .found(RecognizedTable(rows: rows, isUncertain: false))
    let host = NSHostingView(
      rootView: RecognitionPanelView(viewModel: model, onAction: { _ in }, onClose: {}))
    host.frame = CGRect(origin: .zero, size: host.fittingSize)
    XCTAssertEqual(host.frame.width, 500)
    XCTAssertGreaterThan(host.frame.height, 200)
    guard let directory = ProcessInfo.processInfo.environment["SNAPCLIP_SHOT_DIR"] else { return }
    let window = NSWindow(
      contentRect: host.frame, styleMask: .borderless, backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = host
    host.layoutSubtreeIfNeeded()
    RunLoop.current.run(until: Date().addingTimeInterval(0.3))
    let bitmap = try XCTUnwrap(host.bitmapImageRepForCachingDisplay(in: host.bounds))
    host.cacheDisplay(in: host.bounds, to: bitmap)
    let png = try XCTUnwrap(bitmap.representation(using: .png, properties: [:]))
    try png.write(to: URL(fileURLWithPath: directory).appendingPathComponent("table-panel.png"))
  }
}
