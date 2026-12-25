import Foundation

/// A small GIF encoder for screen recordings. Each frame only holds what
/// changed, with a palette of its own, and goes straight to the file. ImageIO
/// would keep every frame in memory until the end.
final class GIFEncoder {
  /// Marks pixels that stay as they were.
  private static let clear: UInt8 = 255
  private static let maximumColors = 255

  private struct Frame {
    var x = 0
    var y = 0
    var width = 0
    var height = 0
    var palette: [UInt32] = []
    var pixels: [UInt8] = []
    /// Hundredths of a second.
    var delay = 0
  }

  private let width: Int
  private let height: Int
  private let write: (Data) throws -> Void
  /// The previous picture, 0xRRGGBB.
  private var shown: [UInt32] = []
  /// Written once it is known how long it stays.
  private var waiting: Frame?
  private var numbers = ColorNumbers()

  init(width: Int, height: Int, write: @escaping (Data) throws -> Void) throws {
    self.width = width
    self.height = height
    self.write = write
    var head = Data("GIF89a".utf8)
    head.append(littleEndian: width)
    head.append(littleEndian: height)
    head.append(contentsOf: [0x70, 0, 0])
    // Repeat forever.
    head.append(contentsOf: [0x21, 0xFF, 0x0B])
    head.append(contentsOf: Array("NETSCAPE2.0".utf8))
    head.append(contentsOf: [3, 1, 0, 0, 0])
    try write(head)
  }

  /// Adds a BGRA picture that is shown for `delay` hundredths of a second.
  func add(bgra: UnsafeRawPointer, bytesPerRow: Int, delay: Int) throws {
    var picture = [UInt32](repeating: 0, count: width * height)
    picture.withUnsafeMutableBufferPointer { target in
      for row in 0..<height {
        let source = bgra.advanced(by: row * bytesPerRow)
          .bindMemory(to: UInt32.self, capacity: width)
        for column in 0..<width {
          target[row * width + column] = UInt32(littleEndian: source[column]) & 0xFF_FFFF
        }
      }
    }
    try add(picture, delay: delay)
  }

  /// Adds a picture of 0xRRGGBB pixels.
  func add(_ picture: [UInt32], delay: Int) throws {
    precondition(picture.count == width * height)
    guard var frame = changedArea(in: picture) else {
      hold(delay)
      return
    }
    try flush()
    var colors: [UInt32] = []
    colors.reserveCapacity(frame.width * frame.height)
    picture.withUnsafeBufferPointer { new in
      shown.withUnsafeBufferPointer { old in
        for row in frame.y..<frame.y + frame.height {
          let start = row * width + frame.x
          for index in start..<start + frame.width {
            let isSame = !old.isEmpty && old[index] == new[index]
            colors.append(isSame ? ColorReducer.unchanged : new[index])
          }
        }
      }
    }
    (frame.palette, frame.pixels) = ColorReducer.reduce(
      colors, limit: Self.maximumColors, clear: Self.clear, numbers: &numbers)
    frame.delay = delay
    waiting = frame
    shown = picture
  }

  /// Shows the latest picture for longer.
  func hold(_ delay: Int) {
    waiting?.delay += delay
  }

  func finish() throws {
    try flush()
    try write(Data([0x3B]))
  }

  /// The smallest rectangle around everything that differs.
  private func changedArea(in picture: [UInt32]) -> Frame? {
    guard !shown.isEmpty else { return Frame(width: width, height: height) }
    return picture.withUnsafeBufferPointer { new in
      shown.withUnsafeBufferPointer { old in
        func differs(_ row: Int) -> Bool {
          let start = row * width
          return memcmp(new.baseAddress! + start, old.baseAddress! + start, width * 4) != 0
        }
        guard
          let top = (0..<height).first(where: differs),
          let bottom = (0..<height).last(where: differs)
        else { return nil }
        var left = width
        var right = -1
        for row in top...bottom {
          let start = row * width
          var column = 0
          while column < left, new[start + column] == old[start + column] { column += 1 }
          left = min(left, column)
          column = width - 1
          while column > right, new[start + column] == old[start + column] { column -= 1 }
          right = max(right, column)
        }
        return Frame(x: left, y: top, width: right - left + 1, height: bottom - top + 1)
      }
    }
  }

  private func flush() throws {
    guard let frame = waiting else { return }
    waiting = nil
    // Long still parts exceed what one frame can say; repeat an empty one.
    let longest = Int(UInt16.max)
    var delay = min(frame.delay, longest)
    try put(frame, delay: delay)
    var rest = frame.delay - delay
    while rest > 0 {
      delay = min(rest, longest)
      try put(Frame(width: 1, height: 1, palette: [0], pixels: [Self.clear]), delay: delay)
      rest -= delay
    }
  }

  private func put(_ frame: Frame, delay: Int) throws {
    var data = Data([0x21, 0xF9, 4, 0b101])
    data.append(littleEndian: delay)
    data.append(contentsOf: [Self.clear, 0, 0x2C])
    for value in [frame.x, frame.y, frame.width, frame.height] {
      data.append(littleEndian: value)
    }
    // Always 256 colors: the palette is a small part of the file.
    data.append(0x87)
    var table = [UInt8](repeating: 0, count: 768)
    for (index, color) in frame.palette.enumerated() {
      table[index * 3] = UInt8(truncatingIfNeeded: color >> 16)
      table[index * 3 + 1] = UInt8(truncatingIfNeeded: color >> 8)
      table[index * 3 + 2] = UInt8(truncatingIfNeeded: color)
    }
    data.append(contentsOf: table)
    data.append(contentsOf: LZW.compress(frame.pixels))
    try write(data)
  }
}

extension Data {
  fileprivate mutating func append(littleEndian value: Int) {
    append(UInt8(truncatingIfNeeded: value))
    append(UInt8(truncatingIfNeeded: value >> 8))
  }
}

// MARK: - Hashing

/// Numbers for up to a few thousand keys, much faster than a Dictionary.
private struct ColorNumbers {
  static let size = 1 << 14
  private static let empty = UInt32.max
  private var keys = [UInt32](repeating: empty, count: size)
  private var values = [UInt16](repeating: 0, count: size)

  mutating func removeAll() {
    keys.withUnsafeMutableBufferPointer { $0.update(repeating: Self.empty) }
  }

  /// The place of the key, or the free one where it belongs.
  func slot(of key: UInt32) -> Int {
    var index = Int((key &* 0x9E37_79B1) >> 18)
    while keys[index] != key, keys[index] != Self.empty {
      index = (index + 1) & (Self.size - 1)
    }
    return index
  }

  func value(at slot: Int, for key: UInt32) -> UInt16? {
    keys[slot] == key ? values[slot] : nil
  }

  mutating func set(_ value: UInt16, for key: UInt32, at slot: Int) {
    keys[slot] = key
    values[slot] = value
  }
}

// MARK: - Colors

private enum ColorReducer {
  /// Not a color: the pixel stays as it was.
  static let unchanged: UInt32 = 0x100_0000

  /// Pixels as numbers into a palette. Exact as long as there are no more
  /// colors than `limit`.
  static func reduce(
    _ colors: [UInt32], limit: Int, clear: UInt8, numbers: inout ColorNumbers
  ) -> ([UInt32], [UInt8]) {
    numbers.removeAll()
    var palette: [UInt32] = []
    var pixels = [UInt8](repeating: clear, count: colors.count)
    var last = unchanged
    var number = clear
    for (index, color) in colors.enumerated() {
      if color != last {
        if color == unchanged {
          number = clear
        } else {
          let slot = numbers.slot(of: color)
          if let known = numbers.value(at: slot, for: color) {
            number = UInt8(known)
          } else {
            guard palette.count < limit else {
              return approximate(colors, limit: limit, clear: clear)
            }
            number = UInt8(palette.count)
            numbers.set(UInt16(number), for: color, at: slot)
            palette.append(color)
          }
        }
        last = color
      }
      pixels[index] = number
    }
    return (palette, pixels)
  }

  /// Similar colors taken together: how many, and their sum.
  private struct Bin {
    var index = 0
    var count = 0
    var red = 0
    var green = 0
    var blue = 0

    mutating func add(_ other: Bin) {
      count += other.count
      red += other.red
      green += other.green
      blue += other.blue
    }

    func mean(_ axis: Int) -> Int {
      ((axis == 0 ? red : axis == 1 ? green : blue) + count / 2) / max(count, 1)
    }

    var color: UInt32 { UInt32(mean(0) << 16 | mean(1) << 8 | mean(2)) }
  }

  private struct Box {
    let bins: [Bin]
    let total: Bin
    let axis: Int
    let weight: Double

    init(_ bins: [Bin]) {
      var total = Bin()
      var low = [255, 255, 255]
      var high = [0, 0, 0]
      for bin in bins {
        total.add(bin)
        for axis in 0..<3 {
          let value = bin.mean(axis)
          low[axis] = min(low[axis], value)
          high[axis] = max(high[axis], value)
        }
      }
      let spread = (0..<3).map { high[$0] - low[$0] }
      let axis = (0..<3).max { spread[$0] < spread[$1] } ?? 0
      self.bins = bins
      self.total = total
      self.axis = axis
      // Large areas matter, but less than in proportion: text on a plain
      // background needs its colors as well.
      weight = Double(spread[axis] * spread[axis]) * Double(total.count).squareRoot()
    }

    func split() -> (Box, Box) {
      let sorted = bins.sorted { $0.mean(axis) < $1.mean(axis) }
      var before = 0
      var middle = 0
      while middle < sorted.count - 2 {
        before += sorted[middle].count
        if before * 2 >= total.count { break }
        middle += 1
      }
      return (Box(Array(sorted[...middle])), Box(Array(sorted[(middle + 1)...])))
    }
  }

  private static func bin(of color: UInt32) -> Int {
    Int(color >> 19 & 0x1F) << 11 | Int(color >> 10 & 0x3F) << 5 | Int(color >> 3 & 0x1F)
  }

  /// Median cut: the box with the widest spread of colors is halved until
  /// there are enough boxes, and each one becomes its average color.
  private static func approximate(
    _ colors: [UInt32], limit: Int, clear: UInt8
  ) -> ([UInt32], [UInt8]) {
    var bins = [Bin](repeating: Bin(), count: 1 << 16)
    bins.withUnsafeMutableBufferPointer { bins in
      for color in colors where color != unchanged {
        let index = bin(of: color)
        bins[index].count += 1
        bins[index].red += Int(color >> 16 & 0xFF)
        bins[index].green += Int(color >> 8 & 0xFF)
        bins[index].blue += Int(color & 0xFF)
      }
      for index in bins.indices { bins[index].index = index }
    }
    var boxes = [Box(bins.filter { $0.count > 0 })]
    while boxes.count < limit {
      guard
        let widest = boxes.indices.filter({ boxes[$0].bins.count > 1 })
          .max(by: { boxes[$0].weight < boxes[$1].weight })
      else { break }
      let (first, second) = boxes[widest].split()
      boxes[widest] = first
      boxes.append(second)
    }
    var number = [UInt8](repeating: clear, count: 1 << 16)
    for (index, box) in boxes.enumerated() {
      for bin in box.bins { number[bin.index] = UInt8(index) }
    }
    let pixels = colors.map { $0 == unchanged ? clear : number[bin(of: $0)] }
    return (boxes.map(\.total.color), pixels)
  }
}

// MARK: - Compression

private enum LZW {
  static func compress(_ pixels: [UInt8]) -> [UInt8] {
    let reset = 256
    let end = 257
    var bits = Bits()
    var numbers = ColorNumbers()
    var size = 9
    var next = end + 1
    bits.put(reset, size)
    guard let first = pixels.first else { return bits.finish(end, size) }
    var code = Int(first)
    for index in 1..<max(pixels.count, 1) {
      let pixel = pixels[index]
      let key = UInt32(code) << 8 | UInt32(pixel)
      let slot = numbers.slot(of: key)
      if let known = numbers.value(at: slot, for: key) {
        code = Int(known)
        continue
      }
      bits.put(code, size)
      if next < 4096 {
        numbers.set(UInt16(next), for: key, at: slot)
        // The reader learns each sequence one step later.
        if next == 1 << size { size += 1 }
        next += 1
      } else {
        bits.put(reset, size)
        numbers.removeAll()
        size = 9
        next = end + 1
      }
      code = Int(pixel)
    }
    bits.put(code, size)
    // The reader has learned one more sequence from the last code.
    if next < 4096, next == 1 << size { size += 1 }
    return bits.finish(end, size)
  }

  /// Packs codes of changing length into blocks of 255 bytes.
  private struct Bits {
    private var out: [UInt8] = [8, 0]
    private var blockStart = 1
    private var hold = 0
    private var count = 0

    mutating func put(_ code: Int, _ size: Int) {
      hold |= code << count
      count += size
      while count >= 8 { byte() }
    }

    private mutating func byte() {
      if out.count - blockStart == 256 { closeBlock() }
      out.append(UInt8(truncatingIfNeeded: hold))
      hold >>= 8
      count = max(count - 8, 0)
    }

    /// The next block starts with an empty length, which also ends the data.
    private mutating func closeBlock() {
      out[blockStart] = UInt8(out.count - blockStart - 1)
      blockStart = out.count
      out.append(0)
    }

    mutating func finish(_ end: Int, _ size: Int) -> [UInt8] {
      put(end, size)
      if count > 0 { byte() }
      closeBlock()
      return out
    }
  }
}
