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
    restarted.forgetMissing()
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
  }

  func testTheMenuListsAtMostFive() {
    XCTAssertEqual(MenuBarContentView.listed(of: 3, screenHeight: 1000), 3)
    XCTAssertEqual(MenuBarContentView.listed(of: 100, screenHeight: 1440), 5)
    XCTAssertEqual(MenuBarContentView.listed(of: 100, screenHeight: 900), 5)
    XCTAssertEqual(MenuBarContentView.listed(of: 100, screenHeight: 800), 4)
    XCTAssertEqual(MenuBarContentView.listed(of: 100, screenHeight: 400), 1)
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
