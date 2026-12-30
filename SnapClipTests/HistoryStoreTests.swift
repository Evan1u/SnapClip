import AppKit
import XCTest

@testable import SnapClip

@MainActor
final class HistoryStoreTests: XCTestCase {
  private var folder: URL!

  override func setUp() async throws {
    folder = FileManager.default.temporaryDirectory
      .appendingPathComponent("SnapClipHistory-\(UUID().uuidString)")
  }

  override func tearDown() async throws {
    try? FileManager.default.removeItem(at: folder)
  }

  private var fileCount: Int {
    (try? FileManager.default.contentsOfDirectory(atPath: folder.path).count) ?? 0
  }

  func testKeepsAsManyAsWanted() {
    let store = HistoryStore(folder: folder)
    for index in 0..<25 { store.insert(pngData: Data([UInt8(index)])) }
    XCTAssertEqual(store.items.map(\.pngData), (5..<25).reversed().map { Data([UInt8($0)]) })
    XCTAssertEqual(fileCount, 20)

    store.limit = .unlimited
    for index in 25..<55 { store.insert(pngData: Data([UInt8(index)])) }
    XCTAssertEqual(fileCount, 50)

    store.limit = .twenty
    XCTAssertEqual(store.items.count, 50, "a lower limit waits for the next screenshot")
    store.insert(pngData: Data([99]))
    XCTAssertEqual(store.items.count, 20)
    XCTAssertEqual(fileCount, 20)
  }

  func testScreenshotsSurviveARestart() throws {
    let capturedAt = Date(timeIntervalSince1970: 1_798_601_907.25)
    let store = HistoryStore(folder: folder)
    for index in 1...5 { store.insert(pngData: Data([UInt8(index)]), capturedAt: capturedAt) }
    // One that is in memory, and one that is only on the disk.
    for index in [1, 4] {
      XCTAssertTrue(
        store.commitEditorOutput(
          id: store.items[index].id, expectedImageRevision: 0, pngData: Data([9, UInt8(index)]),
          contentChanged: true, ocrCache: .clear))
    }
    XCTAssertFalse(store.hasUnsavedItems)
    XCTAssertEqual(store.byteCount, 7)
    try Data([0]).write(to: folder.appendingPathComponent("notes.png"))

    let restarted = HistoryStore(folder: folder)
    let expected = [Data([5]), Data([9, 1]), Data([3]), Data([2]), Data([9, 4])]
    XCTAssertEqual(restarted.items.map(\.pngData), expected)
    XCTAssertEqual(restarted.items.map(\.id), store.items.map(\.id))
    XCTAssertEqual(restarted.items.map(\.capturedAt), Array(repeating: capturedAt, count: 5))
    XCTAssertEqual(restarted.byteCount, 7)

    try FileManager.default.removeItem(at: try XCTUnwrap(restarted.items[2].file))
    restarted.sync()
    XCTAssertEqual(restarted.items.count, 4)
    restarted.clear()
    XCTAssertEqual(fileCount, 1, "other files are left alone")
  }

  func testOnlyTheUserCanOpenTheFolder() throws {
    HistoryStore(folder: folder).insert(pngData: Data([1]))
    let attributes = try FileManager.default.attributesOfItem(atPath: folder.path)
    XCTAssertEqual(attributes[.posixPermissions] as? Int, 0o700)
  }

  func testScreenshotsStayInMemoryWhenTheDiskFails() throws {
    try Data([0]).write(to: folder)
    let store = HistoryStore(folder: folder, limit: .unlimited)
    for index in 0..<30 { store.insert(pngData: Data([UInt8(index)])) }
    XCTAssertTrue(store.hasUnsavedItems)
    XCTAssertEqual(store.items.count, HistoryStore.unsavedCapacity)
    XCTAssertEqual(store.items.first?.pngData, Data([29]))
    XCTAssertEqual(store.byteCount, 0)

    try FileManager.default.removeItem(at: folder)
    store.insert(pngData: Data([77]))
    XCTAssertFalse(store.hasUnsavedItems, "all are written once it works again")
    XCTAssertEqual(fileCount, HistoryStore.unsavedCapacity + 1)
    XCTAssertEqual(HistoryStore(folder: folder).items.map(\.id), store.items.map(\.id))
  }

  // MARK: Another folder

  private func anotherFolder() -> HistoryFolder {
    let url = folder.appendingPathExtension("other")
    addTeardownBlock { try? FileManager.default.removeItem(at: url) }
    return HistoryFolder(url: url, isChosen: true)
  }

  private func count(_ folder: HistoryFolder) -> Int {
    (try? FileManager.default.contentsOfDirectory(atPath: folder.url.path).count) ?? 0
  }

  private func bytes(_ store: HistoryStore) -> [UInt8] { store.items.flatMap(\.pngData) }

  @discardableResult
  private func move(_ store: HistoryStore, to folder: HistoryFolder) throws -> (found: Int, left: Int) {
    try store.move(
      to: HistoryCopies(of: store.originals, from: store.folder?.url, to: folder)) { _ in }
  }

  func testMovesToAnotherFolder() throws {
    let other = anotherFolder()
    let store = HistoryStore(folder: folder)
    for index in 1...5 { store.insert(pngData: Data([UInt8(index)])) }
    try Data([0]).write(to: folder.appendingPathComponent("mine.txt"))
    let ids = store.items.map(\.id)

    let copies = try HistoryCopies(of: store.originals, from: folder, to: other)
    XCTAssertEqual([fileCount, count(other)], [6, 5], "nothing is deleted yet")
    // The history goes on meanwhile.
    store.insert(pngData: Data([6]))
    XCTAssertTrue(
      store.commitEditorOutput(
        id: ids[2], expectedImageRevision: 0, pngData: Data([33]), contentChanged: true,
        ocrCache: .clear))
    try FileManager.default.removeItem(at: try XCTUnwrap(store.item(id: ids[4])?.file))
    let result = try store.move(to: copies) { XCTAssertEqual($0, other) }

    XCTAssertEqual([result.found, result.left], [0, 0])
    XCTAssertEqual(bytes(store), [6, 5, 4, 33, 2])
    XCTAssertEqual([fileCount, count(other)], [1, 5])
    XCTAssertEqual(store.folder, other)
    store.insert(pngData: Data([7]))
    XCTAssertEqual(bytes(HistoryStore(in: other)), [7, 6, 5, 4, 33, 2])
  }

  func testAFailedMoveChangesNothing() throws {
    let other = anotherFolder()
    let store = HistoryStore(folder: folder)
    for index in 1...5 { store.insert(pngData: Data([UInt8(index)])) }

    var originals = store.originals
    let unreadable = HistoryFile(in: folder, number: 1, capturedAt: Date(), id: UUID())
    try FileManager.default.createDirectory(at: unreadable.url, withIntermediateDirectories: false)
    originals.append(.init(id: unreadable.id, revision: 0, file: unreadable))
    XCTAssertThrowsError(try HistoryCopies(of: originals, from: folder, to: other))
    XCTAssertFalse(FileManager.default.fileExists(atPath: other.url.path))
    try FileManager.default.removeItem(at: unreadable.url)

    try Data([0]).write(to: other.url)
    XCTAssertThrowsError(try move(store, to: other))
    try FileManager.default.removeItem(at: other.url)
    // The same folder under another name.
    try FileManager.default.createSymbolicLink(at: other.url, withDestinationURL: folder)
    XCTAssertThrowsError(try move(store, to: other)) {
      XCTAssertEqual($0 as? HistoryMoveError, .same)
    }
    XCTAssertEqual(bytes(store), [5, 4, 3, 2, 1])
    XCTAssertEqual(fileCount, 5)
  }

  func testJoinsAnEarlierHistory() throws {
    let other = anotherFolder()
    let store = HistoryStore(folder: folder)
    let first = store.insert(pngData: Data([1]))
    let second = store.insert(pngData: Data([2]))
    try other.create()
    // The same picture, an older state of one, an old one, and the user's own.
    func place(_ item: ScreenshotItem, _ byte: UInt8) throws {
      let name = try XCTUnwrap(item.file).lastPathComponent
      try Data([byte]).write(to: other.url.appendingPathComponent(name))
    }
    try place(first, 1)
    try place(second, 9)
    let old = HistoryFile(in: other.url, number: 7, capturedAt: Date(), id: UUID())
    try Data([7]).write(to: old.url)
    try Data([0]).write(to: other.url.appendingPathComponent("mine.png"))

    XCTAssertEqual(try move(store, to: other).found, 2)
    XCTAssertEqual(Set(bytes(store)), [1, 2, 7, 9])
    XCTAssertEqual(store.items.last?.id, old.id)
    XCTAssertEqual([fileCount, count(other)], [0, 5])
    store.clear()
    XCTAssertEqual(count(other), 1)
  }

  func testWaitsForADrive() throws {
    let drive = HistoryFolder(url: folder, isChosen: true)
    let away = anotherFolder().url
    try drive.create()
    let store = HistoryStore(in: drive)
    for index in 0..<20 { store.insert(pngData: Data([UInt8(index)])) }
    try FileManager.default.moveItem(at: folder, to: away)
    store.sync()
    XCTAssertTrue(store.isLost)
    XCTAssertEqual(store.items.count, 20)
    store.insert(pngData: Data([50]))
    store.insert(pngData: Data([51]))
    XCTAssertTrue(store.hasUnsavedItems)
    XCTAssertEqual(store.items.count, 22, "nothing is trimmed")
    XCTAssertFalse(FileManager.default.fileExists(atPath: folder.path), "nor created again")
    XCTAssertTrue(HistoryStore(in: drive).isLost)
    XCTAssertThrowsError(try move(store, to: anotherFolder()))
    XCTAssertEqual(store.items.count, 22)

    try FileManager.default.moveItem(at: away, to: folder)
    store.sync()
    XCTAssertFalse(store.isLost || store.hasUnsavedItems)
    XCTAssertEqual(bytes(store).prefix(3), [51, 50, 19])
    XCTAssertEqual(fileCount, 22)
  }

  func testLeavesALostFolder() throws {
    let drive = HistoryFolder(url: folder, isChosen: true)
    try drive.create()
    let store = HistoryStore(in: drive)
    for index in 0..<5 { store.insert(pngData: Data([UInt8(index)])) }
    let away = folder.appendingPathExtension("away")
    try FileManager.default.moveItem(at: folder, to: away)
    defer { try? FileManager.default.removeItem(at: away) }
    store.insert(pngData: Data([9]))

    let other = anotherFolder()
    store.leaveLostFolder()
    try move(store, to: other)
    XCTAssertEqual(store.items.first?.pngData, Data([9]))
    XCTAssertFalse(store.hasUnsavedItems)
    XCTAssertEqual(count(other), store.items.count)
    XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: away.path).count, 5)
  }

  func testPicksAPlace() throws {
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    try Data().write(to: folder.appendingPathComponent(".DS_Store"))
    XCTAssertEqual(HistoryFolder.place(in: folder), folder)
    try Data().write(to: folder.appendingPathComponent("mine.png"))
    XCTAssertEqual(HistoryFolder.place(in: folder).lastPathComponent, "SnapClip")
    try Data().write(to: HistoryFile(in: folder, number: 7, capturedAt: Date(), id: UUID()).url)
    XCTAssertEqual(HistoryFolder.place(in: folder), folder)

    func cloud(_ path: String) -> String? {
      HistoryFolder(url: URL(fileURLWithPath: path), isChosen: true).cloudService
    }
    XCTAssertEqual(cloud("/a/Library/Mobile Documents/com~apple~CloudDocs/x"), "iCloud")
    XCTAssertEqual(cloud("/a/Library/CloudStorage/OneDrive-Work/x"), "OneDrive")
    XCTAssertEqual(cloud("/a/Dropbox/x"), "Dropbox")
    XCTAssertNil(cloud("/a/Pictures/SnapClip"))
    XCTAssertEqual(HistoryLimit.fitting(20), .twenty)
    XCTAssertEqual(HistoryLimit.fitting(21), .fifty)
    XCTAssertEqual(HistoryLimit.fitting(201), .unlimited)
  }

  func testTheMenuListsAtMostFive() {
    XCTAssertEqual(MenuBarContentView.listed(of: 3, screenHeight: 1000), 3)
    XCTAssertEqual(MenuBarContentView.listed(of: 100, screenHeight: 1440), 5)
    XCTAssertEqual(MenuBarContentView.listed(of: 100, screenHeight: 900), 5)
    XCTAssertEqual(MenuBarContentView.listed(of: 100, screenHeight: 800), 4)
    XCTAssertEqual(MenuBarContentView.listed(of: 100, screenHeight: 400), 1)
  }

  private func solidPNG(width: Int, height: Int) throws -> Data {
    let context = try XCTUnwrap(
      CGContext(
        data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
        space: CGColorSpace(name: CGColorSpace.sRGB)!,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
    context.setFillColor(CGColor(srgbRed: 0, green: 0.5, blue: 1, alpha: 1))
    context.fill(CGRect(x: 0, y: 0, width: width, height: height))
    return try CaptureImage(cgImage: try XCTUnwrap(context.makeImage()), pointScale: 1).pngData()
  }

  func testCopiedPictureCanBePastedInBothFormats() throws {
    let pasteboard = NSPasteboard.withUniqueName()
    defer { pasteboard.releaseGlobally() }
    let png = try solidPNG(width: 60, height: 40)
    XCTAssertTrue(SystemClipboardService(pasteboard: pasteboard).copyImage(pngData: png))
    XCTAssertEqual(pasteboard.data(forType: .png), png)
    // Made only now, after the service is gone.
    let tiff = try XCTUnwrap(pasteboard.data(forType: .tiff))
    XCTAssertEqual(NSBitmapImageRep(data: tiff)?.pixelsWide, 60)
    XCTAssertFalse(
      SystemClipboardService(pasteboard: pasteboard).copyImage(pngData: Data("no".utf8)))
  }

  func testClosedEditorFreesItsPictureAndPassesItOnUnchanged() async throws {
    final class Delegate: EditorSessionDelegate {
      var outputs: [EditorOutput] = []
      func editorDidBeginSession() {}
      func editorDidCancelSession() {}
      func editorDidRequestCommit(_ output: EditorOutput) -> EditorCommitResult {
        outputs.append(output)
        return .accepted
      }
      func editorDidRequestPin(_ output: EditorOutput, frame: CGRect?) -> EditorCommitResult {
        .accepted
      }
      func editorDidRequestWindow(pngData: Data, capturedAt: Date) -> EditorCommitResult {
        .accepted
      }
    }
    func canvas(in view: NSView?) -> EditorCanvasView? {
      view as? EditorCanvasView ?? view?.subviews.lazy.compactMap { canvas(in: $0) }.first
    }
    let editor = EditorWindowController()
    let delegate = Delegate()
    editor.sessionDelegate = delegate
    let png = try solidPNG(width: 300, height: 200)

    for round in 1...2 {
      try editor.presentHistoryItem(ScreenshotItem(pngData: png))
      let window = try XCTUnwrap(
        NSApp.windows.first { $0.isVisible && canvas(in: $0.contentView) != nil })
      func held(_ name: String) -> Any? {
        Mirror(reflecting: editor).children.first { $0.label == name }?.value
      }
      try XCTUnwrap(held("core") as? EditorSessionCore).confirm()
      for _ in 0..<200 where delegate.outputs.count < round || canvas(in: window.contentView) != nil {
        try await Task.sleep(for: .milliseconds(20))
      }
      XCTAssertEqual(delegate.outputs.count, round)
      XCTAssertEqual(delegate.outputs.last?.pngData, png)
      XCTAssertEqual(delegate.outputs.last?.contentChanged, false)
      XCTAssertFalse(editor.isPresenting)
      // XCTest's autorelease pool keeps the views themselves alive.
      XCTAssertFalse(window.isVisible)
      XCTAssertNil(canvas(in: window.contentView), "the canvas holds the decoded picture")
      for name in ["window", "workspace", "core"] {
        XCTAssertEqual(try String(describing: XCTUnwrap(held(name))), "nil", "\(name) is kept")
      }
    }
    editor.shutdown()
  }

  func testThumbnailsFillTheirFrame() throws {
    // Red on top, blue below.
    func picture(_ width: Int, _ height: Int) throws -> Data {
      let context = try XCTUnwrap(
        CGContext(
          data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
          space: CGColorSpace(name: CGColorSpace.sRGB)!,
          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
      context.setFillColor(CGColor(srgbRed: 0, green: 0, blue: 1, alpha: 1))
      context.fill(CGRect(x: 0, y: 0, width: width, height: height))
      context.setFillColor(CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 1))
      context.fill(CGRect(x: 0, y: height / 2, width: width, height: height / 2))
      return try CaptureImage(cgImage: try XCTUnwrap(context.makeImage()), pointScale: 1).pngData()
    }
    let size = CGSize(width: 224, height: 140)
    let wide = try XCTUnwrap(ThumbnailDecoder.image(from: picture(1600, 1000), filling: size))
    XCTAssertEqual([wide.width, wide.height], [224, 140])
    let tall = try XCTUnwrap(ThumbnailDecoder.image(from: picture(500, 6000), filling: size))
    XCTAssertEqual([tall.width, tall.height], [224, 140])
    let bottom = try XCTUnwrap(
      NSBitmapImageRep(cgImage: tall).colorAt(x: 100, y: 130)?.usingColorSpace(.sRGB))
    XCTAssertGreaterThan(bottom.redComponent, 0.9, "the top of a long screenshot")
    XCTAssertNil(ThumbnailDecoder.image(from: Data([1]), filling: size))
  }

  func testOCRUpdateDoesNotReorderItems() {
    let store = HistoryStore()
    let older = store.insert(pngData: Data([1]))
    let newer = store.insert(pngData: Data([2]))

    store.markRecognizing(id: older.id, expectedImageRevision: 0)
    store.storeRecognizedText("hello", id: older.id, expectedImageRevision: 0)

    XCTAssertEqual(store.items.map(\.id), [newer.id, older.id])
    XCTAssertEqual(store.item(id: older.id)?.recognizedText, "hello")
    XCTAssertEqual(store.item(id: older.id)?.ocrState, .completed)
  }

  func testCommitEditorOutputReplacesPNGAndBumpsImageRevision() {
    let store = HistoryStore()
    let item = store.insert(pngData: Data([1]))

    let result = store.commitEditorOutput(
      id: item.id,
      expectedImageRevision: 0,
      pngData: Data([2]),
      contentChanged: true,
      ocrCache: .clear
    )

    XCTAssertTrue(result)
    XCTAssertEqual(store.item(id: item.id)?.pngData, Data([2]))
    XCTAssertEqual(store.item(id: item.id)?.imageRevision, 1)
    XCTAssertEqual(store.item(id: item.id)?.ocrState, .idle)
  }

  func testCommitEditorOutputPreserveRequiresUnchangedContent() {
    let store = HistoryStore()
    let item = store.insert(pngData: Data([1]))

    let rejected = store.commitEditorOutput(
      id: item.id,
      expectedImageRevision: 0,
      pngData: Data([2]),
      contentChanged: true,
      ocrCache: .preserve
    )
    XCTAssertFalse(rejected)

    let accepted = store.commitEditorOutput(
      id: item.id,
      expectedImageRevision: 0,
      pngData: Data([1]),
      contentChanged: false,
      ocrCache: .preserve
    )
    XCTAssertTrue(accepted)
    XCTAssertEqual(store.item(id: item.id)?.imageRevision, 0)
  }

  func testStaleRevisionIsRejectedForCommitAndOCRWrites() {
    let store = HistoryStore()
    let item = store.insert(pngData: Data([1]))

    XCTAssertFalse(
      store.commitEditorOutput(
        id: item.id,
        expectedImageRevision: 1,
        pngData: Data([2]),
        contentChanged: true,
        ocrCache: .clear
      )
    )
    XCTAssertFalse(store.markRecognizing(id: item.id, expectedImageRevision: 1))
    XCTAssertFalse(
      store.storeRecognizedText("late", id: item.id, expectedImageRevision: 1)
    )
  }

  func testClearRemovesAllItems() {
    let store = HistoryStore()
    store.insert(pngData: Data([1]))
    store.insert(pngData: Data([2]))

    store.clear()

    XCTAssertTrue(store.items.isEmpty)
  }
}
