import Combine
import Foundation

enum CaptureMode: Sendable {
  case interactive
  case mainDisplay
}

enum OCRState: Equatable, Sendable {
  case idle
  case recognizing
  case completed
  case failed(String)
}

struct ScreenshotItem: Identifiable, Equatable, Sendable {
  fileprivate(set) var id: UUID
  let capturedAt: Date
  /// Starts the name of its file; higher for newer ones.
  fileprivate var number: Int64 = 0
  var imageRevision: UInt64
  var recognizedText: String?
  var ocrState: OCRState
  /// Nothing if the picture could not be written to the history folder.
  fileprivate(set) var file: URL?
  fileprivate var cachedPNG: Data?
  fileprivate(set) var byteCount: Int

  init(
    id: UUID = UUID(),
    capturedAt: Date = Date(),
    pngData: Data,
    imageRevision: UInt64 = 0,
    recognizedText: String? = nil,
    ocrState: OCRState = .idle
  ) {
    self.init(id: id, capturedAt: capturedAt, file: nil, byteCount: pngData.count)
    cachedPNG = pngData
    self.imageRevision = imageRevision
    self.recognizedText = recognizedText
    self.ocrState = ocrState
  }

  fileprivate init(id: UUID, capturedAt: Date, file: URL?, byteCount: Int) {
    self.id = id
    self.capturedAt = capturedAt
    self.file = file
    self.byteCount = byteCount
    imageRevision = 0
    ocrState = .idle
  }

  var isSaved: Bool { file != nil }

  fileprivate func storedFile(in folder: URL) -> HistoryFile {
    HistoryFile(in: folder, number: number, capturedAt: capturedAt, id: id)
  }

  /// Read from the disk unless it is one of the newest. Empty if the file is gone.
  var pngData: Data { (try? readPNG()) ?? Data() }

  fileprivate func readPNG() throws -> Data {
    if let cachedPNG { return cachedPNG }
    guard let file else { throw CocoaError(.fileNoSuchFile) }
    return try Data(contentsOf: file)
  }
}

/// How many screenshots to keep.
enum HistoryLimit: Int, CaseIterable, Identifiable, Sendable {
  case twenty = 20
  case fifty = 50
  case hundred = 100
  case twoHundred = 200
  case unlimited = 0

  static let preferenceKey = "historyLimit"

  var id: Self { self }
  /// The lowest one that keeps this many.
  static func fitting(_ count: Int) -> HistoryLimit {
    allCases.first { $0.count >= count } ?? .unlimited
  }

  var title: String { self == .unlimited ? tr("不限", "All") : String(rawValue) }
  var count: Int { self == .unlimited ? .max : rawValue }

  static func stored(in userDefaults: UserDefaults) -> HistoryLimit {
    (userDefaults.object(forKey: preferenceKey) as? Int).flatMap(HistoryLimit.init) ?? .twenty
  }
}

/// Screenshots taken so far, newest first. The pictures are files in a folder
/// the user can choose and survive a restart; memory only holds the newest few.
/// The folder may be out of reach, such as on an unplugged drive.
@MainActor
final class HistoryStore: ObservableObject {
  /// The menu lists this many; all of them are in the library window.
  static let menuCapacity = 5
  /// Ready to be pasted or edited.
  static let memoryCapacity = 3
  /// How many may pile up in memory while the disk refuses them.
  static let unsavedCapacity = 20

  @Published private(set) var items: [ScreenshotItem] = []

  /// A lower limit takes effect with the next screenshot, so trying out
  /// numbers in the settings deletes nothing.
  var limit: HistoryLimit

  @Published private(set) var folder: HistoryFolder?
  /// The folder can't be read now. Its pictures stay listed.
  @Published private(set) var isLost = false
  /// The number that starts the name of the newest file.
  private var newestNumber: Int64 = 0

  /// Without a folder everything stays in memory.
  init(in folder: HistoryFolder?, limit: HistoryLimit = .twenty) {
    self.folder = folder
    self.limit = limit
    sync()
  }

  convenience init(folder: URL? = nil, limit: HistoryLimit = .twenty) {
    self.init(in: folder.map { HistoryFolder(url: $0, isChosen: false) }, limit: limit)
  }

  /// Catches up with the folder: forgets pictures that someone else deleted,
  /// finds those of a drive that is back, and saves what had to wait for it.
  func sync() {
    guard let folder else { return }
    let found: [HistoryFile]
    do {
      found = try HistoryFile.all(in: folder.url)
    } catch {
      let isMissing = !FileManager.default.fileExists(atPath: folder.url.path)
      guard isMissing, !folder.isChosen else {
        if !isLost { isLost = true }
        return
      }
      found = []
    }
    if isLost { isLost = false }
    let there = Set(found.map(\.url.lastPathComponent))
    var current = items.filter { item in
      item.file.map { there.contains($0.lastPathComponent) } ?? true
    }
    Self.merge(found, into: &current)
    newestNumber = max(newestNumber, current.first?.number ?? 0)
    saveWaiting(&current)
    Self.slim(&current)
    if current != items { items = current }
  }

  /// Adds the ones that are not listed yet.
  @discardableResult
  private static func merge(_ found: [HistoryFile], into items: inout [ScreenshotItem]) -> Int {
    let known = Set(items.map(\.id))
    let new = found.filter { !known.contains($0.id) }.map { file in
      var item = ScreenshotItem(
        id: file.id, capturedAt: file.capturedAt, file: file.url, byteCount: file.byteCount)
      item.number = file.number
      return item
    }
    guard !new.isEmpty else { return 0 }
    items = (items + new).sorted { $0.number > $1.number }
    return new.count
  }

  /// Writes the pictures that are only in memory, until one fails.
  private func saveWaiting(_ items: inout [ScreenshotItem]) {
    guard let folder, !isLost, items.contains(where: { !$0.isSaved }) else { return }
    if !folder.isChosen { try? folder.create() }
    for index in items.indices where !items[index].isSaved {
      let item = items[index]
      let url = item.storedFile(in: folder.url).url
      guard let png = item.cachedPNG, (try? png.write(to: url, options: .atomic)) != nil
      else { return }
      items[index].file = url
    }
  }

  private static func slim(_ items: inout [ScreenshotItem]) {
    for index in items.indices.dropFirst(memoryCapacity) where items[index].isSaved {
      items[index].cachedPNG = nil
    }
  }

  private func remove(_ item: ScreenshotItem) {
    if let file = item.file { try? FileManager.default.removeItem(at: file) }
  }

  /// Space taken on the disk.
  var byteCount: Int {
    items.reduce(0) { $0 + ($1.isSaved ? $1.byteCount : 0) }
  }

  var sizeText: String {
    byteCount == 0 ? "0 MB" : Int64(byteCount).formatted(.byteCount(style: .file))
  }

  /// Keeps files at all.
  var isOnDisk: Bool { folder != nil }

  /// Something would be lost by restarting.
  var hasUnsavedItems: Bool { items.contains { !$0.isSaved } }

  @discardableResult
  func insert(pngData: Data, capturedAt: Date = Date()) -> ScreenshotItem {
    sync()
    var item = ScreenshotItem(capturedAt: capturedAt, pngData: pngData)
    // On top even if the clock was set back.
    newestNumber = max(HistoryFile.milliseconds(Date()), newestNumber + 1)
    item.number = newestNumber
    var kept = [item] + items
    saveWaiting(&kept)
    // Files out of reach could not be deleted.
    if !isLost, kept.count > limit.count {
      kept[limit.count...].forEach(remove)
      kept.removeLast(kept.count - limit.count)
    }
    Self.slim(&kept)
    var unsaved = 0
    kept.removeAll {
      if !$0.isSaved { unsaved += 1 }
      return !$0.isSaved && unsaved > Self.unsavedCapacity
    }
    items = kept
    return kept[0]
  }

  func item(id: UUID) -> ScreenshotItem? {
    items.first { $0.id == id }
  }

  @discardableResult
  func commitEditorOutput(
    id: UUID,
    expectedImageRevision: UInt64,
    pngData: Data,
    contentChanged: Bool,
    ocrCache: OCRCacheDisposition
  ) -> Bool {
    guard let index = items.firstIndex(where: { $0.id == id }) else {
      return false
    }
    guard items[index].imageRevision == expectedImageRevision else {
      return false
    }

    switch ocrCache {
    case .preserve:
      guard !contentChanged else { return false }
    case .clear:
      items[index].recognizedText = nil
      items[index].ocrState = .idle
    case .replace(let text):
      let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
      guard !trimmed.isEmpty else { return false }
      items[index].recognizedText = trimmed
      items[index].ocrState = .completed
    }

    if contentChanged {
      var item = items[index]
      if let file = item.file, (try? pngData.write(to: file, options: .atomic)) == nil {
        remove(item)
        item.file = nil
      }
      item.byteCount = pngData.count
      item.cachedPNG = index < Self.memoryCapacity || !item.isSaved ? pngData : nil
      items[index] = item
      items[index].imageRevision &+= 1
    }
    return true
  }

  @discardableResult
  func markRecognizing(
    id: UUID,
    expectedImageRevision: UInt64
  ) -> Bool {
    guard let index = items.firstIndex(where: { $0.id == id }) else {
      return false
    }
    guard items[index].imageRevision == expectedImageRevision else {
      return false
    }
    items[index].ocrState = .recognizing
    return true
  }

  @discardableResult
  func storeRecognizedText(
    _ text: String,
    id: UUID,
    expectedImageRevision: UInt64
  ) -> Bool {
    guard let index = items.firstIndex(where: { $0.id == id }) else {
      return false
    }
    guard items[index].imageRevision == expectedImageRevision else {
      return false
    }
    items[index].recognizedText = text
    items[index].ocrState = .completed
    return true
  }

  @discardableResult
  func markOCRFailed(
    _ message: String,
    id: UUID,
    expectedImageRevision: UInt64
  ) -> Bool {
    guard let index = items.firstIndex(where: { $0.id == id }) else {
      return false
    }
    guard items[index].imageRevision == expectedImageRevision else {
      return false
    }
    items[index].ocrState = .failed(message)
    return true
  }

  func clear() {
    items.forEach(remove)
    items.removeAll(keepingCapacity: false)
  }

  // MARK: Moving to another folder

  /// What has to be copied before moving.
  var originals: [HistoryCopies.Original] {
    items.compactMap { item in
      item.file.flatMap(HistoryFile.init).map {
        .init(id: item.id, revision: item.imageRevision, file: $0)
      }
    }
  }

  /// Gives up on what is out of reach, to move without it. The files stay as they are; only
  /// pictures that are still in memory can come along.
  func leaveLostFolder() {
    items = items.filter { $0.cachedPNG != nil }.map {
      var item = $0
      item.file = nil
      return item
    }
  }

  /// Goes on in the folder with the copies, together with what is there. The
  /// old files are deleted once `remember` has stored the new place. If
  /// anything fails before that, the history stays where it is. Returns how
  /// many pictures were there, and how many old files could not be deleted.
  func move(to finished: HistoryCopies, remember: (HistoryFolder) -> Void) throws
    -> (found: Int, left: Int)
  {
    sync()
    var copies = finished
    // Deleted or edited while they were being copied.
    let revisions = Dictionary(uniqueKeysWithValues: items.map { ($0.id, $0.imageRevision) })
    copies.all.filter { revisions[$0.id] != $0.revision }.forEach { $0.undo() }
    copies.all.removeAll { revisions[$0.id] != $0.revision }

    let place = copies.folder.url
    let done = Dictionary(uniqueKeysWithValues: copies.all.map { ($0.id, $0.file) })
    var moved = items
    do {
      for index in moved.indices {
        let item = moved[index]
        // Taken or edited while the others were being copied.
        let file = try done[item.id] ?? copies.add(
          item.readPNG(), of: item.storedFile(in: place), id: item.id,
          revision: item.imageRevision)
        moved[index].file = file.url
        moved[index].id = file.id
      }
    } catch {
      copies.undo()
      throw error
    }
    remember(copies.folder)

    var left = 0
    for old in items.compactMap(\.file) {
      do { try FileManager.default.removeItem(at: old) } catch { left += 1 }
    }
    let there = (try? HistoryFile.all(in: copies.folder.url)) ?? []
    let found = Self.merge(there, into: &moved)
    Self.slim(&moved)
    newestNumber = max(newestNumber, moved.first?.number ?? 0)
    folder = copies.folder
    isLost = false
    items = moved
    return (found, left)
  }
}

enum HotKeyModifier {
  static let command: UInt32 = 1 << 8
  static let shift: UInt32 = 1 << 9
  static let option: UInt32 = 1 << 11
  static let control: UInt32 = 1 << 12
}

struct HotKeyShortcut: Codable, Equatable, Hashable, Sendable {
  let keyCode: UInt32
  let modifiers: UInt32
  let keyLabel: String

  static let interactiveDefault = HotKeyShortcut(
    keyCode: 21,
    modifiers: HotKeyModifier.command | HotKeyModifier.shift,
    keyLabel: "4"
  )

  static let mainDisplayDefault = HotKeyShortcut(
    keyCode: 20,
    modifiers: HotKeyModifier.command | HotKeyModifier.shift,
    keyLabel: "3"
  )

  static let legacyInteractiveDefault = HotKeyShortcut(
    keyCode: 21,
    modifiers: HotKeyModifier.control | HotKeyModifier.option,
    keyLabel: "4"
  )

  static let legacyMainDisplayDefault = HotKeyShortcut(
    keyCode: 20,
    modifiers: HotKeyModifier.control | HotKeyModifier.option,
    keyLabel: "3"
  )

  var requiresSystemScreenshotInterception: Bool {
    self == Self.interactiveDefault || self == Self.mainDisplayDefault
  }

  var displayString: String {
    var value = ""
    if modifiers & HotKeyModifier.control != 0 { value += "⌃" }
    if modifiers & HotKeyModifier.option != 0 { value += "⌥" }
    if modifiers & HotKeyModifier.shift != 0 { value += "⇧" }
    if modifiers & HotKeyModifier.command != 0 { value += "⌘" }
    return value + keyLabel.uppercased()
  }
}

enum HotKeyAction: UInt32, CaseIterable, Sendable {
  case interactiveCapture = 1
  case mainDisplayCapture = 2
}
