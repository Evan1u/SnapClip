import CoreGraphics
import Foundation
import ImageIO
import SwiftUI
@preconcurrency import Vision

protocol TableRecognizing: Sendable {
  /// Nil when the picture does not show a table.
  func recognizeTable(in pngData: Data) async throws -> RecognizedTable?
}

struct VisionTableService: TableRecognizing {
  func recognizeTable(in pngData: Data) async throws -> RecognizedTable? {
    try await Task.detached(priority: .userInitiated) {
      try Self.readTable(in: pngData)
    }.value
  }

  /// Reads the picture twice, as Vision now and then drops a decimal point
  /// without any sign of doubt. Another size makes it look again.
  static func readTable(in pngData: Data) throws -> RecognizedTable? {
    guard
      let source = CGImageSourceCreateWithData(pngData as CFData, nil),
      let image = CGImageSourceCreateImageAtIndex(source, 0, nil)
    else {
      throw OCRError.invalidImage
    }
    let words = try recognizeWords(in: image, size: image.size)
    let table = TableExtractor.extract(words)
    guard let larger = enlarged(image) else { return table }
    let largerTable = TableExtractor.extract(try recognizeWords(in: larger, size: image.size))
    guard let table, let largerTable else { return table ?? largerTable }
    // In small text, Vision reads neighboring cells as one. Twice the size
    // keeps them apart.
    let heights = words.map(\.rect.height).sorted()
    return heights[heights.count / 2] < 28
      ? largerTable.checked(against: table) : table.checked(against: largerTable)
  }

  /// Places are given for a picture of `size`, whatever the size of `image`.
  private static func recognizeWords(in image: CGImage, size: CGSize) throws -> [OCRWord] {
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    // Codes and numbers are not words of a language.
    request.usesLanguageCorrection = false
    request.recognitionLanguages = ["zh-Hans", "zh-Hant", "en-US"]
    try VNImageRequestHandler(cgImage: image, options: [:]).perform([request])

    var words: [OCRWord] = []
    for (line, observation) in (request.results ?? []).enumerated() {
      guard let candidate = observation.topCandidates(1).first else { continue }
      let text = candidate.string
      let parts = text.split(whereSeparator: \.isWhitespace)
      let boxes = parts.compactMap { part in
        try? candidate.boundingBox(for: part.startIndex..<part.endIndex)?.boundingBox
      }
      if parts.count > 1, boxes.count == parts.count {
        for (part, box) in zip(parts, boxes) {
          words.append(OCRWord(text: String(part), rect: pixels(box, in: size), line: line))
        }
      } else {
        words.append(
          OCRWord(text: text, rect: pixels(observation.boundingBox, in: size), line: line))
      }
    }
    return words
  }

  private static func pixels(_ box: CGRect, in size: CGSize) -> CGRect {
    CGRect(
      x: box.minX * size.width,
      y: (1 - box.maxY) * size.height,
      width: box.width * size.width,
      height: box.height * size.height
    )
  }

  private static func enlarged(_ image: CGImage) -> CGImage? {
    guard max(image.width, image.height) * 2 <= 5200 else { return nil }
    let context = CGContext(
      data: nil,
      width: image.width * 2,
      height: image.height * 2,
      bitsPerComponent: 8,
      bytesPerRow: 0,
      space: CGColorSpace(name: CGColorSpace.sRGB)!,
      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
    )
    context?.interpolationQuality = .high
    context?.draw(image, in: CGRect(x: 0, y: 0, width: image.width * 2, height: image.height * 2))
    return context?.makeImage()
  }
}

private extension CGImage {
  var size: CGSize { CGSize(width: width, height: height) }
}

/// What the OCR panel shows about tables.
enum TableSearchState: Equatable {
  case none
  case searching
  case found(RecognizedTable)
}

/// System buttons lose their color in a window without the keyboard.
private struct MainButtonStyle: ButtonStyle {
  func makeBody(configuration: Configuration) -> some View {
    configuration.label
      .foregroundStyle(.white)
      .padding(.vertical, 3)
      .background(
        Color(red: 0xE9 / 255, green: 0x65 / 255, blue: 0x48 / 255)
          .opacity(configuration.isPressed ? 0.75 : 1),
        in: RoundedRectangle(cornerRadius: 6, style: .continuous)
      )
      .contentShape(Rectangle())
  }
}

struct TablePreview: View {
  let table: RecognizedTable
  let onCopyTable: () -> Void
  let onCopyMarkdown: () -> Void

  /// Enough to check the columns, and quick to lay out.
  private static let rowLimit = 200

  var body: some View {
    let doubtful = TableExport.doubtfulCells(table.rows).enumerated().map { row, marks in
      marks.enumerated().map { $1 || table.disputed.contains([row, $0]) }
    }
    let doubts = doubtful.joined().filter { $0 }.count
    VStack(spacing: 8) {
      HStack {
        Text(
          tr(
            "表格：\(table.rows.count) 行 × \(table.rows[0].count) 列",
            "Table: \(table.rows.count) rows × \(table.rows[0].count) columns")
        )
        .fontWeight(.semibold)
        Spacer()
        Text(hint(doubts: doubts))
          .foregroundStyle(table.isUncertain || doubts > 0 ? Color.orange : Color.secondary)
      }
      .font(.system(size: 12))

      ScrollView([.horizontal, .vertical]) {
        Grid(horizontalSpacing: 0, verticalSpacing: 0) {
          ForEach(Array(table.rows.prefix(Self.rowLimit).enumerated()), id: \.offset) { row, cells in
            GridRow {
              ForEach(Array(cells.enumerated()), id: \.offset) { column, text in
                Text(text)
                  .font(.system(size: 12, weight: row == 0 ? .semibold : .regular))
                  .lineLimit(1)
                  .padding(.horizontal, 8)
                  .frame(maxWidth: .infinity, minHeight: 24, alignment: .leading)
                  .background(doubtful[row][column] ? Color.orange.opacity(0.22) : Color.clear)
                  .border(Color.primary.opacity(0.1), width: 0.5)
              }
            }
          }
        }
      }
      .frame(height: min(CGFloat(table.rows.count), 7) * 24 + 2)

      HStack {
        Button(action: onCopyTable) {
          Text(tr("复制到 Excel", "Copy for Excel")).frame(maxWidth: .infinity)
        }
        .buttonStyle(MainButtonStyle())
        Button(action: onCopyMarkdown) {
          Text(tr("复制 Markdown", "Copy Markdown")).frame(maxWidth: .infinity)
        }
      }
    }
  }

  private func hint(doubts: Int) -> String {
    if table.isUncertain {
      return tr("请检查列位置", "Check the columns")
    }
    if doubts > 0 {
      return tr("标出的 \(doubts) 格请核对", "Check the marked cells: \(doubts)")
    }
    return tr("复制前请核对数字", "Check the numbers before you copy")
  }
}
