import CoreGraphics
import Foundation

/// Text that belongs together, such as a paragraph or a label.
struct TextPassage: Equatable, Sendable {
  var text: String
  /// Passages next to each other in the picture share a row.
  var row: Int
}

/// The languages that a picture can be translated between.
enum TranslationDirection: Equatable, Sendable {
  case toChinese
  case toEnglish

  /// Text that is mostly Chinese becomes English, anything else Chinese.
  static func automatic(for passages: [TextPassage]) -> TranslationDirection {
    var chinese = 0
    var words = 0
    for passage in passages {
      chinese += passage.text.unicodeScalars.filter(TextPassages.isHan).count
      words += TextPassages.latinWords(in: passage.text)
    }
    // A Chinese word has about two characters.
    return chinese > words * 2 ? .toEnglish : .toChinese
  }

  var reversed: TranslationDirection {
    self == .toChinese ? .toEnglish : .toChinese
  }

  /// Numbers, codes and text that is already in the target language stay.
  func needsTranslation(_ text: String) -> Bool {
    let hasChinese = text.unicodeScalars.contains(where: TextPassages.isHan)
    switch self {
    case .toEnglish: return hasChinese
    case .toChinese: return !hasChinese && TextPassages.latinWords(in: text) > 0
    }
  }
}

/// Puts recognized lines back together, since a sentence that is translated
/// line by line loses its meaning.
enum TextPassages {
  /// A line in pixels, with the origin at the top left.
  private struct Line {
    var text: String
    var rect: CGRect
  }

  static func make(from lines: [OCRLine], imageSize: CGSize) -> [TextPassage] {
    let placed = lines.map { line in
      Line(
        text: line.text,
        rect: CGRect(
          x: line.boundingBox.minX * imageSize.width,
          y: (1 - line.boundingBox.maxY) * imageSize.height,
          width: line.boundingBox.width * imageSize.width,
          height: line.boundingBox.height * imageSize.height))
    }.sorted { ($0.rect.minY, $0.rect.minX) < ($1.rect.minY, $1.rect.minX) }

    let paragraphs = blocks(of: placed).flatMap(split)
      .sorted { ($0[0].rect.midY, $0[0].rect.minX) < ($1[0].rect.midY, $1[0].rect.minX) }

    var rows: [[[Line]]] = []
    for paragraph in paragraphs {
      let rect = paragraph[0].rect
      // In a table, a short cell may sit at the first line or in the middle of
      // a longer one.
      if let first = rows.last?.first, let top = first.first?.rect,
        let bottom = first.last?.rect,
        [top.midY, (top.minY + bottom.maxY) / 2].contains(where: {
          abs($0 - rect.midY) <= max(top.height, rect.height) * 0.55
        })
      {
        rows[rows.count - 1].append(paragraph)
      } else {
        rows.append([paragraph])
      }
    }
    return rows.enumerated().flatMap { index, row in
      row.sorted { $0[0].rect.minX < $1[0].rect.minX }
        .map { TextPassage(text: join($0.map(\.text)), row: index) }
    }
  }

  /// The text with the rows of the picture, ready to paste.
  static func layout(_ passages: [TextPassage]) -> String {
    var result = ""
    for (index, passage) in passages.enumerated() {
      if index > 0 {
        result += passages[index - 1].row == passage.row ? "\t" : "\n"
      }
      result += passage.text
    }
    return result
  }

  static func isHan(_ scalar: Unicode.Scalar) -> Bool {
    switch scalar.value {
    case 0x3400...0x4DBF, 0x4E00...0x9FFF, 0xF900...0xFAFF, 0x20000...0x3FFFF: true
    default: false
    }
  }

  /// Codes such as A3 and single letters are no words.
  static func latinWords(in text: String) -> Int {
    text.split { !$0.isLetter && !$0.isNumber && $0 != "'" && $0 != "’" }.filter { word in
      word.count > 1
        && word.unicodeScalars.allSatisfy { !isHan($0) && !("0"..."9").contains($0) }
    }.count
  }

  /// Lines of the same size right below each other.
  private static func blocks(of lines: [Line]) -> [[Line]] {
    var blocks: [[Line]] = []
    for line in lines {
      let index = blocks.lastIndex { block in
        let above = block[block.count - 1].rect
        let height = min(above.height, line.rect.height)
        let gap = line.rect.minY - above.maxY
        guard max(above.height, line.rect.height) <= height * 1.35,
          gap >= -height * 0.4, gap <= height * 0.95,
          abs(line.rect.minX - block[0].rect.minX) <= height * 2.6
        else { return false }
        guard block.count > 1 else { return true }
        // More space than before starts something new.
        return gap <= above.minY - block[block.count - 2].rect.maxY + height * 0.35
      }
      if let index {
        blocks[index].append(line)
      } else {
        blocks.append([line])
      }
    }
    return blocks
  }

  private static func split(_ block: [Line]) -> [[Line]] {
    let right = block.map(\.rect.maxX).max() ?? 0
    var paragraphs = [[block[0]]]
    for line in block.dropFirst() {
      let paragraph = paragraphs[paragraphs.count - 1]
      let above = paragraph[paragraph.count - 1]
      let height = above.rect.height
      // A line wraps where the next word has no more room.
      let isFull = right - above.rect.maxX < firstWordWidth(of: line) + height * 0.8
      let isLong = right - block[0].rect.minX >= height * 8
      let isIndented =
        !startsItem(paragraph[0].text)
        && line.rect.minX - above.rect.minX > height * 1.2
      if isFull, isLong, !isIndented, !startsItem(line.text), !endsLabel(above.text) {
        paragraphs[paragraphs.count - 1].append(line)
      } else {
        paragraphs.append([line])
      }
    }
    return paragraphs
  }

  private static func firstWordWidth(of line: Line) -> CGFloat {
    guard let first = line.text.unicodeScalars.first, !isHan(first) else {
      return line.rect.height
    }
    let word = line.text.prefix { !$0.isWhitespace && !$0.unicodeScalars.contains(where: isHan) }
    return line.rect.width * CGFloat(word.count) / CGFloat(max(line.text.count, 1))
  }

  /// List items such as “• text”, “1. text” and “一、文字”.
  private static func startsItem(_ text: String) -> Bool {
    text.range(
      of: #"^([•·●○▪◦‣*–—-]\s*\S|[(（]?(\d{1,2}|[a-zA-Z])[.)）]\s|\d{1,2}[、）)]|[(（]?[一二三四五六七八九十]{1,3}[、)）])"#,
      options: .regularExpression) != nil
  }

  private static func endsLabel(_ text: String) -> Bool {
    text.hasSuffix(":") || text.hasSuffix("：")
  }

  private static func join(_ lines: [String]) -> String {
    lines.dropFirst().reduce(into: lines.first ?? "") { result, line in
      if let last = result.unicodeScalars.last, let next = line.unicodeScalars.first,
        !isWide(last), !isWide(next), last != "-"
      {
        result += " "
      }
      result += line
    }
  }

  private static func isWide(_ scalar: Unicode.Scalar) -> Bool {
    isHan(scalar) || (0x3000...0x30FF).contains(scalar.value)
      || (0xFF00...0xFFEF).contains(scalar.value)
  }
}
