import CoreGraphics
import Foundation

/// The kinds of captures offered by the bar at the top of the screen.
enum CaptureKind: CaseIterable, Sendable {
  case screenshot
  case long
  case recording
  case text

  var title: String {
    switch self {
    case .screenshot: tr("截图", "Screenshot")
    case .long: tr("长截图", "Long Screenshot")
    case .recording: tr("录屏", "Record")
    case .text: tr("提取文字", "Copy Text")
    }
  }
}

enum RecordingFormat: String, CaseIterable, Sendable {
  case mp4
  case gif

  var title: String { rawValue.uppercased() }
}

/// What the recording panel offers, remembered for the next recording.
struct RecordingOptions: Equatable, Sendable {
  var format = RecordingFormat.mp4
  var recordsSystemSound = true
  var recordsMicrophone = false
  /// Never remembered: the camera only turns on with a click.
  var showsCamera = false
  var showsPointer = true
  var marksClicks = false
  /// Nil means the default device.
  var microphoneID: String?
  var cameraID: String?

  /// GIFs have no sound track.
  var hasSound: Bool { format == .mp4 && (recordsSystemSound || recordsMicrophone) }
  var showsMouse: Bool { showsPointer || marksClicks }

  /// The switch above the mouse menu: everything off, or the pointer on.
  mutating func toggleMouse() {
    let isOn = !showsMouse
    showsPointer = isOn
    marksClicks = false
  }

  private enum Key {
    static let format = "recordingFormat"
    static let systemSound = "recordingSystemSound"
    static let microphone = "recordingMicrophone"
    static let microphoneID = "recordingMicrophoneID"
    static let cameraID = "recordingCameraID"
    static let pointer = "recordingPointer"
    static let clicks = "recordingClicks"
  }

  static func load(from defaults: UserDefaults = .standard) -> RecordingOptions {
    func flag(_ key: String, _ fallback: Bool) -> Bool {
      defaults.object(forKey: key) == nil ? fallback : defaults.bool(forKey: key)
    }
    var options = RecordingOptions()
    options.format = defaults.string(forKey: Key.format).flatMap(RecordingFormat.init) ?? .mp4
    options.recordsSystemSound = flag(Key.systemSound, true)
    options.recordsMicrophone = flag(Key.microphone, false)
    options.showsPointer = flag(Key.pointer, true)
    options.marksClicks = flag(Key.clicks, false)
    options.microphoneID = defaults.string(forKey: Key.microphoneID)
    options.cameraID = defaults.string(forKey: Key.cameraID)
    return options
  }

  func save(to defaults: UserDefaults = .standard) {
    defaults.set(format.rawValue, forKey: Key.format)
    defaults.set(recordsSystemSound, forKey: Key.systemSound)
    defaults.set(recordsMicrophone, forKey: Key.microphone)
    defaults.set(showsPointer, forKey: Key.pointer)
    defaults.set(marksClicks, forKey: Key.clicks)
    defaults.set(microphoneID, forKey: Key.microphoneID)
    defaults.set(cameraID, forKey: Key.cameraID)
  }
}

/// Time in the recording, which stands still during pauses. In seconds.
struct RecordingClock: Sendable {
  private struct Pause: Sendable {
    let from: Double
    var to: Double?
  }

  private let start: Double
  private var pauses: [Pause] = []

  init(start: Double) {
    self.start = start
  }

  var isPaused: Bool { pauses.last.map { $0.to == nil } ?? false }

  mutating func setPaused(_ paused: Bool, at time: Double) {
    if paused, !isPaused {
      pauses.append(Pause(from: time))
    } else if !paused, isPaused {
      pauses[pauses.count - 1].to = time
    }
  }

  /// Recorded time up to `time`.
  func elapsed(at time: Double) -> Double {
    let lost = pauses.reduce(0) { $0 + max(min($1.to ?? time, time) - $1.from, 0) }
    return max(time - start - lost, 0)
  }

  /// Where something that happened at `time` belongs, if it was recorded at
  /// all. Sound arrives late, so `time` may lie before the latest pause.
  func place(_ time: Double) -> Double? {
    let isHidden = pauses.contains { time >= $0.from && time < ($0.to ?? .infinity) }
    return time >= start && !isHidden ? elapsed(at: time) : nil
  }

  /// "0:07", "12:34", "1:02:03".
  static func label(_ seconds: Double) -> String {
    let total = Int(seconds)
    let (hours, minutes, rest) = (total / 3600, total / 60 % 60, total % 60)
    return hours > 0
      ? String(format: "%d:%02d:%02d", hours, minutes, rest)
      : String(format: "%d:%02d", minutes, rest)
  }
}

/// Sound of one device, 16 bit stereo at 48 kHz, waiting to be mixed. Devices
/// deliver in pieces and may stop when nothing plays; gaps become silence.
struct SoundTrack: Sendable {
  static let rate = 48_000
  /// Two clocks never agree completely. Up to 20 ms, sound is simply joined.
  private static let drift = rate / 50

  /// Position of the first waiting frame.
  private var from = 0
  private(set) var waiting: [Int16] = []

  /// Adds samples that belong at frame `position`.
  mutating func put(_ samples: [Int16], at position: Int) {
    let gap = position - (from + waiting.count / 2)
    if gap > Self.drift {
      // A broken time must not fill the memory.
      guard gap <= Self.rate * 60 else { return }
      waiting.append(contentsOf: repeatElement(0, count: gap * 2))
    }
    let skipped = gap < -Self.drift ? min(-gap * 2, samples.count) : 0
    waiting.append(contentsOf: samples[skipped...])
  }

  /// Adds what is there up to frame `end` onto `sum` and forgets it.
  fileprivate mutating func take(upTo end: Int, onto sum: inout [Int32]) {
    let count = min(max(end - from, 0) * 2, waiting.count)
    for index in 0..<count {
      sum[index] += Int32(waiting[index])
    }
    waiting.removeFirst(count)
    from = max(from, end)
  }

  /// The next piece of the sound in the file.
  static func mix(_ tracks: inout [SoundTrack], from: Int, to: Int) -> [Int16] {
    var sum = [Int32](repeating: 0, count: max(to - from, 0) * 2)
    for index in tracks.indices {
      tracks[index].take(upTo: to, onto: &sum)
    }
    return sum.map { Int16(clamping: $0) }
  }
}

enum RecordingMetrics {
  static let framesPerSecond = 30
  /// Hundredths of a second per GIF frame, the only unit GIF knows: 12.5 fps.
  static let gifDelay = 8
  /// Smaller areas are refused by video encoders.
  static let minimumSide: CGFloat = 64

  /// Size of the video: even numbers, and no larger than encoders accept.
  static func videoSize(width: Int, height: Int) -> (width: Int, height: Int) {
    let long = Double(max(width, height)), short = Double(min(width, height))
    let factor = min(4096 / long, 2304 / short, 1)
    return scaled(width, height, factor, step: 2)
  }

  /// GIFs are shown pixel by pixel and get huge, so Retina screens are brought
  /// down to their nominal size.
  static func gifSize(width: Int, height: Int, scale: CGFloat) -> (width: Int, height: Int) {
    let factor = min(1 / Double(scale), 1280 / Double(max(width, height)), 1)
    return scaled(width, height, factor, step: 1)
  }

  private static func scaled(
    _ width: Int, _ height: Int, _ factor: Double, step: Int
  ) -> (width: Int, height: Int) {
    func side(_ value: Int) -> Int {
      max(Int(Double(value) * factor + 1e-6) / step * step, step)
    }
    return (side(width), side(height))
  }

  /// Generous for still text, small enough to send.
  static func bitrate(width: Int, height: Int) -> Int {
    min(max(width * height * framesPerSecond / 8, 1_500_000), 40_000_000)
  }

  /// Grows to the smallest size that can be recorded and stays inside `bounds`.
  static func recordableRect(_ rect: CGRect, bounds: CGRect) -> CGRect {
    let width = min(max(rect.width, minimumSide), bounds.width)
    let height = min(max(rect.height, minimumSide), bounds.height)
    return CGRect(
      x: min(max(rect.midX - width / 2, bounds.minX), bounds.maxX - width),
      y: min(max(rect.midY - height / 2, bounds.minY), bounds.maxY - height),
      width: width,
      height: height
    )
  }
}

/// A grip on the edge of the recorded area: -1, 0 or 1 in each direction,
/// counted from the lower left.
struct RecordingGrip: Equatable, Sendable {
  let x: Int
  let y: Int

  static let all: [RecordingGrip] = (-1...1).flatMap { y in
    (-1...1).compactMap { x in x == 0 && y == 0 ? nil : RecordingGrip(x: x, y: y) }
  }

  func point(on rect: CGRect) -> CGPoint {
    CGPoint(
      x: rect.midX + CGFloat(x) * rect.width / 2,
      y: rect.midY + CGFloat(y) * rect.height / 2
    )
  }

  /// The whole edge can be dragged, not only the dot in its middle.
  static func hit(_ rect: CGRect, at point: CGPoint, tolerance: CGFloat = 8) -> RecordingGrip? {
    guard rect.insetBy(dx: -tolerance, dy: -tolerance).contains(point) else { return nil }
    func side(_ value: CGFloat, _ low: CGFloat, _ high: CGFloat) -> Int {
      abs(value - low) <= tolerance ? -1 : abs(value - high) <= tolerance ? 1 : 0
    }
    let grip = RecordingGrip(
      x: side(point.x, rect.minX, rect.maxX), y: side(point.y, rect.minY, rect.maxY))
    return grip.x == 0 && grip.y == 0 ? nil : grip
  }

  func resize(_ rect: CGRect, by delta: CGSize, bounds: CGRect) -> CGRect {
    let minimum = RecordingMetrics.minimumSide
    var (left, right, bottom, top) = (rect.minX, rect.maxX, rect.minY, rect.maxY)
    if x < 0 { left = max(min(left + delta.width, right - minimum), bounds.minX) }
    if x > 0 { right = min(max(right + delta.width, left + minimum), bounds.maxX) }
    if y < 0 { bottom = max(min(bottom + delta.height, top - minimum), bounds.minY) }
    if y > 0 { top = min(max(top + delta.height, bottom + minimum), bounds.maxY) }
    return CGRect(x: left, y: bottom, width: right - left, height: top - bottom)
  }
}

enum RecordingLayout {
  /// The round camera picture starts in the lower right corner of the area.
  static func cameraFrame(in area: CGRect) -> CGRect {
    let side = min(max(min(area.width, area.height) * 0.3, 72), 220).rounded()
    return CGRect(x: area.maxX - 16 - side, y: area.minY + 16, width: side, height: side)
  }

  /// In the middle of the area if there is room, else next to it. Stays where
  /// it was dragged to, but on the screen.
  static func panelFrame(
    size: CGSize, area: CGRect, bounds: CGRect, movedTo origin: CGPoint? = nil
  ) -> CGRect {
    if let origin {
      return CGRect(
        x: min(max(origin.x, bounds.minX + 4), bounds.maxX - 4 - size.width).rounded(),
        y: min(max(origin.y, bounds.minY + 4), bounds.maxY - 4 - size.height).rounded(),
        width: size.width, height: size.height)
    }
    let middle = CGRect(
      x: (area.midX - size.width / 2).rounded(), y: (area.midY - size.height / 2).rounded(),
      width: size.width, height: size.height)
    if area.insetBy(dx: 12, dy: 12).contains(middle) { return middle }
    return EditorOverlayLayout.toolbarFrame(
      relativeTo: area, screenBounds: bounds, toolbarSize: size)
  }
}

enum RecordingFile {
  /// Moves the finished file without ever overwriting another one.
  static func store(_ temporary: URL, in directory: URL, at date: Date) throws -> URL {
    let formatter = DateFormatter()
    formatter.locale = Locale(identifier: "en_US_POSIX")
    formatter.dateFormat = "yyyy-MM-dd HH.mm.ss"
    let name = "SnapClip \(formatter.string(from: date))"
    for index in 1...9_999 {
      let suffix = index == 1 ? "" : " \(index)"
      let target = directory.appendingPathComponent(
        "\(name)\(suffix).\(temporary.pathExtension)")
      guard !FileManager.default.fileExists(atPath: target.path) else { continue }
      do {
        try FileManager.default.moveItem(at: temporary, to: target)
        return target
      } catch let error as CocoaError where error.code == .fileWriteFileExists {
        continue
      }
    }
    throw DesktopExportError.noAvailableFilename
  }
}
