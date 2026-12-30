import Foundation

/// Where the history is kept.
struct HistoryFolder: Equatable, Sendable {
  static let preferenceKey = "historyFolder"

  let url: URL
  /// Chosen by the user. It is never created again once it is gone, because
  /// another drive may have taken its place.
  let isChosen: Bool

  /// Not synced. Builds with another bundle identifier have their own.
  static var standard: HistoryFolder? {
    FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first.map {
      HistoryFolder(
        url: $0.appendingPathComponent(Bundle.main.bundleIdentifier ?? "SnapClip", isDirectory: true)
          .appendingPathComponent("History", isDirectory: true),
        isChosen: false)
    }
  }

  static func stored(in userDefaults: UserDefaults) -> HistoryFolder? {
    guard let path = userDefaults.string(forKey: preferenceKey), !path.isEmpty else {
      return standard
    }
    return HistoryFolder(url: URL(fileURLWithPath: path, isDirectory: true), isChosen: true)
  }

  func store(in userDefaults: UserDefaults) {
    if isChosen {
      userDefaults.set(url.path, forKey: Self.preferenceKey)
    } else {
      userDefaults.removeObject(forKey: Self.preferenceKey)
    }
  }

  /// Where to put the pictures when the user picks this folder: into it if it
  /// is empty or has some already, else into a folder of their own inside.
  static func place(in picked: URL) -> URL {
    let names = (try? FileManager.default.contentsOfDirectory(atPath: picked.path)) ?? []
    let isEmpty = names.allSatisfy { $0 == ".DS_Store" || $0 == ".localized" }
    let isVolume = (try? picked.resourceValues(forKeys: [.isVolumeKey]))?.isVolume ?? false
    let hasPictures = names.contains { HistoryFile(picked.appendingPathComponent($0)) != nil }
    return hasPictures || (isEmpty && !isVolume)
      ? picked : picked.appendingPathComponent("SnapClip", isDirectory: true)
  }

  var path: String { (url.path as NSString).abbreviatingWithTildeInPath }

  /// The service that uploads what is in this folder.
  var cloudService: String? {
    let known = [
      ("mobile documents", "iCloud"), ("icloud", "iCloud"), ("onedrive", "OneDrive"),
      ("dropbox", "Dropbox"), ("google drive", "Google Drive"), ("googledrive", "Google Drive"),
      ("my drive", "Google Drive"), ("我的云端硬盘", "Google Drive"), ("nutstore", "坚果云"),
      ("坚果云", "坚果云"), ("baidusync", "百度网盘"), ("百度网盘", "百度网盘"), ("wps云盘", "WPS 云盘"),
    ]
    for part in url.pathComponents {
      let part = part.lowercased()
      if let service = known.first(where: { part.hasPrefix($0.0) }) { return service.1 }
    }
    // The desktop and the documents may be in iCloud, too.
    let existing =
      FileManager.default.fileExists(atPath: url.path) ? url : url.deletingLastPathComponent()
    if FileManager.default.isUbiquitousItem(at: existing) { return "iCloud" }
    return url.pathComponents.contains("CloudStorage") ? tr("云盘", "A cloud service") : nil
  }

  func create() throws {
    guard !FileManager.default.fileExists(atPath: url.path) else { return }
    // Nobody else on this Mac may look inside.
    try FileManager.default.createDirectory(
      at: url, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
    guard !isChosen else { return }
    var (url, values) = (url, URLResourceValues())
    values.isExcludedFromBackup = true
    try? url.setResourceValues(values)
  }
}

/// A picture of the history, whose name carries what is known about it.
struct HistoryFile: Equatable, Sendable {
  let url: URL
  let number: Int64
  let capturedAt: Date
  let id: UUID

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
  }

  init(in folder: URL, number: Int64, capturedAt: Date, id: UUID) {
    url = folder.appendingPathComponent(
      "\(number)_\(Self.milliseconds(capturedAt))_\(id.uuidString).png")
    self.number = number
    self.capturedAt = capturedAt
    self.id = id
  }

  static func milliseconds(_ date: Date) -> Int64 {
    Int64((date.timeIntervalSince1970 * 1000).rounded())
  }

  /// Newest first. Leaves unknown files alone.
  static func all(in folder: URL) throws -> [HistoryFile] {
    try FileManager.default.contentsOfDirectory(
      at: folder, includingPropertiesForKeys: [.fileSizeKey]
    )
    .compactMap(HistoryFile.init).sorted { $0.number > $1.number }
  }

  var byteCount: Int {
    (try? url.resourceValues(forKeys: [.fileSizeKey]))?.fileSize ?? 0
  }

  /// Writes the picture into another folder and makes sure that it has
  /// arrived. A different picture with the same name stays; the new one gets
  /// another name then.
  func write(_ png: Data, into folder: URL) throws -> (file: HistoryFile, isNew: Bool) {
    var copy = HistoryFile(in: folder, number: number, capturedAt: capturedAt, id: id)
    if FileManager.default.fileExists(atPath: copy.url.path) {
      if (try? Data(contentsOf: copy.url)) == png { return (copy, false) }
      copy = HistoryFile(in: folder, number: number, capturedAt: capturedAt, id: UUID())
    }
    try png.write(to: copy.url, options: .atomic)
    do {
      let handle = try FileHandle(forUpdating: copy.url)
      try handle.synchronize()
      try handle.close()
      guard try Data(contentsOf: copy.url) == png else {
        throw CocoaError(.fileReadCorruptFile)
      }
    } catch {
      try? FileManager.default.removeItem(at: copy.url)
      throw error
    }
    return (copy, true)
  }
}

enum HistoryMoveError: Error, Equatable {
  /// Both names lead to the same folder.
  case same
}

/// Pictures copied to another folder, which the history does not use yet.
struct HistoryCopies: Sendable {
  struct Original: Sendable {
    let id: UUID
    let revision: UInt64
    let file: HistoryFile
  }

  struct Copy: Sendable {
    let id: UUID
    let revision: UInt64
    let file: HistoryFile
    /// False if the same picture was there before.
    let isNew: Bool

    func undo() {
      if isNew { try? FileManager.default.removeItem(at: file.url) }
    }
  }

  let folder: HistoryFolder
  /// The folder was created for them.
  private let madeFolder: Bool
  var all: [Copy] = []

  /// Copies the pictures and compares every copy with its original. If one
  /// fails, none stay. This takes a while; the history can go on meanwhile.
  init(of originals: [Original], from old: URL?, to folder: HistoryFolder) throws {
    let files = FileManager.default
    self.folder = folder
    madeFolder = !files.fileExists(atPath: folder.url.path)
    try folder.create()
    do {
      // Shows that the folder can be written to, and that it is another one
      // even if a drive or a share has two names.
      let probe = ".snapclip-\(UUID().uuidString)"
      let url = folder.url.appendingPathComponent(probe)
      try Data("SnapClip".utf8).write(to: url)
      let isSame = old.map { files.fileExists(atPath: $0.appendingPathComponent(probe).path) }
      try files.removeItem(at: url)
      if isSame == true { throw HistoryMoveError.same }

      for original in originals {
        // Deleted in the meantime, unless the whole folder is gone.
        if !files.fileExists(atPath: original.file.url.path), let old,
          files.fileExists(atPath: old.path)
        {
          continue
        }
        let png = try Data(contentsOf: original.file.url)
        try add(png, of: original.file, id: original.id, revision: original.revision)
      }
    } catch {
      undo()
      throw error
    }
  }

  @discardableResult
  mutating func add(_ png: Data, of file: HistoryFile, id: UUID, revision: UInt64) throws
    -> HistoryFile
  {
    let (copy, isNew) = try file.write(png, into: folder.url)
    all.append(Copy(id: id, revision: revision, file: copy, isNew: isNew))
    return copy
  }

  /// Leaves the folder as it was.
  func undo() {
    all.forEach { $0.undo() }
    // Only an empty one.
    if madeFolder { rmdir(folder.url.path) }
  }
}
