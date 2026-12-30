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
  let id: UUID
  let capturedAt: Date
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

  /// Read from the disk unless it is one of the newest. Empty if the file is gone.
  var pngData: Data {
    cachedPNG ?? file.flatMap { try? Data(contentsOf: $0) } ?? Data()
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
  var title: String { self == .unlimited ? tr("不限", "All") : String(rawValue) }
  var count: Int { self == .unlimited ? .max : rawValue }

  static func stored(in userDefaults: UserDefaults) -> HistoryLimit {
    (userDefaults.object(forKey: preferenceKey) as? Int).flatMap(HistoryLimit.init) ?? .twenty
  }
}

/// Screenshots taken so far, newest first. The pictures are files in a folder
/// of their own and survive a restart; memory only holds the newest few.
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

  private let folder: URL?
  /// The number that starts the name of the newest file.
  private var newestNumber: Int64 = 0

  /// Not synced. Builds with another bundle identifier have their own.
  static var defaultFolder: URL? {
    FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first?
      .appendingPathComponent(Bundle.main.bundleIdentifier ?? "SnapClip", isDirectory: true)
      .appendingPathComponent("History", isDirectory: true)
  }

  /// Without a folder everything stays in memory.
  init(folder: URL? = nil, limit: HistoryLimit = .twenty) {
    self.folder = folder
    self.limit = limit
    let files = Self.files(in: folder)
    newestNumber = files.first?.number ?? 0
    items = files.map {
      ScreenshotItem(id: $0.id, capturedAt: $0.capturedAt, file: $0.url, byteCount: $0.byteCount)
    }
  }

  private struct StoredFile {
    let url: URL
    let number: Int64
    let capturedAt: Date
    let id: UUID
    let byteCount: Int

    /// `number_captured_uuid.png`, both times in milliseconds.
    init?(_ url: URL) {
      guard url.pathExtension == "png" else { return nil }
      let parts = url.deletingPathExtension().lastPathComponent.split(separator: "_")
      guard parts.count == 3, let number = Int64(parts[0]), let captured = Int64(parts[1]),
        let id = UUID(uuidString: String(parts[2]))
      else { return nil }
      self.url = url
      self.number = number
      self.id = id
      capturedAt = Date(timeIntervalSince1970: Double(captured) / 1000)
      byteCount = (try? url.resourceValues(forKeys: [.fileSizeKey]))?.fileSize ?? 0
    }
  }

  /// Newest first. Leaves unknown files alone.
  private static func files(in folder: URL?) -> [StoredFile] {
    guard let folder,
      let urls = try? FileManager.default.contentsOfDirectory(
        at: folder, includingPropertiesForKeys: [.fileSizeKey])
    else { return [] }
    return urls.compactMap(StoredFile.init).sorted { $0.number > $1.number }
  }

  private func write(_ pngData: Data, for item: ScreenshotItem) -> URL? {
    guard var folder else { return nil }
    let milliseconds = { (date: Date) in Int64((date.timeIntervalSince1970 * 1000).rounded()) }
    // On top even if the clock was set back.
    newestNumber = max(milliseconds(Date()), newestNumber + 1)
    let name = "\(newestNumber)_\(milliseconds(item.capturedAt))_\(item.id.uuidString).png"
    let url = folder.appendingPathComponent(name)
    do {
      if !FileManager.default.fileExists(atPath: folder.path) {
        // Nobody else on this Mac may look inside.
        try FileManager.default.createDirectory(
          at: folder, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? folder.setResourceValues(values)
      }
      try pngData.write(to: url, options: .atomic)
      return url
    } catch {
      return nil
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
    var item = ScreenshotItem(capturedAt: capturedAt, pngData: pngData)
    item.file = write(pngData, for: item)
    var kept = [item] + items
    if kept.count > limit.count {
      kept[limit.count...].forEach(remove)
      kept.removeLast(kept.count - limit.count)
    }
    for index in kept.indices.dropFirst(Self.memoryCapacity) where kept[index].isSaved {
      kept[index].cachedPNG = nil
    }
    var unsaved = 0
    kept.removeAll {
      if !$0.isSaved { unsaved += 1 }
      return !$0.isSaved && unsaved > Self.unsavedCapacity
    }
    items = kept
    return item
  }

  /// Drops items whose files were deleted by someone else.
  func forgetMissing() {
    let there = Set(Self.files(in: folder).map(\.id))
    guard items.contains(where: { $0.isSaved && !there.contains($0.id) }) else { return }
    items.removeAll { $0.isSaved && !there.contains($0.id) }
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
