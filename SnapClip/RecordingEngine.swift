@preconcurrency import AVFoundation
import CoreGraphics
import CoreMedia
import CoreVideo
import Foundation
import ScreenCaptureKit

enum RecordingError: LocalizedError, Equatable {
  case nothingRecorded
  case microphoneUnavailable
  case writingFailed(String)

  var errorDescription: String? {
    switch self {
    case .nothingRecorded:
      tr("没有录到画面。", "Nothing was recorded.")
    case .microphoneUnavailable:
      tr("麦克风用不了。", "The microphone isn't available.")
    case .writingFailed(let reason):
      tr("无法写入文件：\(reason)", "Couldn't write the file: \(reason)")
    }
  }
}

/// Records one region of a display to a file. It knows nothing about windows.
/// Mutable state is only touched on `queue`.
final class RecordingEngine: NSObject, @unchecked Sendable {
  /// How long sound may take to arrive before it is written.
  private static let latency = 0.25

  private let region: LongCaptureRegion
  private let options: RecordingOptions
  private let onInterruption: @Sendable () -> Void
  private let onMicrophoneFailure: @Sendable () -> Void
  private let queue = DispatchQueue(label: "SnapClip.recording", qos: .userInitiated)
  private let directory: URL

  private var clock = RecordingClock(start: RecordingEngine.now)
  private var stream: SCStream?
  private var microphone: MicrophoneSource?
  private var output: (any RecordingOutput)?
  private var timer: DispatchSourceTimer?
  private var systemSound = SoundTrack()
  private var microphoneSound = SoundTrack()
  /// Sound frames already written.
  private var writtenSound = 0
  /// The latest picture, kept to write it again when nothing changes.
  private var picture: CVPixelBuffer?
  private var pictureIsNew = false
  private var isStopped = false
  private var failure: (any Error)?

  /// `includedWindows` are windows of this app that belong in the picture.
  /// `ownWindows` false records every window, for tests.
  private let includedWindows: Set<CGWindowID>
  private let excludesOwnWindows: Bool

  init(
    region: LongCaptureRegion,
    options: RecordingOptions,
    includedWindows: Set<CGWindowID> = [],
    excludesOwnWindows: Bool = true,
    onInterruption: @escaping @Sendable () -> Void,
    onMicrophoneFailure: @escaping @Sendable () -> Void = {}
  ) {
    self.region = region
    self.options = options
    self.includedWindows = includedWindows
    self.excludesOwnWindows = excludesOwnWindows
    self.onInterruption = onInterruption
    self.onMicrophoneFailure = onMicrophoneFailure
    directory = FileManager.default.temporaryDirectory
      .appendingPathComponent("SnapClip-recording-\(UUID().uuidString)", isDirectory: true)
    super.init()
  }

  private static var now: Double {
    CMClockGetTime(CMClockGetHostTimeClock()).seconds
  }

  var elapsed: Double {
    // It counts from the first picture.
    queue.sync { picture == nil ? 0 : clock.elapsed(at: Self.now) }
  }

  func setPaused(_ paused: Bool) {
    queue.async { [self] in
      guard !isStopped else { return }
      clock.setPaused(paused, at: Self.now)
      // The screen may have changed in the meantime.
      pictureIsNew = true
    }
  }

  // MARK: Start

  func start() async throws {
    let content = try await SCShareableContent.excludingDesktopWindows(
      false, onScreenWindowsOnly: false)
    guard let display = content.displays.first(where: { $0.displayID == region.displayID })
    else {
      throw CaptureGeometryError.displayUnavailable(region.displayID)
    }
    let filter = SCContentFilter(
      display: display,
      excludingApplications: excludesOwnWindows
        ? content.applications.filter { $0.processID == getpid() } : [],
      exceptingWindows: content.windows.filter { includedWindows.contains($0.windowID) }
    )

    let pixels = try CaptureGeometry.validatedPixelSize(
      sizeInPoints: region.rect.size, pointScale: region.pointScale)
    let size: (width: Int, height: Int)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    let output: any RecordingOutput
    let configuration = SCStreamConfiguration()
    switch options.format {
    case .mp4:
      size = RecordingMetrics.videoSize(width: pixels.width, height: pixels.height)
      output = try MovieOutput(
        url: directory.appendingPathComponent("recording.mp4"),
        width: size.width, height: size.height, hasSound: options.hasSound)
      configuration.pixelFormat = kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange
      configuration.colorMatrix = kCVImageBufferYCbCrMatrix_ITU_R_709_2
      configuration.minimumFrameInterval = CMTime(
        value: 1, timescale: CMTimeScale(RecordingMetrics.framesPerSecond))
    case .gif:
      size = RecordingMetrics.gifSize(
        width: pixels.width, height: pixels.height, scale: region.pointScale)
      output = try GIFOutput(
        url: directory.appendingPathComponent("recording.gif"),
        width: size.width, height: size.height)
      configuration.pixelFormat = kCVPixelFormatType_32BGRA
      configuration.minimumFrameInterval = CMTime(
        value: CMTimeValue(RecordingMetrics.gifDelay), timescale: 100)
    }

    var source = region.sourceRect
    // An odd pixel is cut off instead of squeezing the whole picture.
    if pixels.width - size.width < 2, pixels.height - size.height < 2 {
      source.size = CGSize(
        width: CGFloat(size.width) / region.pointScale,
        height: CGFloat(size.height) / region.pointScale)
    }
    configuration.sourceRect = source
    configuration.width = size.width
    configuration.height = size.height
    configuration.captureResolution = .best
    configuration.scalesToFit = true
    configuration.showsCursor = options.showsPointer
    configuration.colorSpaceName = CGColorSpace.sRGB
    configuration.queueDepth = 8
    if options.hasSound, options.recordsSystemSound {
      configuration.capturesAudio = true
      configuration.excludesCurrentProcessAudio = true
      configuration.sampleRate = SoundTrack.rate
      configuration.channelCount = 2
    }

    let stream = SCStream(filter: filter, configuration: configuration, delegate: self)
    try stream.addStreamOutput(self, type: .screen, sampleHandlerQueue: queue)
    if configuration.capturesAudio {
      try stream.addStreamOutput(self, type: .audio, sampleHandlerQueue: queue)
    }
    if options.hasSound, options.recordsMicrophone {
      startMicrophone()
    }
    let isAlreadyStopped = queue.sync {
      self.stream = stream
      self.output = output
      return isStopped
    }
    guard !isAlreadyStopped else { throw CancellationError() }
    try await stream.startCapture()
    // A cancel that arrived while starting had nothing to stop yet.
    if queue.sync(execute: { isStopped }) {
      try? await stream.stopCapture()
      throw CancellationError()
    }
    startTimer()
  }

  private func startMicrophone() {
    do {
      let microphone = try MicrophoneSource(deviceID: options.microphoneID, queue: queue) {
        [weak self] samples, time in
        self?.receive(samples, at: time, isMicrophone: true)
      }
      microphone.start()
      queue.sync { self.microphone = microphone }
    } catch {
      onMicrophoneFailure()
    }
  }

  private func startTimer() {
    let interval =
      options.format == .gif
      ? Double(RecordingMetrics.gifDelay) / 100 : 1 / Double(RecordingMetrics.framesPerSecond)
    let timer = DispatchSource.makeTimerSource(queue: queue)
    timer.schedule(deadline: .now(), repeating: interval, leeway: .milliseconds(2))
    timer.setEventHandler { [weak self] in self?.tick() }
    timer.resume()
    queue.sync {
      if isStopped { timer.cancel() } else { self.timer = timer }
    }
  }

  // MARK: Recording, on `queue`

  private func tick() {
    guard !isStopped, failure == nil, !clock.isPaused else { return }
    write(until: clock.elapsed(at: Self.now))
  }

  private func write(until time: Double, isLast: Bool = false) {
    guard let output else { return }
    do {
      if let picture {
        if try output.write(picture, isNew: pictureIsNew, at: time, isLast: isLast) {
          pictureIsNew = false
        }
      }
      if options.hasSound {
        if isLast { output.waitForSound() }
        try writeSound(until: isLast ? time : time - Self.latency)
      }
    } catch {
      // The disk may be full. What has been written so far is kept.
      failure = error
      onInterruption()
    }
  }

  private func writeSound(until time: Double) throws {
    let end = Int(time * Double(SoundTrack.rate))
    guard let output, end - writtenSound >= 1024, output.acceptsSound else { return }
    var tracks = [systemSound, microphoneSound]
    // Leaves no second copy behind, or every change would copy the samples.
    systemSound = SoundTrack()
    microphoneSound = SoundTrack()
    let samples = SoundTrack.mix(&tracks, from: writtenSound, to: end)
    systemSound = tracks[0]
    microphoneSound = tracks[1]
    try output.write(samples, at: writtenSound)
    writtenSound = end
  }

  private func receive(_ samples: [Int16], at time: Double, isMicrophone: Bool) {
    guard !isStopped, picture != nil, let place = clock.place(time) else { return }
    let position = Int((place * Double(SoundTrack.rate)).rounded())
    if isMicrophone {
      microphoneSound.put(samples, at: position)
    } else {
      systemSound.put(samples, at: position)
    }
  }

  // MARK: End

  /// Completes the file and moves it to `folder`.
  func finish(in folder: URL, at date: Date) async throws -> URL {
    let end = Self.now
    queue.sync { clock.setPaused(true, at: end) }
    if options.hasSound {
      // The last sounds are still on their way.
      try? await Task.sleep(for: .milliseconds(150))
    }
    await stopSources()
    defer { try? FileManager.default.removeItem(at: directory) }
    let output: (any RecordingOutput)? = queue.sync {
      if failure == nil, picture != nil {
        write(until: clock.elapsed(at: end), isLast: true)
      }
      defer { self.output = nil }
      return picture == nil ? nil : self.output
    }
    guard let output else { throw RecordingError.nothingRecorded }
    let file = try await output.finish()
    return try RecordingFile.store(file, in: folder, at: date)
  }

  func discard() async {
    await stopSources()
    let output: (any RecordingOutput)? = queue.sync {
      defer { self.output = nil }
      return self.output
    }
    output?.cancel()
    try? FileManager.default.removeItem(at: directory)
  }

  private func stopSources() async {
    let active: SCStream? = queue.sync {
      isStopped = true
      timer?.cancel()
      timer = nil
      microphone?.stop()
      microphone = nil
      defer { stream = nil }
      return stream
    }
    // Fails when the system already ended the stream, which is fine here.
    try? await active?.stopCapture()
  }
}

extension RecordingEngine: SCStreamOutput {
  func stream(
    _ stream: SCStream,
    didOutputSampleBuffer sampleBuffer: CMSampleBuffer,
    of type: SCStreamOutputType
  ) {
    guard !isStopped, sampleBuffer.isValid else { return }
    if type == .audio {
      if let samples = SoundConverter.stereoSamples(from: sampleBuffer) {
        receive(samples, at: sampleBuffer.presentationTimeStamp.seconds, isMicrophone: false)
      }
      return
    }
    guard
      type == .screen,
      let attachments = CMSampleBufferGetSampleAttachmentsArray(
        sampleBuffer, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]],
      let status = attachments.first?[.status] as? Int,
      status == SCFrameStatus.complete.rawValue,
      let pixelBuffer = sampleBuffer.imageBuffer
    else {
      return
    }
    if picture == nil {
      // Preparing takes a moment that should not be part of the recording.
      let wasPaused = clock.isPaused
      clock = RecordingClock(start: Self.now)
      clock.setPaused(wasPaused, at: Self.now)
    }
    picture = pixelBuffer
    pictureIsNew = true
  }
}

extension RecordingEngine: SCStreamDelegate {
  func stream(_ stream: SCStream, didStopWithError error: any Error) {
    queue.async { [self] in
      self.stream = nil
      if !isStopped {
        clock.setPaused(true, at: Self.now)
        onInterruption()
      }
    }
  }
}

// MARK: - Files

private protocol RecordingOutput: AnyObject, Sendable {
  var acceptsSound: Bool { get }
  func waitForSound()
  /// Returns false if the picture has to be offered again.
  func write(_ picture: CVPixelBuffer, isNew: Bool, at time: Double, isLast: Bool) throws -> Bool
  /// Interleaved 16 bit stereo, starting at a frame number.
  func write(_ samples: [Int16], at frame: Int) throws
  func finish() async throws -> URL
  func cancel()
}

/// H.264 and AAC in an MP4 file.
private final class MovieOutput: RecordingOutput, @unchecked Sendable {
  /// Still pictures are repeated this often, so that players can seek.
  private static let longestStill = 1.0
  private static let timescale: CMTimeScale = 48_000

  private let writer: AVAssetWriter
  private let video: AVAssetWriterInput
  private let adaptor: AVAssetWriterInputPixelBufferAdaptor
  private let audio: AVAssetWriterInput?
  private let soundFormat: CMAudioFormatDescription?
  private var lastTime = -1.0

  init(url: URL, width: Int, height: Int, hasSound: Bool) throws {
    writer = try AVAssetWriter(outputURL: url, fileType: .mp4)
    writer.shouldOptimizeForNetworkUse = true
    video = AVAssetWriterInput(
      mediaType: .video,
      outputSettings: [
        AVVideoCodecKey: AVVideoCodecType.h264,
        AVVideoWidthKey: width,
        AVVideoHeightKey: height,
        AVVideoColorPropertiesKey: [
          AVVideoColorPrimariesKey: AVVideoColorPrimaries_ITU_R_709_2,
          AVVideoTransferFunctionKey: AVVideoTransferFunction_ITU_R_709_2,
          AVVideoYCbCrMatrixKey: AVVideoYCbCrMatrix_ITU_R_709_2,
        ],
        AVVideoCompressionPropertiesKey: [
          AVVideoAverageBitRateKey: RecordingMetrics.bitrate(width: width, height: height),
          AVVideoExpectedSourceFrameRateKey: RecordingMetrics.framesPerSecond,
          AVVideoMaxKeyFrameIntervalDurationKey: 2,
          AVVideoProfileLevelKey: AVVideoProfileLevelH264HighAutoLevel,
        ] as [String: Any],
      ])
    video.expectsMediaDataInRealTime = true
    adaptor = AVAssetWriterInputPixelBufferAdaptor(
      assetWriterInput: video, sourcePixelBufferAttributes: nil)
    writer.add(video)
    if hasSound {
      let audio = AVAssetWriterInput(
        mediaType: .audio,
        outputSettings: [
          AVFormatIDKey: kAudioFormatMPEG4AAC,
          AVSampleRateKey: SoundTrack.rate,
          AVNumberOfChannelsKey: 2,
          AVEncoderBitRateKey: 160_000,
        ])
      audio.expectsMediaDataInRealTime = true
      writer.add(audio)
      self.audio = audio
      soundFormat = try SoundConverter.stereoFormat()
    } else {
      audio = nil
      soundFormat = nil
    }
    guard writer.startWriting() else { throw Self.error(of: writer) }
    writer.startSession(atSourceTime: .zero)
  }

  private static func error(of writer: AVAssetWriter) -> RecordingError {
    .writingFailed(writer.error?.localizedDescription ?? "\(writer.status.rawValue)")
  }

  var acceptsSound: Bool { audio?.isReadyForMoreMediaData ?? false }

  func write(_ picture: CVPixelBuffer, isNew: Bool, at time: Double, isLast: Bool) throws -> Bool {
    let isFirst = lastTime < 0
    guard isNew || isLast || time - lastTime >= Self.longestStill else { return true }
    guard isFirst || time - lastTime > 0.001 else { return false }
    if isLast { wait(for: video) }
    guard video.isReadyForMoreMediaData else {
      if writer.status == .failed { throw Self.error(of: writer) }
      return false
    }
    // The first picture stands for the time before it too.
    let place = isFirst ? 0 : time
    guard adaptor.append(picture, withPresentationTime: Self.time(place)) else {
      throw Self.error(of: writer)
    }
    lastTime = place
    return true
  }

  func waitForSound() {
    if let audio { wait(for: audio) }
  }

  /// At the end there is no later chance to write.
  private func wait(for input: AVAssetWriterInput) {
    var tries = 100
    while tries > 0, !input.isReadyForMoreMediaData, writer.status == .writing {
      Thread.sleep(forTimeInterval: 0.01)
      tries -= 1
    }
  }

  func write(_ samples: [Int16], at frame: Int) throws {
    guard let audio, let soundFormat else { return }
    let buffer = try SoundConverter.sampleBuffer(samples, at: frame, format: soundFormat)
    guard audio.append(buffer) else { throw Self.error(of: writer) }
  }

  func finish() async throws -> URL {
    guard writer.status == .writing else { throw Self.error(of: writer) }
    let end = max(lastTime, 0) + 1 / Double(RecordingMetrics.framesPerSecond)
    writer.endSession(atSourceTime: Self.time(end))
    video.markAsFinished()
    audio?.markAsFinished()
    await withCheckedContinuation { continuation in
      writer.finishWriting { continuation.resume() }
    }
    guard writer.status == .completed else { throw Self.error(of: writer) }
    return writer.outputURL
  }

  func cancel() {
    if writer.status == .writing { writer.cancelWriting() }
  }

  private static func time(_ seconds: Double) -> CMTime {
    CMTime(seconds: seconds, preferredTimescale: timescale)
  }
}

private final class GIFOutput: RecordingOutput, @unchecked Sendable {
  private let url: URL
  private let file: FileHandle
  private let encoder: GIFEncoder
  /// Number of the next frame.
  private var next = 0

  init(url: URL, width: Int, height: Int) throws {
    try Data().write(to: url)
    let file = try FileHandle(forWritingTo: url)
    self.url = url
    self.file = file
    encoder = try GIFEncoder(width: width, height: height) { try file.write(contentsOf: $0) }
  }

  var acceptsSound: Bool { false }
  func waitForSound() {}

  func write(_ picture: CVPixelBuffer, isNew: Bool, at time: Double, isLast: Bool) throws -> Bool {
    let delay = RecordingMetrics.gifDelay
    let number = Int(time * 100 / Double(delay))
    guard number >= next || next == 0 else { return false }
    encoder.hold((number - next) * delay)
    // The first picture stands for the time before it too.
    let length = (next == 0 ? number + 1 : 1) * delay
    next = number + 1
    guard isNew else {
      encoder.hold(length)
      return true
    }
    CVPixelBufferLockBaseAddress(picture, .readOnly)
    defer { CVPixelBufferUnlockBaseAddress(picture, .readOnly) }
    guard let pixels = CVPixelBufferGetBaseAddress(picture) else { return false }
    try encoder.add(
      bgra: pixels, bytesPerRow: CVPixelBufferGetBytesPerRow(picture), delay: length)
    return true
  }

  func write(_ samples: [Int16], at frame: Int) throws {}

  func finish() async throws -> URL {
    try encoder.finish()
    try file.close()
    return url
  }

  func cancel() {
    try? file.close()
  }
}

// MARK: - Sound

enum SoundConverter {
  static func stereoFormat() throws -> CMAudioFormatDescription {
    var description = AudioStreamBasicDescription(
      mSampleRate: Double(SoundTrack.rate),
      mFormatID: kAudioFormatLinearPCM,
      mFormatFlags: kAudioFormatFlagIsSignedInteger | kAudioFormatFlagIsPacked,
      mBytesPerPacket: 4, mFramesPerPacket: 1, mBytesPerFrame: 4,
      mChannelsPerFrame: 2, mBitsPerChannel: 16, mReserved: 0)
    var format: CMAudioFormatDescription?
    let status = CMAudioFormatDescriptionCreate(
      allocator: kCFAllocatorDefault, asbd: &description, layoutSize: 0, layout: nil,
      magicCookieSize: 0, magicCookie: nil, extensions: nil, formatDescriptionOut: &format)
    guard let format else { throw RecordingError.writingFailed("\(status)") }
    return format
  }

  static func sampleBuffer(
    _ samples: [Int16], at frame: Int, format: CMAudioFormatDescription
  ) throws -> CMSampleBuffer {
    let length = samples.count * 2
    var block: CMBlockBuffer?
    var status = CMBlockBufferCreateWithMemoryBlock(
      allocator: kCFAllocatorDefault, memoryBlock: nil, blockLength: length,
      blockAllocator: kCFAllocatorDefault, customBlockSource: nil, offsetToData: 0,
      dataLength: length, flags: kCMBlockBufferAssureMemoryNowFlag, blockBufferOut: &block)
    guard status == noErr, let block else { throw RecordingError.writingFailed("\(status)") }
    status = samples.withUnsafeBytes {
      CMBlockBufferReplaceDataBytes(
        with: $0.baseAddress!, blockBuffer: block, offsetIntoDestination: 0, dataLength: length)
    }
    guard status == noErr else { throw RecordingError.writingFailed("\(status)") }
    var buffer: CMSampleBuffer?
    status = CMAudioSampleBufferCreateReadyWithPacketDescriptions(
      allocator: kCFAllocatorDefault, dataBuffer: block, formatDescription: format,
      sampleCount: samples.count / 2,
      presentationTimeStamp: CMTime(
        value: CMTimeValue(frame), timescale: CMTimeScale(SoundTrack.rate)),
      packetDescriptions: nil, sampleBufferOut: &buffer)
    guard status == noErr, let buffer else { throw RecordingError.writingFailed("\(status)") }
    return buffer
  }

  /// 48 kHz sound of any layout as interleaved 16 bit stereo.
  static func stereoSamples(from sampleBuffer: CMSampleBuffer) -> [Int16]? {
    guard
      let description = sampleBuffer.formatDescription?.audioStreamBasicDescription,
      description.mFormatID == kAudioFormatLinearPCM,
      description.mSampleRate == Double(SoundTrack.rate)
    else { return nil }
    let frames = sampleBuffer.numSamples
    let isFloat = description.mFormatFlags & kAudioFormatFlagIsFloat != 0
    guard frames > 0, description.mBitsPerChannel == (isFloat ? 32 : 16) else { return nil }
    return try? sampleBuffer.withAudioBufferList { list, _ -> [Int16]? in
      // One entry per channel, or a single one with all channels.
      var channels: [(data: UnsafeMutableRawPointer, offset: Int, stride: Int)] = []
      for buffer in list {
        guard let data = buffer.mData else { return nil }
        let count = max(Int(buffer.mNumberChannels), 1)
        guard Int(buffer.mDataByteSize) >= frames * count * (isFloat ? 4 : 2) else { return nil }
        for channel in 0..<count { channels.append((data, channel, count)) }
      }
      guard let left = channels.first else { return nil }
      let right = channels.count > 1 ? channels[1] : left
      var samples = [Int16](repeating: 0, count: frames * 2)
      for (side, channel) in [left, right].enumerated() {
        if isFloat {
          let source = channel.data.assumingMemoryBound(to: Float.self)
          for frame in 0..<frames {
            let value = source[frame * channel.stride + channel.offset]
            samples[frame * 2 + side] = Int16(max(-1, min(1, value)) * 32767)
          }
        } else {
          let source = channel.data.assumingMemoryBound(to: Int16.self)
          for frame in 0..<frames {
            samples[frame * 2 + side] = source[frame * channel.stride + channel.offset]
          }
        }
      }
      return samples
    }
  }
}

/// One microphone, delivered as 16 bit stereo at 48 kHz with host times.
private final class MicrophoneSource: NSObject, @unchecked Sendable,
  AVCaptureAudioDataOutputSampleBufferDelegate
{
  private let session = AVCaptureSession()
  private let onSamples: ([Int16], Double) -> Void

  init(
    deviceID: String?, queue: DispatchQueue, onSamples: @escaping ([Int16], Double) -> Void
  ) throws {
    self.onSamples = onSamples
    super.init()
    let device = deviceID.flatMap { AVCaptureDevice(uniqueID: $0) } ?? .default(for: .audio)
    guard let device else { throw RecordingError.microphoneUnavailable }
    let input = try AVCaptureDeviceInput(device: device)
    let output = AVCaptureAudioDataOutput()
    // Many microphones have one channel; it is copied to both sides.
    output.audioSettings = [
      AVFormatIDKey: kAudioFormatLinearPCM,
      AVSampleRateKey: SoundTrack.rate,
      AVNumberOfChannelsKey: 1,
      AVLinearPCMBitDepthKey: 16,
      AVLinearPCMIsFloatKey: false,
      AVLinearPCMIsBigEndianKey: false,
      AVLinearPCMIsNonInterleaved: false,
    ]
    output.setSampleBufferDelegate(self, queue: queue)
    guard session.canAddInput(input), session.canAddOutput(output) else {
      throw RecordingError.microphoneUnavailable
    }
    session.addInput(input)
    session.addOutput(output)
  }

  /// Starting and stopping may take a while.
  func start() {
    DispatchQueue.global(qos: .userInitiated).async { [self] in session.startRunning() }
  }

  func stop() {
    DispatchQueue.global(qos: .userInitiated).async { [self] in session.stopRunning() }
  }

  func captureOutput(
    _ output: AVCaptureOutput, didOutput sampleBuffer: CMSampleBuffer,
    from connection: AVCaptureConnection
  ) {
    guard let samples = SoundConverter.stereoSamples(from: sampleBuffer) else { return }
    var time = sampleBuffer.presentationTimeStamp
    let host = CMClockGetHostTimeClock()
    if let clock = session.synchronizationClock {
      time = CMSyncConvertTime(time, from: clock, to: host)
    }
    onSamples(samples, time.seconds)
  }
}
