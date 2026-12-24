import CoreGraphics
import CoreMedia
import CoreVideo
import Foundation
import ScreenCaptureKit

/// The part of one display that a long screenshot watches.
struct LongCaptureRegion: Equatable, Sendable {
  let displayID: CGDirectDisplayID
  /// AppKit global frame of the display, in points.
  let displayFrame: CGRect
  /// Display-local rectangle with a bottom-left origin, in points.
  let rect: CGRect
  let pointScale: CGFloat

  var globalRect: CGRect {
    rect.offsetBy(dx: displayFrame.minX, dy: displayFrame.minY)
  }

  /// ScreenCaptureKit measures the source rectangle from the top-left.
  var sourceRect: CGRect {
    CGRect(
      x: rect.minX,
      y: displayFrame.height - rect.maxY,
      width: rect.width,
      height: rect.height
    )
  }
}

struct LongCaptureUpdate: Sendable {
  let outcome: LongScreenshotStitcher.Outcome
  let width: Int
  let height: Int
  let preview: CGImage?
}

/// Streams the region while the user scrolls and feeds each frame to the
/// stitcher. Mutable state is only touched on `queue`.
final class LongCaptureEngine: NSObject, @unchecked Sendable {
  static let previewSize = CGSize(width: 312, height: 380)

  private let region: LongCaptureRegion
  private let excludesOwnWindows: Bool
  private let onUpdate: @Sendable (LongCaptureUpdate) -> Void
  private let onInterruption: @Sendable () -> Void
  private let queue = DispatchQueue(label: "SnapClip.long-capture", qos: .userInitiated)
  private let colorSpace = CGColorSpace(name: CGColorSpace.sRGB) ?? CGColorSpaceCreateDeviceRGB()

  private var stream: SCStream?
  private var stitcher: LongScreenshotStitcher?
  private var isStopped = false

  init(
    region: LongCaptureRegion,
    excludesOwnWindows: Bool = true,
    onUpdate: @escaping @Sendable (LongCaptureUpdate) -> Void,
    onInterruption: @escaping @Sendable () -> Void
  ) {
    self.region = region
    self.excludesOwnWindows = excludesOwnWindows
    self.onUpdate = onUpdate
    self.onInterruption = onInterruption
  }

  func start() async throws {
    let content = try await SCShareableContent.excludingDesktopWindows(
      false,
      onScreenWindowsOnly: true
    )
    guard let display = content.displays.first(where: { $0.displayID == region.displayID })
    else {
      throw CaptureGeometryError.displayUnavailable(region.displayID)
    }
    // Hides the scroll frame, the preview and pinned images from the result.
    let excluded = excludesOwnWindows
      ? content.applications.filter { $0.processID == getpid() }
      : []
    let filter = SCContentFilter(
      display: display,
      excludingApplications: excluded,
      exceptingWindows: []
    )
    let pixels = try CaptureGeometry.validatedPixelSize(
      sizeInPoints: region.rect.size,
      pointScale: region.pointScale
    )

    let configuration = SCStreamConfiguration()
    configuration.sourceRect = region.sourceRect
    configuration.width = pixels.width
    configuration.height = pixels.height
    configuration.captureResolution = .best
    configuration.scalesToFit = false
    configuration.showsCursor = false
    configuration.pixelFormat = kCVPixelFormatType_32BGRA
    configuration.colorSpaceName = CGColorSpace.sRGB
    configuration.minimumFrameInterval = CMTime(value: 1, timescale: 30)
    configuration.queueDepth = 4

    let stream = SCStream(filter: filter, configuration: configuration, delegate: self)
    try stream.addStreamOutput(self, type: .screen, sampleHandlerQueue: queue)
    let isAlreadyStopped = queue.sync {
      self.stream = stream
      return isStopped
    }
    guard !isAlreadyStopped else { throw CancellationError() }
    try await stream.startCapture()
    // A cancel that arrived while starting had nothing to stop yet.
    if queue.sync(execute: { isStopped }) {
      try? await stream.stopCapture()
      throw CancellationError()
    }
  }

  /// Stops watching and returns everything joined so far.
  func finish() async throws -> CaptureImage? {
    await stop()
    let image = queue.sync { stitcher?.makeImage(colorSpace: colorSpace) }
    return try image.map { try CaptureImage(cgImage: $0, pointScale: region.pointScale) }
  }

  func stop() async {
    let active: SCStream? = queue.sync {
      isStopped = true
      defer { stream = nil }
      return stream
    }
    // Fails when the system already ended the stream, which is fine here.
    try? await active?.stopCapture()
  }

  private func process(_ pixelBuffer: CVPixelBuffer) {
    CVPixelBufferLockBaseAddress(pixelBuffer, .readOnly)
    defer { CVPixelBufferUnlockBaseAddress(pixelBuffer, .readOnly) }
    guard let pixels = CVPixelBufferGetBaseAddress(pixelBuffer) else { return }
    let width = CVPixelBufferGetWidth(pixelBuffer)
    let height = CVPixelBufferGetHeight(pixelBuffer)
    if stitcher == nil {
      stitcher = LongScreenshotStitcher(width: width, frameHeight: height)
    }
    guard let stitcher, stitcher.width == width, stitcher.frameHeight == height else {
      return
    }

    let outcome = stitcher.append(
      pixels: pixels,
      bytesPerRow: CVPixelBufferGetBytesPerRow(pixelBuffer)
    )
    let hasNewContent = outcome == .started || outcome == .moved || outcome == .full
    onUpdate(
      LongCaptureUpdate(
        outcome: outcome,
        width: width,
        height: stitcher.height,
        preview: hasNewContent
          ? stitcher.makePreview(maximumSize: Self.previewSize, colorSpace: colorSpace)
          : nil
      )
    )
  }
}

extension LongCaptureEngine: SCStreamOutput {
  func stream(
    _ stream: SCStream,
    didOutputSampleBuffer sampleBuffer: CMSampleBuffer,
    of type: SCStreamOutputType
  ) {
    guard
      type == .screen,
      !isStopped,
      let attachments = CMSampleBufferGetSampleAttachmentsArray(
        sampleBuffer,
        createIfNecessary: false
      ) as? [[SCStreamFrameInfo: Any]],
      let status = attachments.first?[.status] as? Int,
      status == SCFrameStatus.complete.rawValue,
      let pixelBuffer = sampleBuffer.imageBuffer
    else {
      return
    }
    process(pixelBuffer)
  }
}

extension LongCaptureEngine: SCStreamDelegate {
  func stream(_ stream: SCStream, didStopWithError error: any Error) {
    queue.async { [self] in
      self.stream = nil
      if !isStopped {
        onInterruption()
      }
    }
  }
}
