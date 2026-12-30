import AVFoundation
import AppKit
import ImageIO
import SwiftUI
import XCTest

@testable import SnapClip

@MainActor
final class RecordingTests: XCTestCase {
  override func setUp() async throws {
    AppLanguage.current = .chinese
    EditorFeature.hidden = []
  }

  func testOptionsSurviveARestartWithoutTheCamera() throws {
    let name = "RecordingTests.\(UUID().uuidString)"
    let defaults = try XCTUnwrap(UserDefaults(suiteName: name))
    defer { defaults.removePersistentDomain(forName: name) }
    XCTAssertEqual(RecordingOptions.load(from: defaults), RecordingOptions())

    var options = RecordingOptions(
      format: .gif, recordsSystemSound: false, recordsMicrophone: true, showsCamera: true,
      showsPointer: false, marksClicks: true, microphoneID: "mic", cameraID: "cam")
    options.save(to: defaults)
    options.showsCamera = false
    XCTAssertEqual(RecordingOptions.load(from: defaults), options)
    options.microphoneID = nil
    options.save(to: defaults)
    XCTAssertNil(RecordingOptions.load(from: defaults).microphoneID)
  }

  func testGIFsAreSilentAndTheMouseSwitchTurnsOffBoth() {
    var options = RecordingOptions()
    XCTAssertTrue(options.hasSound)
    options.format = .gif
    XCTAssertFalse(options.hasSound)
    options.marksClicks = true
    options.toggleMouse()
    XCTAssertFalse(options.showsMouse)
    options.toggleMouse()
    XCTAssertTrue(options.showsPointer)
    XCTAssertFalse(options.marksClicks)
  }

  func testClockLeavesOutPauses() {
    var clock = RecordingClock(start: 100)
    XCTAssertNil(clock.place(90))
    XCTAssertEqual(clock.place(150), 50)
    clock.setPaused(true, at: 200)
    clock.setPaused(true, at: 210)
    XCTAssertEqual(clock.elapsed(at: 260), 100)
    XCTAssertNil(clock.place(260))
    clock.setPaused(false, at: 300)
    XCTAssertFalse(clock.isPaused)
    XCTAssertEqual(clock.elapsed(at: 320), 120)
    XCTAssertEqual(clock.place(180), 80)
    XCTAssertNil(clock.place(250))
    XCTAssertEqual(RecordingClock.label(7.9), "0:07")
    XCTAssertEqual(RecordingClock.label(3723), "1:02:03")
  }

  func testSoundIsJoinedAndGapsAreSilent() {
    var tracks = [SoundTrack(), SoundTrack()]
    tracks[0].put([Int16](repeating: 100, count: 200), at: 0)
    // Ten frames late: joined. Then a real gap.
    tracks[0].put([Int16](repeating: 200, count: 200), at: 110)
    tracks[0].put([Int16](repeating: 300, count: 200), at: 5200)
    tracks[1].put([Int16](repeating: .max, count: 1000), at: 5000)
    let sound = SoundTrack.mix(&tracks, from: 0, to: 5250)
    XCTAssertEqual(sound.count, 10_500)
    XCTAssertTrue(sound[..<200].allSatisfy { $0 == 100 })
    XCTAssertTrue(sound[200..<400].allSatisfy { $0 == 200 })
    XCTAssertTrue(sound[400..<10_000].allSatisfy { $0 == 0 })
    XCTAssertTrue(sound[10_400...].allSatisfy { $0 == .max }, "clipped, not wrapped")
    tracks[0].put([1, 1], at: SoundTrack.rate * 3600)
    XCTAssertTrue(tracks[0].waiting.count <= 200, "nonsense times are ignored")
  }

  func testSizes() {
    XCTAssertTrue(RecordingMetrics.videoSize(width: 1921, height: 1081) == (1920, 1080))
    XCTAssertTrue(RecordingMetrics.videoSize(width: 5120, height: 1440) == (4096, 1152))
    XCTAssertTrue(RecordingMetrics.gifSize(width: 800, height: 600, scale: 2) == (400, 300))
    XCTAssertTrue(RecordingMetrics.gifSize(width: 3840, height: 2160, scale: 1) == (1280, 720))
    let bounds = CGRect(x: 0, y: 0, width: 1000, height: 800)
    let small = RecordingMetrics.recordableRect(
      CGRect(x: 990, y: 5, width: 10, height: 10), bounds: bounds)
    XCTAssertEqual(small.size, CGSize(width: 64, height: 64))
    XCTAssertTrue(bounds.contains(small))
  }

  func testAreaIsResizedByItsEdges() {
    let bounds = CGRect(x: 0, y: 0, width: 1000, height: 800)
    let area = CGRect(x: 100, y: 100, width: 300, height: 200)
    XCTAssertEqual(
      RecordingGrip.hit(area, at: CGPoint(x: 402, y: 170)), RecordingGrip(x: 1, y: 0))
    XCTAssertEqual(
      RecordingGrip.hit(area, at: CGPoint(x: 97, y: 303)), RecordingGrip(x: -1, y: 1))
    XCTAssertNil(RecordingGrip.hit(area, at: CGPoint(x: 250, y: 200)))
    XCTAssertEqual(
      RecordingGrip(x: 1, y: 1).resize(
        area, by: CGSize(width: -500, height: 900), bounds: bounds),
      CGRect(x: 100, y: 100, width: 64, height: 700))
  }

  func testPanelMovesOutOfSmallAreas() {
    let bounds = CGRect(x: 0, y: 0, width: 1440, height: 900)
    let size = CGSize(width: 336, height: 170)
    let large = CGRect(x: 200, y: 200, width: 800, height: 500)
    let inside = RecordingLayout.panelFrame(size: size, area: large, bounds: bounds)
    XCTAssertEqual(inside.midX, large.midX)
    XCTAssertEqual(inside.midY, large.midY)
    let small = CGRect(x: 200, y: 400, width: 200, height: 100)
    let outside = RecordingLayout.panelFrame(size: size, area: small, bounds: bounds)
    XCTAssertFalse(outside.intersects(small))
    XCTAssertTrue(bounds.contains(outside))
    let moved = RecordingLayout.panelFrame(
      size: size, area: large, bounds: bounds, movedTo: CGPoint(x: 2000, y: 50))
    XCTAssertEqual(moved, CGRect(x: 1100, y: 50, width: 336, height: 170))
  }

  /// Sends real mouse events: the panel has to hand them on.
  func testPanelCanBeDragged() throws {
    let area = CGRect(x: 150, y: 80, width: 600, height: 400)
    let view = RecordingSetupView(
      displaySnapshot: try blankSnapshot(), area: area, options: RecordingOptions())
    let window = NSWindow(
      contentRect: view.frame, styleMask: [.borderless], backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = view
    // A window that is not on screen drops mouse events.
    window.orderFrontRegardless()
    defer { window.close() }
    view.layoutSubtreeIfNeeded()
    let panel = try XCTUnwrap(
      view.subviews.first { $0 is FirstMouseHostingView<RecordingSetupPanel> })
    func send(_ type: NSEvent.EventType, _ point: CGPoint) throws {
      window.sendEvent(
        try XCTUnwrap(
          NSEvent.mouseEvent(
            with: type, location: point, modifierFlags: [], timestamp: 0,
            windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1,
            pressure: 1)))
    }
    // The margin of the panel, then the name of the format row.
    for inset in [CGFloat(5), 30] {
      let old = panel.frame
      let start = CGPoint(x: old.minX + inset, y: old.midY)
      try send(.leftMouseDown, start)
      try send(.leftMouseDragged, CGPoint(x: start.x + 40, y: start.y - 30))
      try send(.leftMouseUp, CGPoint(x: start.x + 40, y: start.y - 30))
      view.layoutSubtreeIfNeeded()
      XCTAssertEqual(panel.frame, old.offsetBy(dx: 40, dy: -30))
      XCTAssertFalse(panel.isHidden)
    }
    XCTAssertEqual(view.area, area)
    // The controls still get their clicks.
    let gif = CGPoint(x: panel.frame.minX + 138, y: panel.frame.midY + 3.5)
    try send(.leftMouseDown, gif)
    try send(.leftMouseUp, gif)
    XCTAssertEqual(view.model.options.format, .gif)
  }

  func testFilesNeverReplaceEachOther() throws {
    let folder = FileManager.default.temporaryDirectory
      .appendingPathComponent(UUID().uuidString)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: folder) }
    let date = Date()
    var names: Set<String> = []
    for text in ["a", "b", "c"] {
      let source = folder.appendingPathComponent("recording.mp4")
      try text.write(to: source, atomically: true, encoding: .utf8)
      let stored = try RecordingFile.store(source, in: folder, at: date)
      XCTAssertEqual(try String(contentsOf: stored, encoding: .utf8), text)
      names.insert(stored.lastPathComponent)
    }
    XCTAssertEqual(names.count, 3)
    XCTAssertTrue(names.allSatisfy { $0.hasPrefix("SnapClip ") && $0.hasSuffix(".mp4") })
  }

  func testGIFCanBeReadBackExactly() throws {
    let (width, height) = (150, 90)
    var data = Data()
    let encoder = try GIFEncoder(width: width, height: height) { data.append($0) }
    var pictures: [[UInt32]] = []
    for step in 0..<6 {
      var picture = [UInt32](repeating: 0xF4F1ED, count: width * height)
      for y in 20..<60 {
        for x in 0..<40 {
          picture[y * width + x + step * 20] = UInt32(x / 4) << 20 | UInt32(y / 4) << 4
        }
      }
      try encoder.add(picture, delay: 8)
      pictures.append(picture)
    }
    encoder.hold(100)
    try encoder.finish()

    let source = try XCTUnwrap(CGImageSourceCreateWithData(data as CFData, nil))
    XCTAssertEqual(CGImageSourceGetCount(source), 6)
    for (index, picture) in pictures.enumerated() {
      let image = try XCTUnwrap(CGImageSourceCreateImageAtIndex(source, index, nil))
      XCTAssertEqual(try pixels(of: image), picture, "frame \(index)")
    }
    let last = CGImageSourceCopyPropertiesAtIndex(source, 5, nil) as? [CFString: Any]
    let gif = last?[kCGImagePropertyGIFDictionary] as? [CFString: Any]
    XCTAssertEqual(
      try XCTUnwrap(gif?[kCGImagePropertyGIFUnclampedDelayTime] as? Double), 1.08,
      accuracy: 0.001)
  }

  private func pixels(of image: CGImage) throws -> [UInt32] {
    var data = [UInt32](repeating: 0, count: image.width * image.height)
    let info =
      CGImageAlphaInfo.noneSkipFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue
    let space = try XCTUnwrap(image.colorSpace)
    data.withUnsafeMutableBytes {
      let context = CGContext(
        data: $0.baseAddress, width: image.width, height: image.height, bitsPerComponent: 8,
        bytesPerRow: image.width * 4, space: space, bitmapInfo: info)
      context?.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
    }
    return data.map { $0 & 0xFF_FFFF }
  }

  // MARK: On a real display

  /// Records a window that changes color, with a pause in the middle.
  func testRecordsARealWindow() async throws {
    try XCTSkipUnless(CGPreflightScreenCaptureAccess(), "No screen recording permission")
    for format in RecordingFormat.allCases {
      let file = try await record(format)
      defer { try? FileManager.default.removeItem(at: file) }
      if let directory = ProcessInfo.processInfo.environment["SNAPCLIP_SHOT_DIR"] {
        try FileManager.default.copyItem(
          at: file,
          to: URL(fileURLWithPath: directory)
            .appendingPathComponent("recording.\(format.rawValue)"))
      }
      switch format {
      case .mp4: try await check(movie: file)
      case .gif: try check(gif: file)
      }
    }
  }

  private func record(_ format: RecordingFormat) async throws -> URL {
    let screen = try XCTUnwrap(NSScreen.main)
    let displayID = try XCTUnwrap(
      screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? CGDirectDisplayID)
    let window = NSPanel(
      contentRect: CGRect(
        x: screen.visibleFrame.minX + 10, y: screen.visibleFrame.minY + 60,
        width: 301, height: 200),
      styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.level = .screenSaver
    window.backgroundColor = .red
    window.orderFrontRegardless()
    defer { window.close() }
    try await Task.sleep(for: .milliseconds(300))

    // Recording with our own window needs it to be named, like the camera.
    let engine = RecordingEngine(
      region: LongCaptureRegion(
        displayID: displayID, displayFrame: screen.frame,
        rect: window.frame.offsetBy(dx: -screen.frame.minX, dy: -screen.frame.minY),
        pointScale: screen.backingScaleFactor),
      options: RecordingOptions(format: format),
      includedWindows: [CGWindowID(window.windowNumber)],
      onInterruption: { XCTFail("The recording was interrupted") })
    try await engine.start()
    try await Task.sleep(for: .seconds(1))
    engine.setPaused(true)
    try await Task.sleep(for: .milliseconds(200))
    let paused = engine.elapsed
    try await Task.sleep(for: .seconds(1))
    XCTAssertEqual(engine.elapsed, paused)
    window.backgroundColor = .blue
    window.displayIfNeeded()
    engine.setPaused(false)
    try await Task.sleep(for: .seconds(1))
    let length = engine.elapsed
    let folder = FileManager.default.temporaryDirectory
    let file = try await engine.finish(in: folder, at: Date())
    print("RECORDING_LIVE \(format) \(length) s \(file.lastPathComponent)")
    XCTAssertGreaterThan(length, 1.2)
    XCTAssertLessThan(length, 3)
    return file
  }

  private func check(movie file: URL) async throws {
    let asset = AVURLAsset(url: file)
    let duration = try await asset.load(.duration).seconds
    XCTAssertGreaterThan(duration, 1.2)
    XCTAssertLessThan(duration, 3)
    let video = try await asset.loadTracks(withMediaType: .video)
    let size = try await XCTUnwrap(video.first).load(.naturalSize)
    XCTAssertEqual(Int(size.width) % 2, 0)
    let sound = try await asset.loadTracks(withMediaType: .audio)
    XCTAssertEqual(sound.count, 1)
    let soundLength = try await XCTUnwrap(sound.first).load(.timeRange).duration.seconds
    XCTAssertEqual(soundLength, duration, accuracy: 0.3)

    let generator = AVAssetImageGenerator(asset: asset)
    generator.requestedTimeToleranceBefore = .zero
    generator.requestedTimeToleranceAfter = .zero
    for (time, isRed) in [(0.1, true), (duration - 0.2, false)] {
      let image = try await generator.image(
        at: CMTime(seconds: time, preferredTimescale: 600)).image
      try assertColor(of: image, isRed: isRed)
    }
  }

  private func check(gif file: URL) throws {
    let source = try XCTUnwrap(CGImageSourceCreateWithURL(file as CFURL, nil))
    let count = CGImageSourceGetCount(source)
    XCTAssertGreaterThan(count, 1)
    for (index, isRed) in [(0, true), (count - 1, false)] {
      let image = try XCTUnwrap(CGImageSourceCreateImageAtIndex(source, index, nil))
      XCTAssertEqual(image.width, 301)
      try assertColor(of: image, isRed: isRed)
    }
  }

  private func assertColor(of image: CGImage, isRed: Bool) throws {
    let bitmap = NSBitmapImageRep(cgImage: image)
    let color = try XCTUnwrap(
      bitmap.colorAt(x: image.width / 2, y: image.height / 2)?.usingColorSpace(.sRGB))
    let (strong, weak) =
      isRed
      ? (color.redComponent, color.blueComponent) : (color.blueComponent, color.redComponent)
    XCTAssertGreaterThan(strong, 0.8, "\(color)")
    XCTAssertLessThan(weak, 0.25, "\(color)")
  }

  // MARK: Looks

  /// Renders the new controls so their look can be checked by eye.
  func testRendersTheControls() throws {
    for symbol in [
      "speaker.wave.2", "mic", "video", "cursorarrow.rays", "chevron.down", "pause.fill",
      "play.fill", "stop.fill", "xmark", "folder", "record.circle", "stop.circle",
    ] {
      XCTAssertNotNil(NSImage(systemSymbolName: symbol, accessibilityDescription: nil), symbol)
    }
    let snapshot = try blankSnapshot()

    for language in [AppLanguage.chinese, .english] {
      AppLanguage.current = language
      for format in RecordingFormat.allCases {
        let view = RecordingSetupView(
          displaySnapshot: snapshot, area: CGRect(x: 150, y: 80, width: 600, height: 400),
          options: RecordingOptions(format: format, marksClicks: format == .gif))
        let bar = CaptureModeBar { _ in }
        bar.model.kind = .recording
        bar.attach(to: view, topInset: 0)
        if format == .gif {
          view.model.openMenu = .mouse
        } else {
          view.model.error = tr("没有找到麦克风", "No microphone found")
        }
        try attach(snapshot: view, name: "recording-setup-\(format)-\(language)")
        XCTAssertTrue(view.closeMenu() == (format == .gif))
      }

      for note in WhatsNew.notes {
        XCTAssertNotNil(NSImage(systemSymbolName: note.symbol, accessibilityDescription: nil))
      }
      let news = NSHostingView(rootView: WhatsNewView {})
      news.frame = CGRect(origin: .zero, size: news.fittingSize)
      try attach(snapshot: news, name: "whats-new-\(language)")

      let model = RecordingControlModel()
      model.time = "1:23"
      func bar(_ name: String) throws {
        let view = NSHostingView(
          rootView: RecordingControlBar(
            model: model, hintIsAbove: false, onPause: {}, onDiscard: {}, onStop: {},
            onShow: {}, onClose: {}
          ).background(Color.gray))
        view.frame = CGRect(origin: .zero, size: RecordingControlBar.windowSize)
        try attach(snapshot: view, name: "recording-\(name)-\(language)")
      }
      try bar("bar")
      model.isPaused = true
      model.asksToDiscard = true
      try bar("bar-discard")
      model.asksToDiscard = false
      model.state = .saved(URL(fileURLWithPath: "/tmp/a.mp4"))
      try bar("bar-saved")
    }
  }

  private func blankSnapshot() throws -> FrozenDisplaySnapshot {
    let size = CGSize(width: 900, height: 600)
    let context = try XCTUnwrap(
      CGContext(
        data: nil, width: 900, height: 600, bitsPerComponent: 8, bytesPerRow: 0,
        space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
    context.setFillColor(CGColor(red: 0.8, green: 0.9, blue: 0.85, alpha: 1))
    context.fill(CGRect(origin: .zero, size: size))
    return FrozenDisplaySnapshot(
      displayID: 1, frameInAppKitPoints: CGRect(origin: .zero, size: size),
      image: try CaptureImage(cgImage: try XCTUnwrap(context.makeImage()), pointScale: 1))
  }

  private func attach(snapshot view: NSView, name: String) throws {
    let window = NSWindow(
      contentRect: view.frame, styleMask: [.borderless], backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.appearance = NSAppearance(named: .aqua)
    window.contentView = view
    defer { window.close() }
    view.layoutSubtreeIfNeeded()
    RunLoop.main.run(until: Date().addingTimeInterval(0.1))
    view.layoutSubtreeIfNeeded()
    let bitmap = try XCTUnwrap(view.bitmapImageRepForCachingDisplay(in: view.bounds))
    view.cacheDisplay(in: view.bounds, to: bitmap)
    let png = try XCTUnwrap(bitmap.representation(using: .png, properties: [:]))
    let attachment = XCTAttachment(data: png, uniformTypeIdentifier: "public.png")
    attachment.name = name
    attachment.lifetime = .keepAlways
    add(attachment)
    if let directory = ProcessInfo.processInfo.environment["SNAPCLIP_SHOT_DIR"] {
      try png.write(to: URL(fileURLWithPath: directory).appendingPathComponent("\(name).png"))
    }
  }
}
