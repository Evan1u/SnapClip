import AppKit
@preconcurrency import AVFoundation

/// Starting and stopping a camera takes a while and happens in the background.
private final class CameraSession: @unchecked Sendable {
  let session = AVCaptureSession()
  private let queue = DispatchQueue(label: "SnapClip.camera")

  init(deviceID: String?) throws {
    let device = deviceID.flatMap { AVCaptureDevice(uniqueID: $0) } ?? .default(for: .video)
    guard let device else { throw CameraError.notFound }
    let input = try AVCaptureDeviceInput(device: device)
    guard session.canAddInput(input) else { throw CameraError.notFound }
    session.addInput(input)
  }

  func start() {
    queue.async { [self] in session.startRunning() }
  }

  func stop() {
    queue.async { [self] in session.stopRunning() }
  }
}

enum CameraError: LocalizedError {
  case notFound

  var errorDescription: String? {
    tr("没有可用的摄像头。", "No camera is available.")
  }
}

/// The live camera picture as a circle, mirrored like people see themselves.
/// It is shown while the options are open and then moves into a small window
/// of its own, which is recorded together with the screen.
@MainActor
final class CameraBubbleView: NSView {
  private let camera: CameraSession
  private let preview: AVCaptureVideoPreviewLayer
  /// Set during a recording: the area in which its window can be dragged.
  var dragArea: CGRect?
  private var dragOffset: CGPoint?

  init(deviceID: String?) throws {
    camera = try CameraSession(deviceID: deviceID)
    preview = AVCaptureVideoPreviewLayer(session: camera.session)
    super.init(frame: .zero)
    wantsLayer = true
    layer?.masksToBounds = true
    layer?.backgroundColor = NSColor(white: 0.15, alpha: 1).cgColor
    layer?.borderColor = NSColor.white.cgColor
    layer?.borderWidth = 2
    preview.videoGravity = .resizeAspectFill
    if let connection = preview.connection, connection.isVideoMirroringSupported {
      connection.automaticallyAdjustsVideoMirroring = false
      connection.isVideoMirrored = true
    }
    layer?.addSublayer(preview)
    setAccessibilityLabel(tr("摄像头画面", "Camera picture"))
    camera.start()
  }

  required init?(coder: NSCoder) {
    fatalError("init(coder:) is not supported")
  }

  func stop() {
    camera.stop()
  }

  override func layout() {
    super.layout()
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    preview.frame = bounds
    layer?.cornerRadius = bounds.width / 2
    CATransaction.commit()
  }

  // Outside a recording the mouse belongs to the view below.
  override func hitTest(_ point: NSPoint) -> NSView? {
    dragArea == nil ? nil : super.hitTest(point)
  }

  override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

  override func resetCursorRects() {
    if dragArea != nil { addCursorRect(bounds, cursor: .openHand) }
  }

  override func mouseDown(with event: NSEvent) {
    guard let window else { return }
    let mouse = NSEvent.mouseLocation
    dragOffset = CGPoint(x: mouse.x - window.frame.minX, y: mouse.y - window.frame.minY)
  }

  override func mouseDragged(with event: NSEvent) {
    guard let window, let dragOffset, let area = dragArea else { return }
    let mouse = NSEvent.mouseLocation
    let size = window.frame.size
    window.setFrameOrigin(
      CGPoint(
        x: max(min(mouse.x - dragOffset.x, area.maxX - size.width), area.minX),
        y: max(min(mouse.y - dragOffset.y, area.maxY - size.height), area.minY)))
  }

  override func mouseUp(with event: NSEvent) {
    dragOffset = nil
  }
}
