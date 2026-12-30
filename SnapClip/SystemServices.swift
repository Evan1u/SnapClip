import AppKit
import CoreGraphics
import Foundation
import ImageIO
import ServiceManagement
@preconcurrency import Vision

@MainActor
protocol ClipboardServing {
  @discardableResult
  func copyImage(pngData: Data) -> Bool

  @discardableResult
  func copyText(_ text: String) -> Bool

  /// Spreadsheets and documents take the HTML, everything else the text.
  @discardableResult
  func copyTable(html: String, text: String) -> Bool
}

extension ClipboardServing {
  @discardableResult
  func copyTable(html: String, text: String) -> Bool {
    copyText(text)
  }
}

@MainActor
final class SystemClipboardService: ClipboardServing {
  private let pasteboard: NSPasteboard

  init(pasteboard: NSPasteboard = .general) {
    self.pasteboard = pasteboard
  }

  @discardableResult
  func copyImage(pngData: Data) -> Bool {
    guard NSImage(data: pngData) != nil else {
      return false
    }

    let item = NSPasteboardItem()
    item.setData(pngData, forType: .png)
    item.setDataProvider(TIFFProvider(pngData: pngData), forTypes: [.tiff])

    pasteboard.clearContents()
    return pasteboard.writeObjects([item])
  }

  @discardableResult
  func copyText(_ text: String) -> Bool {
    pasteboard.clearContents()
    return pasteboard.setString(text, forType: .string)
  }

  @discardableResult
  func copyTable(html: String, text: String) -> Bool {
    let item = NSPasteboardItem()
    // Without the character set, some applications garble Chinese text.
    item.setString("<meta charset=\"utf-8\">" + html, forType: .html)
    item.setString(text, forType: .tabularText)
    item.setString(text, forType: .string)
    pasteboard.clearContents()
    return pasteboard.writeObjects([item])
  }
}

/// Makes the uncompressed picture only when an application asks for it. It
/// takes tens of megabytes, and most applications paste the PNG.
private final class TIFFProvider: NSObject, NSPasteboardItemDataProvider {
  private let pngData: Data

  init(pngData: Data) {
    self.pngData = pngData
  }

  func pasteboard(
    _ pasteboard: NSPasteboard?, item: NSPasteboardItem,
    provideDataForType type: NSPasteboard.PasteboardType
  ) {
    guard type == .tiff, let data = NSImage(data: pngData)?.tiffRepresentation else { return }
    item.setData(data, forType: .tiff)
  }
}

protocol DesktopExportServing: Sendable {
  func savePNG(_ pngData: Data, capturedAt: Date) async throws -> URL
}

enum DesktopExportError: LocalizedError, Equatable, Sendable {
  case desktopUnavailable
  case noAvailableFilename

  var errorDescription: String? {
    switch self {
    case .desktopUnavailable:
      return tr("无法找到桌面文件夹。", "Couldn't find the desktop folder.")
    case .noAvailableFilename:
      return tr("无法生成可用的截图文件名。", "Couldn't find a free file name for the screenshot.")
    }
  }
}

struct DesktopExportService: DesktopExportServing {
  private let desktopDirectory: URL?
  private let timeZone: TimeZone

  init(
    desktopDirectory: URL? = nil,
    timeZone: TimeZone = .current
  ) {
    self.desktopDirectory = desktopDirectory
    self.timeZone = timeZone
  }

  func savePNG(_ pngData: Data, capturedAt: Date) async throws -> URL {
    let directory =
      desktopDirectory
      ?? FileManager.default.urls(for: .desktopDirectory, in: .userDomainMask).first
    guard let directory else {
      throw DesktopExportError.desktopUnavailable
    }

    return try await Task.detached(priority: .userInitiated) {
      let formatter = DateFormatter()
      formatter.locale = Locale(identifier: "en_US_POSIX")
      formatter.timeZone = timeZone
      formatter.dateFormat = "yyyy-MM-dd HH.mm.ss"
      let baseName = "SnapClip \(formatter.string(from: capturedAt))"
      let temporaryURL = directory.appendingPathComponent(
        ".SnapClip-\(UUID().uuidString).tmp"
      )
      try pngData.write(to: temporaryURL, options: .atomic)
      defer { try? FileManager.default.removeItem(at: temporaryURL) }

      for index in 1...9_999 {
        let suffix = index == 1 ? "" : " \(index)"
        let destination = directory.appendingPathComponent("\(baseName)\(suffix).png")

        guard !FileManager.default.fileExists(atPath: destination.path) else {
          continue
        }

        do {
          try FileManager.default.moveItem(at: temporaryURL, to: destination)
          return destination
        } catch let error as CocoaError where error.code == .fileWriteFileExists {
          continue
        }
      }

      throw DesktopExportError.noAvailableFilename
    }.value
  }
}

struct OCRLine: Equatable, Sendable {
  let text: String
  let boundingBox: CGRect
}

private struct OCRRow {
  let anchorY: CGFloat
  let anchorHeight: CGFloat
  var lines: [OCRLine]
}

enum OCRError: LocalizedError, Equatable {
  case invalidImage
  case noText

  var errorDescription: String? {
    switch self {
    case .invalidImage:
      return tr("无法读取这张截图。", "Couldn't read this screenshot.")
    case .noText:
      return tr("未识别到文字。", "No text found.")
    }
  }
}

protocol OCRServing: Sendable {
  func recognizeText(in pngData: Data) async throws -> String
}

protocol TextPassageReading: Sendable {
  func readPassages(in pngData: Data) async throws -> [TextPassage]
}

struct VisionOCRService: OCRServing, TextPassageReading {
  func recognizeText(in pngData: Data) async throws -> String {
    try Self.joinLines(try await recognizeLines(in: pngData))
  }

  func readPassages(in pngData: Data) async throws -> [TextPassage] {
    guard
      let source = CGImageSourceCreateWithData(pngData as CFData, nil),
      let image = CGImageSourceCreateImageAtIndex(source, 0, nil)
    else {
      throw OCRError.invalidImage
    }
    let passages = TextPassages.make(
      from: try await recognizeLines(in: pngData),
      imageSize: CGSize(width: image.width, height: image.height))
    guard !passages.isEmpty else { throw OCRError.noText }
    return passages
  }

  private func recognizeLines(in pngData: Data) async throws -> [OCRLine] {
    try await Task.detached(priority: .userInitiated) {
      let lines = try Self.lines(in: pngData, languages: ["zh-Hans", "zh-Hant", "en-US"])
      // With Chinese first, Vision misreads letters: "and" becomes "ana".
      guard !lines.contains(where: { $0.text.unicodeScalars.contains(where: TextPassages.isHan) })
      else { return lines }
      let english = try Self.lines(in: pngData, languages: ["en-US"])
      return english.isEmpty ? lines : english
    }.value
  }

  private static func lines(in pngData: Data, languages: [String]) throws -> [OCRLine] {
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    request.usesLanguageCorrection = true
    request.recognitionLanguages = languages

    let handler = VNImageRequestHandler(data: pngData, options: [:])
    try handler.perform([request])

    return (request.results ?? []).compactMap { observation -> OCRLine? in
      guard let candidate = observation.topCandidates(1).first else {
        return nil
      }
      let text = candidate.string.trimmingCharacters(in: .whitespacesAndNewlines)
      guard !text.isEmpty else {
        return nil
      }
      return OCRLine(text: text, boundingBox: observation.boundingBox)
    }
  }

  /// The very first recognition by a new version takes the system about half a
  /// minute, so it happens in the background instead of on the first use.
  @MainActor
  static func prepareOnce(userDefaults: UserDefaults = .standard) {
    let info = Bundle.main.infoDictionary
    let version = [
      info?["CFBundleShortVersionString"] as? String, info?["CFBundleVersion"] as? String,
      ProcessInfo.processInfo.operatingSystemVersionString,
    ].compactMap { $0 }.joined(separator: " ")
    let key = "preparedTextRecognition"
    guard NSClassFromString("XCTestCase") == nil, userDefaults.string(forKey: key) != version
    else { return }

    // Without Chinese, the picture is read with both settings.
    let image = NSImage(size: CGSize(width: 240, height: 60), flipped: true) { rect in
      NSColor.white.setFill()
      rect.fill()
      ("Hello world" as NSString).draw(
        at: CGPoint(x: 20, y: 15),
        withAttributes: [.font: NSFont.systemFont(ofSize: 24), .foregroundColor: NSColor.black])
      return true
    }
    guard
      let png = image.tiffRepresentation.flatMap(NSBitmapImageRep.init(data:))?
        .representation(using: .png, properties: [:])
    else { return }
    Task(priority: .utility) {
      guard (try? await VisionOCRService().recognizeText(in: png)) != nil else { return }
      userDefaults.set(version, forKey: key)
    }
  }

  static func joinLines(_ lines: [OCRLine]) throws -> String {
    let topToBottom = lines.sorted { left, right in
      if left.boundingBox.midY != right.boundingBox.midY {
        return left.boundingBox.midY > right.boundingBox.midY
      }
      if left.boundingBox.minX != right.boundingBox.minX {
        return left.boundingBox.minX < right.boundingBox.minX
      }
      return left.text < right.text
    }

    var rows: [OCRRow] = []
    for line in topToBottom {
      if let lastIndex = rows.indices.last {
        let row = rows[lastIndex]
        let threshold = max(row.anchorHeight, line.boundingBox.height) * 0.55
        if abs(row.anchorY - line.boundingBox.midY) <= threshold {
          rows[lastIndex].lines.append(line)
          continue
        }
      }
      rows.append(
        OCRRow(
          anchorY: line.boundingBox.midY,
          anchorHeight: line.boundingBox.height,
          lines: [line]
        ))
    }

    let ordered = rows.flatMap { row in
      row.lines.sorted { left, right in
        if left.boundingBox.minX != right.boundingBox.minX {
          return left.boundingBox.minX < right.boundingBox.minX
        }
        return left.text < right.text
      }
    }

    let text =
      ordered
      .map(\.text)
      .joined(separator: "\n")
      .trimmingCharacters(in: .whitespacesAndNewlines)

    guard !text.isEmpty else {
      throw OCRError.noText
    }

    return text
  }
}

@MainActor
protocol ScreenCapturePermissionServing {
  var isAuthorized: Bool { get }
  func requestAuthorization() -> Bool
  func openSystemSettings()
}

@MainActor
final class ScreenCapturePermissionService: ScreenCapturePermissionServing {
  var isAuthorized: Bool {
    CGPreflightScreenCaptureAccess()
  }

  func requestAuthorization() -> Bool {
    CGRequestScreenCaptureAccess()
  }

  func openSystemSettings() {
    guard
      let url = URL(
        string: "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"
      )
    else {
      return
    }
    NSWorkspace.shared.open(url)
  }
}

enum LoginItemStatus: Equatable {
  case disabled
  case enabled
  case requiresApproval
  case unavailable
}

@MainActor
protocol LoginItemServing {
  var status: LoginItemStatus { get }
  func setEnabled(_ enabled: Bool) throws
  func openSystemSettings()
}

@MainActor
final class LoginItemService: LoginItemServing {
  var status: LoginItemStatus {
    switch SMAppService.mainApp.status {
    case .enabled:
      return .enabled
    case .requiresApproval:
      return .requiresApproval
    case .notFound:
      return .unavailable
    case .notRegistered:
      return .disabled
    @unknown default:
      return .unavailable
    }
  }

  func setEnabled(_ enabled: Bool) throws {
    if enabled {
      try SMAppService.mainApp.register()
    } else {
      try SMAppService.mainApp.unregister()
    }
  }

  func openSystemSettings() {
    guard let url = URL(string: "x-apple.systempreferences:com.apple.LoginItems-Settings.extension")
    else {
      return
    }
    NSWorkspace.shared.open(url)
  }
}
