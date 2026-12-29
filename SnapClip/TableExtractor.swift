import CoreGraphics
import Foundation

/// A word and its place in image pixels, from the top left.
struct OCRWord: Equatable, Sendable {
  let text: String
  let rect: CGRect
  /// Words of one line, as Vision sees it, share a number.
  let line: Int
}

struct RecognizedTable: Equatable, Sendable {
  /// Every row has the same number of cells. Empty ones are "".
  var rows: [[String]]
  /// Some text did not fit the columns, so they may be wrong.
  var isUncertain: Bool
  /// Cells that came out differently when the picture was read again at
  /// another size, as [row, column].
  var disputed: Set<[Int]> = []

  /// Compares two readings of the same picture. The first one counts.
  func checked(against other: RecognizedTable?) -> RecognizedTable {
    guard let other, other.rows.map(\.count) == rows.map(\.count) else { return self }
    var result = self
    for (row, cells) in rows.enumerated() {
      for (column, text) in cells.enumerated() {
        let second = other.rows[row][column]
        if text.filter({ $0 != " " }) == second.filter({ $0 != " " }) {
          // Vision loses spaces more often than it adds them.
          if second.count > text.count {
            result.rows[row][column] = second
          }
        } else if !text.isEmpty, !second.isEmpty, abs(text.count - second.count) <= 1 {
          // A larger difference is a neighboring cell read along with it.
          result.disputed.insert([row, column])
        }
      }
    }
    return result
  }
}

/// Rebuilds a table from recognized words, using only where they are.
/// Follows the same steps as windows/src/core/table.rs. Vision reads one cell
/// as one line most of the time, and places the words in it only roughly.
enum TableExtractor {
  /// Text that belongs together: one cell, or a part of one.
  private struct Piece {
    var words: [OCRWord]
    var rect: CGRect
    var row = 0

    init(_ words: [OCRWord], row: Int = 0) {
      self.words = words
      self.row = row
      rect = words.dropFirst().reduce(words[0].rect) { $0.union($1.rect) }
    }
  }

  private struct Column {
    var from: CGFloat
    var to: CGFloat
    var rows: [Int]

    func sharesRow(with other: Column) -> Bool {
      rows.contains { other.rows.contains($0) }
    }
  }

  private static let sameColumn: CGFloat = 0.2

  static func extract(_ allWords: [OCRWord]) -> RecognizedTable? {
    let words = allWords.filter {
      !$0.text.trimmingCharacters(in: .whitespaces).isEmpty && $0.rect.width > 0
        && $0.rect.height > 0
    }
    guard words.count >= 4 else { return nil }
    var pieces = Dictionary(grouping: words, by: \.line).values.map { line in
      Piece(line.sorted { $0.rect.minX < $1.rect.minX })
    }
    let height = median(pieces.map(\.rect.height))
    let count = numberRows(&pieces, height: height)
    let (columns, spanning, guessed) = findColumns(pieces, height: height)
    guard columns.count > 1, count > 1,
      isAligned(pieces, columns: columns, spanning: spanning, height: height)
    else { return nil }
    var isUncertain = guessed

    // Cells hold pieces from top to bottom, then left to right.
    var grid = [[[Piece]]](
      repeating: [[Piece]](repeating: [], count: columns.count), count: count)
    let centers = (0..<count).map { row in
      let middles = pieces.filter { $0.row == row }.map(\.rect.midY)
      return middles.reduce(0, +) / CGFloat(middles.count)
    }
    for (index, piece) in pieces.enumerated() {
      guard spanning.contains(index) else {
        grid[piece.row][bestColumn(columns, for: piece.rect)].append(piece)
        continue
      }
      let hit = columns.indices.filter { overlap(columns[$0], piece.rect) > sameColumn }
      if let parts = split(piece, columns: columns, hit: hit) {
        for (column, part) in parts {
          grid[piece.row][column].append(part)
        }
      } else {
        // A title, or a heading over several columns.
        let isAlone = pieces.filter { $0.row == piece.row }.count == 1
        grid[piece.row][isAlone ? 0 : hit[0]].append(piece)
        isUncertain = isUncertain || piece.row > 1
      }
    }
    joinWrapped(&grid, centers: centers)

    let full = grid.filter { filled($0) >= 2 }.count
    guard full >= 2, full * 2 > grid.count else { return nil }
    return RecognizedTable(rows: grid.map { $0.map(text(of:)) }, isUncertain: isUncertain)
  }

  private static func median(_ values: [CGFloat]) -> CGFloat {
    values.sorted()[values.count / 2]
  }

  private static func filled(_ row: [[Piece]]) -> Int {
    row.filter { !$0.isEmpty }.count
  }

  /// Shared width as a part of the narrower one.
  private static func overlap(_ column: Column, _ rect: CGRect) -> CGFloat {
    (min(column.to, rect.maxX) - max(column.from, rect.minX))
      / max(min(column.to - column.from, rect.width), 1)
  }

  /// Numbers the rows of text from the top. Returns how many there are.
  private static func numberRows(_ pieces: inout [Piece], height: CGFloat) -> Int {
    pieces.sort {
      ($0.rect.midY, $0.rect.minX) < ($1.rect.midY, $1.rect.minX)
    }
    var row = 0
    var sum: CGFloat = 0
    var count: CGFloat = 0
    for index in pieces.indices {
      let middle = pieces[index].rect.midY
      // Against the middle of the row, or rows would grow into each other.
      if count > 0, abs(middle - sum / count) > height * 0.5 {
        row += 1
        sum = 0
        count = 0
      }
      pieces[index].row = row
      sum += middle
      count += 1
    }
    return row + 1
  }

  /// Finds columns as groups of pieces above each other, so that neither empty
  /// cells nor the alignment matter. Also returns the pieces that lie across
  /// several columns, and whether something had to be guessed.
  private static func findColumns(
    _ pieces: [Piece], height: CGFloat
  ) -> (columns: [Column], spanning: Set<Int>, guessed: Bool) {
    // Narrow ones first: they are the least likely to cross a border.
    var waiting = pieces.indices.sorted {
      (pieces[$0].rect.width, $0) < (pieces[$1].rect.width, $1)
    }
    var columns: [Column] = []
    var spanning: Set<Int> = []
    for round in 0..<2 {
      var later: [Int] = []
      for index in waiting {
        let piece = pieces[index]
        let hit = columns.indices.filter { overlap(columns[$0], piece.rect) > sameColumn }
        if hit.count > 1, round == 0 {
          later.append(index)
          continue
        }
        // Side by side in some row, so these are separate columns.
        let isSpanning = hit.contains { a in
          hit.contains { b in a < b && columns[a].sharesRow(with: columns[b]) }
        }
        if isSpanning {
          spanning.insert(index)
          continue
        }
        var all = Column(from: piece.rect.minX, to: piece.rect.maxX, rows: [piece.row])
        for index in hit.reversed() {
          let column = columns.remove(at: index)
          all.from = min(all.from, column.from)
          all.to = max(all.to, column.to)
          all.rows += column.rows
        }
        columns.append(all)
      }
      waiting = later
    }
    columns.sort { $0.from < $1.from }

    // A single short heading on the other side of its narrow column.
    var guessed = false
    var index = 1
    while index < columns.count {
      let (left, right) = (columns[index - 1], columns[index])
      if min(left.rows.count, right.rows.count) == 1, !left.sharesRow(with: right),
        right.from - left.to < height * 3
      {
        columns.remove(at: index)
        columns[index - 1].to = max(left.to, right.to)
        columns[index - 1].rows += right.rows
        guessed = true
      } else {
        index += 1
      }
    }
    return (columns, spanning, guessed)
  }

  /// Cells of a real column share their left side, right side or middle. Code
  /// and conversations do not, even if some of it happens to stand side by side.
  private static func isAligned(
    _ pieces: [Piece], columns: [Column], spanning: Set<Int>, height: CGFloat
  ) -> Bool {
    var cells = [[CGRect]](repeating: [], count: columns.count)
    for (index, piece) in pieces.enumerated() where !spanning.contains(index) {
      cells[bestColumn(columns, for: piece.rect)].append(piece.rect)
    }
    let sides: [(CGRect) -> CGFloat] = [{ $0.minX }, { $0.maxX }, { $0.midX }]
    let good = cells.filter { rects in
      rects.count > 1
        && sides.contains { side in
          let middle = median(rects.map(side))
          let near = rects.filter { abs(side($0) - middle) < height * 0.5 }
          return near.count * 5 >= rects.count * 3
        }
    }
    return good.count * 2 > columns.count
  }

  private static func bestColumn(_ columns: [Column], for rect: CGRect) -> Int {
    let shared = columns.map { min($0.to, rect.maxX) - max($0.from, rect.minX) }
    return shared.indices.max { shared[$0] < shared[$1] } ?? 0
  }

  /// Takes apart cells that were read as one, unless it looks like a title.
  private static func split(
    _ piece: Piece, columns: [Column], hit: [Int]
  ) -> [(column: Int, piece: Piece)]? {
    var parts: [(column: Int, words: [OCRWord])] = []
    for word in piece.words {
      let column = bestColumn(columns, for: word.rect)
      if let last = parts.last {
        if last.column > column { return nil }
        if last.column == column {
          parts[parts.count - 1].words.append(word)
          continue
        }
      }
      parts.append((column, [word]))
    }
    let numbers = piece.words.filter { $0.text.first?.isASCIIDigit == true }.count
    guard parts.count > 1, parts.count >= hit.count,
      numbers * 2 >= piece.words.count || piece.words.count == hit.count
    else { return nil }
    return parts.map { ($0.column, Piece($0.words, row: piece.row)) }
  }

  /// Lines of a wrapped cell are closer to each other than rows are.
  private static func joinWrapped(_ grid: inout [[[Piece]]], centers: [CGFloat]) {
    var centers = centers
    let steps = zip(centers.dropFirst(), centers).map { $0 - $1 }.sorted()
    guard steps.count >= 2 else { return }
    let step = steps[steps.count * 3 / 4]
    func hasDigit(_ cell: [Piece]) -> Bool {
      cell.contains { $0.words.contains { $0.text.contains(where: \.isASCIIDigit) } }
    }
    var index = 1
    var last = centers[0]
    while index < grid.count {
      let (above, below) = (grid[index - 1], grid[index])
      let isPartial = min(filled(above), filled(below)) * 2 <= below.count
      // Two numbers above each other are two values.
      let clash = below.indices.contains { hasDigit(above[$0]) && hasDigit(below[$0]) }
      if centers[index] - last <= step * 0.7, isPartial, !clash {
        for column in below.indices {
          grid[index - 1][column] += below[column]
        }
        grid.remove(at: index)
        last = centers.remove(at: index)
      } else {
        last = centers[index]
        index += 1
      }
    }
  }

  private static func text(of cell: [Piece]) -> String {
    let ordered = cell.sorted { ($0.row, $0.rect.minX) < ($1.row, $1.rect.minX) }
    var result = ""
    for piece in ordered {
      for (index, word) in piece.words.enumerated() {
        let isChinese =
          result.last?.isCJK == true && word.text.first?.isCJK == true
        // Vision separates the words of a line by spaces.
        if !result.isEmpty, index > 0 || !isChinese {
          result += " "
        }
        result += word.text.trimmingCharacters(in: .whitespaces)
      }
    }
    return halfWidth(result)
  }

  /// Without Chinese text around them, wide signs are a reading mistake, and
  /// would keep a spreadsheet from seeing the number.
  private static func halfWidth(_ text: String) -> String {
    let wide: ClosedRange<UInt32> = 0xFF01...0xFF5E
    let isChinese = text.contains { character in
      character.isCJK && !character.unicodeScalars.allSatisfy { wide.contains($0.value) }
    }
    var result = String.UnicodeScalarView()
    var last: Unicode.Scalar?
    for scalar in text.unicodeScalars {
      let followsDigit = last.map { ("0"..."9").contains($0) } ?? false
      if wide.contains(scalar.value), !isChinese || scalar == "％" && followsDigit,
        let narrow = Unicode.Scalar(scalar.value - 0xFEE0)
      {
        result.append(narrow)
      } else {
        result.append(scalar)
      }
      last = scalar
    }
    return String(result)
  }
}

extension Character {
  var isASCIIDigit: Bool { ("0"..."9").contains(self) }

  fileprivate var isCJK: Bool {
    guard let value = unicodeScalars.first?.value else { return false }
    switch value {
    case 0x2E80...0x9FFF, 0xAC00...0xD7AF, 0xF900...0xFAFF, 0xFE30...0xFE4F,
      0xFF00...0xFFEF, 0x20000...0x3FFFF:
      return true
    default:
      return false
    }
  }
}
