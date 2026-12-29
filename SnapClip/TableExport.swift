import Foundation

/// Table text for spreadsheets, documents and Markdown. Values are never
/// corrected here; doubtful ones are only marked, for the user to look at.
/// Follows windows/src/core/table_export.rs, tested with the same examples.
enum TableExport {
  private static func matches(_ text: String, _ pattern: String) -> Bool {
    text.range(of: "^(?:\(pattern))$", options: .regularExpression) != nil
  }

  private static let plainNumber = #"(?:[0-9]+|[0-9]{1,3}(?:,[0-9]{3})+)(?:\.[0-9]+)?"#

  /// A number as reports write it: -1,208.00, (120.50), +6.50%, $90.10
  private static func isNumber(_ text: String) -> Bool {
    let signed = "[+-]?[$€£¥￥]?\(plainNumber)%?"
    return matches(text, "\(signed)|\\(\(signed)\\)")
  }

  /// A spreadsheet might run this instead of showing it.
  static func isFormula(_ text: String) -> Bool {
    text.count > 1 && "=+-@＝＋－＠".contains(text.first!) && !isNumber(text)
  }

  /// Cells to keep exactly as they are: codes such as 007 and long numbers,
  /// which a spreadsheet would shorten, and 1-2, 3月 and 12E5, which would turn
  /// into dates and powers. Plain numbers in a column of codes belong to them.
  static func textCells(_ rows: [[String]]) -> [[Bool]] {
    let columns = rows.first?.indices ?? 0..<0
    let hasCodes = columns.map { column in
      rows.contains { matches($0[column], "0[0-9]+|[0-9]{12,}") }
    }
    let changing = "[0-9]{1,2}(?:[-/][0-9]{1,2})+|[0-9]+[Ee][0-9]+|[0-9]+月(?:[0-9]+日)?"
    return rows.map { row in
      row.enumerated().map { column, text in
        hasCodes[column] && matches(text, "[0-9]+") || matches(text, changing) || isFormula(text)
      }
    }
  }

  /// Cells that may have been misread: broken numbers, letters in numbers, and
  /// codes in which 0 and O, or 1, I and l, cannot be told apart.
  static func doubtfulCells(_ rows: [[String]]) -> [[Bool]] {
    let columns = rows.first?.indices ?? 0..<0
    let isNumeric = columns.map { column in
      let filled = rows.dropFirst().map { $0[column] }.filter { !$0.isEmpty }
      return filled.filter(isNumber).count * 2 > filled.count
    }
    return rows.map { row in
      row.enumerated().map { column, text in
        let hasDigit = text.contains(where: \.isASCIIDigit)
        let isBroken = hasDigit && matches(text, "[0-9,.]+") && !matches(text, plainNumber)
        let isMixed =
          isNumeric[column] && hasDigit && matches(text, #"[0-9OoIlSB ,.%()+$€£¥￥-]+"#)
          && text.contains { "OoIlSB".contains($0) }
        let isCode =
          text.count >= 5 && matches(text, "[0-9A-Zlo_-]+")
          && text.contains { ("A"..."Z").contains($0) }
          && (hasDigit || text.contains("-")) && text.contains { "0O1Il".contains($0) }
        return isBroken || isMixed || isCode
      }
    }
  }

  /// For plain text fields and spreadsheets that do not take HTML.
  static func tsv(_ rows: [[String]]) -> String {
    rows.map { row in
      row.map { text in
        if isFormula(text) { return " " + text }
        guard text.hasPrefix("\"") else { return text }
        return "\"" + text.replacingOccurrences(of: "\"", with: "\"\"") + "\""
      }
      .joined(separator: "\t")
    }
    .joined(separator: "\n")
  }

  static func html(_ rows: [[String]]) -> String {
    let kept = textCells(rows)
    var result = "<table>"
    for (row, cells) in rows.enumerated() {
      result += "<tr>"
      for (column, text) in cells.enumerated() {
        // Excel's own mark for a text cell. Others ignore it, so a space in
        // front also keeps them from running a formula.
        result += kept[row][column] ? "<td style=\"mso-number-format:'\\@'\">" : "<td>"
        if isFormula(text) {
          result += "&#160;"
        }
        result +=
          text
          .replacingOccurrences(of: "&", with: "&amp;")
          .replacingOccurrences(of: "<", with: "&lt;")
          .replacingOccurrences(of: ">", with: "&gt;")
        result += "</td>"
      }
      result += "</tr>"
    }
    return result + "</table>"
  }

  /// The first row becomes the heading, which Markdown cannot do without.
  static func markdown(_ rows: [[String]]) -> String {
    var lines = rows.map { row in
      let cells = row.map { text in
        text.map { "\\|<*`".contains($0) ? "\\\($0)" : String($0) }.joined()
      }
      return "| " + cells.joined(separator: " | ") + " |"
    }
    let columnCount = rows.first?.count ?? 0
    lines.insert(
      "|" + String(repeating: " --- |", count: columnCount), at: min(1, lines.count))
    return lines.joined(separator: "\n")
  }
}
