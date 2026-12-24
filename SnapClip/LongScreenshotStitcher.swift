import CoreGraphics
import Darwin
import Foundation

/// Reduced copy of one frame used only for matching: every pixel row becomes
/// a handful of brightness cells plus flags for cells that differ from the row
/// above. Rows without any flag (blank background) say nothing about movement.
struct LongScreenshotSignature {
  static let maximumCells = 64
  static let tolerance: UInt8 = 6
  private static let samplesPerCell = 8

  let rows: Int
  let cells: Int
  let values: [UInt8]
  let activity: [UInt8]

  init(pixels: UnsafeRawPointer, width: Int, height: Int, bytesPerRow: Int) {
    let cells = min(Self.maximumCells, width)
    let samples = min(Self.samplesPerCell, max(width / cells, 1))
    var offsets: [Int] = []
    offsets.reserveCapacity(cells * samples)
    for cell in 0..<cells {
      let start = cell * width / cells
      let length = max((cell + 1) * width / cells - start, 1)
      for sample in 0..<samples {
        offsets.append((start + sample * length / samples) * 4)
      }
    }

    self.rows = height
    self.cells = cells
    let values = [UInt8](unsafeUninitializedCapacity: cells * height) { output, count in
      offsets.withUnsafeBufferPointer { offsets in
        for y in 0..<height {
          let row = pixels.advanced(by: y * bytesPerRow)
            .assumingMemoryBound(to: UInt8.self)
          for cell in 0..<cells {
            var sum = 0
            for sample in 0..<samples {
              let pixel = row + offsets[cell * samples + sample]
              sum &+= Int(pixel[0]) &+ 2 &* Int(pixel[1]) &+ Int(pixel[2])
            }
            output[y * cells + cell] = UInt8(truncatingIfNeeded: sum / (4 * samples))
          }
        }
      }
      count = cells * height
    }
    self.activity = [UInt8](unsafeUninitializedCapacity: cells * height) { output, count in
      values.withUnsafeBufferPointer { values in
        for index in 0..<min(cells, cells * height) {
          output[index] = 0
        }
        for index in cells..<max(cells, cells * height) {
          let a = values[index]
          let b = values[index - cells]
          output[index] = (a > b ? a &- b : b &- a) > Self.tolerance ? 1 : 0
        }
      }
      count = cells * height
    }
    self.values = values
  }
}

/// How one frame relates to an earlier frame of the same region.
enum LongScreenshotMotion: Equatable {
  /// Nothing scrolled. `isReliable` is false when part of the frame changed.
  case still(isReliable: Bool)
  /// Content moved up by `offset` rows (negative: moved down). Rows outside
  /// `moving` looked the same in both frames, e.g. fixed bars.
  case scrolled(offset: Int, moving: Range<Int>, columns: [UInt8])
  case unknown
}

enum LongScreenshotMatcher {
  private static let anchorCount = 32
  private static let candidateCount = 12

  static func motion(
    from previous: LongScreenshotSignature,
    to next: LongScreenshotSignature
  ) -> LongScreenshotMotion {
    guard previous.rows == next.rows, previous.cells == next.cells else {
      return .unknown
    }
    let comparison = Comparison(previous: previous, next: next)
    guard let change = comparison.change() else {
      return .still(isReliable: true)
    }

    // A caret or a hover highlight changes only a sliver of the frame.
    if change.rows.count >= max(24, next.rows / 10),
      let offset = comparison.offset(rows: change.rows, columns: change.columns)
    {
      return .scrolled(offset: offset, moving: change.rows, columns: change.columns)
    }

    let still = comparison.stillScore()
    guard still.fraction >= 0.5 else { return .unknown }
    // A near miss may be a scroll that could not be measured. Only an almost
    // identical frame may replace the reference, or that scroll would be lost.
    return .still(isReliable: still.exactness >= 0.98)
  }

  private struct Score {
    private(set) var matches = 0
    private(set) var total = 0
    private var activeCells = 0
    private var differentCells = 0

    var fraction: Double {
      total == 0 ? 0 : Double(matches) / Double(total)
    }

    var exactness: Double {
      guard activeCells > 0 else { return 0 }
      return max(0, 1 - Double(differentCells) / Double(activeCells))
    }

    /// Lines of a list or log can look alike apart from a number, so even a
    /// small share of differing cells weighs more than a larger overlap.
    var value: Double {
      Double(matches) * fraction * pow(exactness, 16)
    }

    /// Rows without detail match anything and are left out.
    mutating func add(_ row: (active: Int, different: Int)) {
      guard row.active > 0 else { return }
      total += 1
      activeCells += row.active
      differentCells += row.different
      if row.different * 4 <= row.active {
        matches += 1
      }
    }
  }

  private struct Comparison {
    let previous: LongScreenshotSignature
    let next: LongScreenshotSignature

    var rows: Int { next.rows }
    var cells: Int { next.cells }

    /// Rows and columns that differ when the frames are laid on each other.
    /// Fixed sidebars and bars drop out here.
    func change() -> (rows: Range<Int>, columns: [UInt8])? {
      var counts = [Int](repeating: 0, count: cells)
      previous.values.withUnsafeBufferPointer { a in
        next.values.withUnsafeBufferPointer { b in
          for y in 0..<rows {
            for cell in 0..<cells {
              let index = y * cells + cell
              counts[cell] &+= Self.differs(a[index], b[index]) ? 1 : 0
            }
          }
        }
      }
      let columns = counts.map { UInt8($0 >= 2 ? 1 : 0) }
      guard columns.contains(1) else { return nil }

      func changed(_ y: Int) -> Bool {
        (0..<cells).contains { cell in
          columns[cell] == 1
            && Self.differs(
              previous.values[y * cells + cell],
              next.values[y * cells + cell]
            )
        }
      }
      guard
        let first = (0..<rows).first(where: changed),
        let last = (0..<rows).last(where: changed)
      else {
        return nil
      }
      return (first..<(last + 1), columns)
    }

    /// Compares both frames as if nothing had scrolled.
    func stillScore() -> Score {
      let all = [UInt8](repeating: 1, count: cells)
      return score(offset: 0, rows: 0..<rows, columns: all)
    }

    func offset(rows region: Range<Int>, columns: [UInt8]) -> Int? {
      let anchors = anchorRows(in: region, columns: columns)
      guard anchors.count >= 2 else { return nil }

      let limit = region.count - max(16, region.count / 12)
      guard limit > 0 else { return nil }
      var candidates: [(offset: Int, score: Double)] = []
      for distance in 1...limit {
        for offset in [distance, -distance] {
          var score = Score()
          for y in anchors where region.contains(y + offset) {
            score.add(compare(previousRow: y + offset, nextRow: y, columns: columns))
          }
          guard score.matches > 0 else { continue }
          candidates.append((offset, score.value))
        }
      }
      candidates.sort {
        $0.score != $1.score
          ? $0.score > $1.score
          : abs($0.offset) < abs($1.offset)
      }

      var best: (offset: Int, score: Double)?
      for candidate in candidates.prefix(LongScreenshotMatcher.candidateCount) {
        let result = score(offset: candidate.offset, rows: region, columns: columns)
        // A small overlap has to match better, or a coincidence would do.
        let overlap = region.count - abs(candidate.offset)
        let required = overlap * 2 >= region.count ? 0.6 : 0.8
        // So does a match that rests on only a few detailed rows.
        guard
          result.fraction >= required,
          result.matches >= 12 || (result.matches >= 4 && result.exactness >= 0.95)
        else { continue }
        if best.map({ result.value > $0.score }) ?? true {
          best = (candidate.offset, result.value)
        }
      }
      return best?.offset
    }

    /// The busiest row of each slice of the region.
    private func anchorRows(in region: Range<Int>, columns: [UInt8]) -> [Int] {
      let slices = min(LongScreenshotMatcher.anchorCount, region.count)
      return (0..<slices).compactMap { slice in
        let start = region.lowerBound + slice * region.count / slices
        let end = region.lowerBound + (slice + 1) * region.count / slices
        var best: (row: Int, count: Int)?
        for y in start..<end {
          var count = 0
          for cell in 0..<cells {
            count += Int(next.activity[y * cells + cell] & columns[cell])
          }
          if count > (best?.count ?? 0) {
            best = (y, count)
          }
        }
        return best?.row
      }
    }

    private func score(
      offset: Int,
      rows region: Range<Int>,
      columns: [UInt8]
    ) -> Score {
      var result = Score()
      for y in region where region.contains(y + offset) {
        result.add(compare(previousRow: y + offset, nextRow: y, columns: columns))
      }
      return result
    }

    /// Counts the cells with detail in either row and the cells that differ.
    private func compare(
      previousRow: Int,
      nextRow: Int,
      columns: [UInt8]
    ) -> (active: Int, different: Int) {
      let cells = cells
      return previous.values.withUnsafeBufferPointer { a in
        next.values.withUnsafeBufferPointer { b in
          previous.activity.withUnsafeBufferPointer { activityA in
            next.activity.withUnsafeBufferPointer { activityB in
              columns.withUnsafeBufferPointer { columns in
                let startA = previousRow * cells
                let startB = nextRow * cells
                var active: UInt8 = 0
                var different: UInt8 = 0
                for cell in 0..<cells {
                  let used = columns[cell]
                  active &+= (activityA[startA + cell] | activityB[startB + cell]) & used
                  different &+= (Self.differs(a[startA + cell], b[startB + cell]) ? 1 : 0)
                    & used
                }
                return (Int(active), Int(different))
              }
            }
          }
        }
      }
    }

    @inline(__always)
    private static func differs(_ a: UInt8, _ b: UInt8) -> Bool {
      (a > b ? a &- b : b &- a) > LongScreenshotSignature.tolerance
    }
  }
}

/// Zero-filled memory whose pages are only backed once they are written, so
/// room for the longest screenshot costs nothing up front.
private final class LongScreenshotStorage {
  let base: UnsafeMutableRawPointer
  private let length: Int

  init?(length: Int) {
    let memory = mmap(nil, length, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON, -1, 0)
    guard let memory, memory != MAP_FAILED else { return nil }
    self.base = memory
    self.length = length
  }

  deinit {
    munmap(base, length)
  }
}

/// Joins successive BGRA frames of one screen region into a tall image.
///
/// Frames get a position on an endless vertical strip. A frame that reaches
/// past the strip is written from the middle of its overlap outwards. Anything
/// fixed to the screen (top bar, bottom bar, floating button) is therefore
/// overwritten by real content as scrolling goes on and appears only once.
final class LongScreenshotStitcher {
  enum Outcome: Equatable {
    case started
    case unchanged
    case moved
    case lost
    case full
  }

  static let maximumHeight = 30_000
  static let maximumPixels = 60_000_000

  let width: Int
  let frameHeight: Int
  let heightLimit: Int

  private let rowBytes: Int
  private let storage: LongScreenshotStorage
  private var reference: LongScreenshotSignature?
  private var position = 0
  private var top = 0
  private var bottom = 0
  private var isFull = false
  private var grewUpwards = false

  init?(width: Int, frameHeight: Int, maximumHeight: Int = maximumHeight) {
    guard width > 0, frameHeight > 0 else { return nil }
    let limit = max(min(maximumHeight, Self.maximumPixels / width), frameHeight)
    guard let storage = LongScreenshotStorage(length: limit * 2 * width * 4) else {
      return nil
    }
    self.width = width
    self.frameHeight = frameHeight
    self.heightLimit = limit
    self.rowBytes = width * 4
    self.storage = storage
  }

  var height: Int { bottom - top }

  func append(pixels: UnsafeRawPointer, bytesPerRow: Int) -> Outcome {
    guard !isFull else { return .full }
    let signature = LongScreenshotSignature(
      pixels: pixels,
      width: width,
      height: frameHeight,
      bytesPerRow: bytesPerRow
    )
    guard let reference else {
      self.reference = signature
      bottom = frameHeight
      write(rows: 0..<frameHeight, from: pixels, bytesPerRow: bytesPerRow)
      return .started
    }

    switch LongScreenshotMatcher.motion(from: reference, to: signature) {
    case .still(let isReliable):
      if isReliable { self.reference = signature }
      return .unchanged
    case .unknown:
      return .lost
    case .scrolled(let offset, let moving, let columns):
      let previousPosition = position
      position += offset
      guard
        extend(
          pixels: pixels,
          bytesPerRow: bytesPerRow,
          moving: moving,
          columns: columns,
          signature: signature
        )
      else {
        position = previousPosition
        return .lost
      }
      self.reference = signature
      return isFull ? .full : .moved
    }
  }

  /// Returns false when the frame would leave a gap on the strip.
  private func extend(
    pixels: UnsafeRawPointer,
    bytesPerRow: Int,
    moving: Range<Int>,
    columns: [UInt8],
    signature: LongScreenshotSignature
  ) -> Bool {
    let below = position + frameHeight - bottom
    if below > 0 {
      let fresh = (moving.upperBound - below)..<moving.upperBound
      guard fresh.lowerBound > moving.lowerBound else { return false }
      let tail = moving.upperBound..<frameHeight
      let isTailBlank = isBlank(tail, columns: columns, signature: signature)
      let margin = isTailBlank ? (frameHeight - below)..<frameHeight : fresh
      if below < frameHeight / 3,
        isBlank(margin, columns: columns, signature: signature)
      {
        return true
      }

      let seam = moving.lowerBound + (fresh.lowerBound - moving.lowerBound) / 2
      let end = min(frameHeight, top + heightLimit - position)
      isFull = end < frameHeight
      write(rows: seam..<max(seam, end), from: pixels, bytesPerRow: bytesPerRow)
      bottom = position + end
      grewUpwards = false
      return true
    }

    let above = top - position
    if above > 0 {
      let fresh = moving.lowerBound..<(moving.lowerBound + above)
      guard fresh.upperBound < moving.upperBound else { return false }
      let head = 0..<moving.lowerBound
      let isHeadBlank = isBlank(head, columns: columns, signature: signature)
      let margin = isHeadBlank ? 0..<above : fresh
      if above < frameHeight / 3,
        isBlank(margin, columns: columns, signature: signature)
      {
        return true
      }

      let seam = fresh.upperBound + (moving.upperBound - fresh.upperBound) / 2
      let start = max(0, bottom - heightLimit - position)
      isFull = start > 0
      write(rows: min(start, seam)..<seam, from: pixels, bytesPerRow: bytesPerRow)
      top = position + start
      grewUpwards = true
    }
    return true
  }

  /// Newly revealed blank rows are held back until content follows, because
  /// the elastic bounce at the end of a page shows space that is not on it.
  /// One edge line, such as the end of the page itself, still counts as blank.
  private func isBlank(
    _ rows: Range<Int>,
    columns: [UInt8],
    signature: LongScreenshotSignature
  ) -> Bool {
    var detailed = 0
    for y in rows {
      let start = y * signature.cells
      if (0..<signature.cells).contains(where: {
        signature.activity[start + $0] & columns[$0] == 1
      }) {
        detailed += 1
        if detailed > 1 { return false }
      }
    }
    return true
  }

  private func write(rows: Range<Int>, from pixels: UnsafeRawPointer, bytesPerRow: Int) {
    for y in rows {
      address(ofRow: position + y).copyMemory(
        from: pixels.advanced(by: y * bytesPerRow),
        byteCount: rowBytes
      )
    }
  }

  /// The strip can grow both ways from the first frame.
  private func address(ofRow row: Int) -> UnsafeMutableRawPointer {
    storage.base.advanced(by: (row + heightLimit - frameHeight) * rowBytes)
  }

  // MARK: Output

  /// The finished image shares the stitcher's memory; do not append after it.
  func makeImage(colorSpace: CGColorSpace) -> CGImage? {
    image(rows: top..<bottom, colorSpace: colorSpace)
  }

  /// A small picture of the end that grew last.
  func makePreview(maximumSize: CGSize, colorSpace: CGColorSpace) -> CGImage? {
    guard height > 0, maximumSize.width >= 1, maximumSize.height >= 1 else { return nil }
    let visible = min(
      height,
      max(1, Int(CGFloat(width) * maximumSize.height / maximumSize.width))
    )
    let rows = grewUpwards ? top..<(top + visible) : (bottom - visible)..<bottom
    let scale = min(
      1,
      maximumSize.width / CGFloat(width),
      maximumSize.height / CGFloat(visible)
    )
    let outputWidth = max(1, Int(CGFloat(width) * scale))
    let outputHeight = max(1, Int(CGFloat(visible) * scale))
    guard
      let source = image(rows: rows, colorSpace: colorSpace),
      let context = CGContext(
        data: nil,
        width: outputWidth,
        height: outputHeight,
        bitsPerComponent: 8,
        bytesPerRow: 0,
        space: colorSpace,
        bitmapInfo: Self.bitmapInfo.rawValue
      )
    else {
      return nil
    }
    context.interpolationQuality = .low
    context.draw(source, in: CGRect(x: 0, y: 0, width: outputWidth, height: outputHeight))
    return context.makeImage()
  }

  private static let bitmapInfo = CGBitmapInfo(
    rawValue: CGImageAlphaInfo.noneSkipFirst.rawValue
      | CGBitmapInfo.byteOrder32Little.rawValue
  )

  private func image(rows: Range<Int>, colorSpace: CGColorSpace) -> CGImage? {
    guard !rows.isEmpty else { return nil }
    let owner = Unmanaged.passRetained(storage)
    guard
      let provider = CGDataProvider(
        dataInfo: owner.toOpaque(),
        data: address(ofRow: rows.lowerBound),
        size: rows.count * rowBytes,
        releaseData: { info, _, _ in
          guard let info else { return }
          Unmanaged<LongScreenshotStorage>.fromOpaque(info).release()
        }
      )
    else {
      owner.release()
      return nil
    }
    return CGImage(
      width: width,
      height: rows.count,
      bitsPerComponent: 8,
      bitsPerPixel: 32,
      bytesPerRow: rowBytes,
      space: colorSpace,
      bitmapInfo: Self.bitmapInfo,
      provider: provider,
      decode: nil,
      shouldInterpolate: true,
      intent: .defaultIntent
    )
  }
}
