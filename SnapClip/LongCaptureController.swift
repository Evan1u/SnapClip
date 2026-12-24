import AppKit
import SwiftUI

enum LongCaptureLayout {
  static let panelSize = CGSize(width: 188, height: 322)
  static let spacing: CGFloat = 14

  /// Next to the region when there is room, otherwise inside its lower right
  /// corner. The panel is hidden from the capture either way.
  static func panelFrame(
    region: CGRect,
    visibleFrame: CGRect,
    size: CGSize = panelSize
  ) -> CGRect {
    let x: CGFloat
    if region.maxX + spacing + size.width <= visibleFrame.maxX {
      x = region.maxX + spacing
    } else if region.minX - spacing - size.width >= visibleFrame.minX {
      x = region.minX - spacing - size.width
    } else {
      x = min(region.maxX, visibleFrame.maxX) - spacing - size.width
    }
    let y = min(
      max(region.minY, visibleFrame.minY + spacing),
      visibleFrame.maxY - spacing - size.height
    )
    return CGRect(origin: CGPoint(x: x, y: y), size: size)
  }
}

@MainActor
final class LongCaptureViewModel: ObservableObject {
  @Published var preview: CGImage?
  @Published var width = 0
  @Published var height = 0
  @Published var message = "在选区里上下滚动"
  @Published var needsAttention = false
  @Published var isFinishing = false

  func apply(_ update: LongCaptureUpdate) {
    guard !isFinishing else { return }
    width = update.width
    height = update.height
    if let preview = update.preview {
      self.preview = preview
    }
    switch update.outcome {
    case .started:
      break
    case .unchanged:
      // Back at the last joined position after scrolling too far.
      if needsAttention { show("已接上，可以继续滚动") }
    case .moved:
      show("正在拼接，滚完点完成")
    case .lost:
      show("没接上，请往回滚一点", needsAttention: true)
    case .full:
      show("已到最大长度，请点完成", needsAttention: true)
    }
  }

  func show(_ message: String, needsAttention: Bool = false) {
    self.message = message
    self.needsAttention = needsAttention
  }
}

struct LongCapturePanelView: View {
  @ObservedObject var model: LongCaptureViewModel
  let onCancel: () -> Void
  let onFinish: () -> Void
  @Environment(\.colorScheme) private var colorScheme

  var body: some View {
    VStack(spacing: SnapClipDesign.spaceS) {
      ZStack {
        RoundedRectangle(cornerRadius: SnapClipDesign.radiusS, style: .continuous)
          .fill(SnapClipDesign.surface(for: colorScheme))
        if let preview = model.preview {
          Image(decorative: preview, scale: 2)
            .resizable()
            .scaledToFit()
        }
      }
      .frame(width: 156, height: 190)
      .clipShape(RoundedRectangle(cornerRadius: SnapClipDesign.radiusS, style: .continuous))
      .accessibilityLabel("长截图预览")

      Text(model.height > 0 ? "\(model.width) × \(model.height)" : " ")
        .font(SnapClipDesign.metadata)
        .foregroundStyle(SnapClipDesign.textSecondary(for: colorScheme))

      Text(model.message)
        .font(SnapClipDesign.caption)
        .foregroundStyle(
          model.needsAttention
            ? SnapClipDesign.accent
            : SnapClipDesign.textPrimary(for: colorScheme)
        )
        .lineLimit(2)
        .multilineTextAlignment(.center)
        .frame(maxWidth: .infinity, minHeight: 28)

      HStack(spacing: SnapClipDesign.spaceS) {
        Button("取消", action: onCancel)
          .buttonStyle(SettingsSecondaryButtonStyle())
        Button("完成", action: onFinish)
          .buttonStyle(SettingsPrimaryButtonStyle())
          .disabled(model.isFinishing || model.height == 0)
      }
    }
    .padding(SnapClipDesign.spaceSM)
    .frame(
      width: LongCaptureLayout.panelSize.width,
      height: LongCaptureLayout.panelSize.height
    )
    .background(SnapClipDesign.background(for: colorScheme))
    .clipShape(RoundedRectangle(cornerRadius: SnapClipDesign.radiusM, style: .continuous))
    .foregroundStyle(SnapClipDesign.textPrimary(for: colorScheme))
  }
}

/// Dims everything except the region and lets all mouse input through.
@MainActor
private final class LongCaptureFrameView: NSView {
  private let region: CGRect

  init(frame: CGRect, region: CGRect) {
    self.region = region
    super.init(frame: frame)
  }

  required init?(coder: NSCoder) {
    fatalError("init(coder:) is not supported")
  }

  override func draw(_ dirtyRect: NSRect) {
    let outside = NSBezierPath(rect: bounds)
    outside.appendRect(region)
    outside.windingRule = .evenOdd
    NSColor.black.withAlphaComponent(0.28).setFill()
    outside.fill()

    let border = NSBezierPath(rect: region.insetBy(dx: -1.5, dy: -1.5))
    border.lineWidth = 2
    border.setLineDash([6, 4], count: 2, phase: 0)
    SnapClipDesign.appKitAccent.setStroke()
    border.stroke()
  }
}

@MainActor
private final class LongCapturePanel: NSPanel {
  var onCancel: (() -> Void)?
  var onFinish: (() -> Void)?

  override var canBecomeKey: Bool { true }

  override func sendEvent(_ event: NSEvent) {
    if event.type == .keyDown {
      switch event.keyCode {
      case 53:
        onCancel?()
        return
      case 36, 76:
        onFinish?()
        return
      default:
        break
      }
    }
    super.sendEvent(event)
  }
}

/// Runs one long screenshot: the frame around the region, the preview panel
/// and the stream behind them.
@MainActor
final class LongCaptureController {
  private let region: LongCaptureRegion
  private let model = LongCaptureViewModel()
  private let deliver: (Data) -> EditorCommitResult
  private let onClose: (_ isFinished: Bool) -> Void

  private var engine: LongCaptureEngine?
  private var framePanel: NSPanel?
  private var controlPanel: LongCapturePanel?
  private var escapeMonitor: Any?
  private var task: Task<Void, Never>?
  private var finishedData: Data?

  init(
    region: LongCaptureRegion,
    deliver: @escaping (Data) -> EditorCommitResult,
    onClose: @escaping (_ isFinished: Bool) -> Void
  ) {
    self.region = region
    self.deliver = deliver
    self.onClose = onClose
  }

  func start() {
    presentPanels()
    let engine = LongCaptureEngine(
      region: region,
      onUpdate: { [weak self] update in
        Task { @MainActor [weak self] in self?.model.apply(update) }
      },
      onInterruption: { [weak self] in
        Task { @MainActor [weak self] in
          self?.model.show("系统中断了录制，可以点完成保存已有部分", needsAttention: true)
        }
      }
    )
    self.engine = engine
    task = Task { [weak self] in
      do {
        try await engine.start()
      } catch is CancellationError {
        return
      } catch {
        self?.model.show("无法开始：\(error.localizedDescription)", needsAttention: true)
      }
    }
  }

  func cancel() {
    close(isFinished: false)
  }

  private func finish() {
    guard let engine, !model.isFinishing, model.height > 0 else { return }
    model.isFinishing = true
    model.show("正在生成图片…")
    task = Task { [weak self] in
      do {
        let data: Data
        if let finishedData = self?.finishedData {
          data = finishedData
        } else {
          guard let image = try await engine.finish() else {
            throw CaptureGeometryError.invalidPixelDimensions
          }
          data = try await Task.detached(priority: .userInitiated) {
            try image.pngData()
          }.value
        }
        guard let self, !Task.isCancelled else { return }
        // Kept so that a failed clipboard write can be tried again.
        finishedData = data
        switch deliver(data) {
        case .accepted:
          close(isFinished: true)
        case .rejected(let message):
          model.isFinishing = false
          model.show(message, needsAttention: true)
        }
      } catch {
        guard let self, !Task.isCancelled else { return }
        model.isFinishing = false
        model.show("生成失败：\(error.localizedDescription)", needsAttention: true)
      }
    }
  }

  private func close(isFinished: Bool) {
    guard let engine else { return }
    self.engine = nil
    task?.cancel()
    task = nil
    Task { await engine.stop() }
    if let escapeMonitor {
      NSEvent.removeMonitor(escapeMonitor)
    }
    escapeMonitor = nil
    framePanel?.close()
    framePanel = nil
    controlPanel?.close()
    controlPanel = nil
    onClose(isFinished)
  }

  private func presentPanels() {
    let framePanel = NSPanel(
      contentRect: region.displayFrame,
      styleMask: [.borderless, .nonactivatingPanel],
      backing: .buffered,
      defer: false
    )
    configure(framePanel)
    framePanel.ignoresMouseEvents = true
    framePanel.hasShadow = false
    framePanel.contentView = LongCaptureFrameView(
      frame: CGRect(origin: .zero, size: region.displayFrame.size),
      region: region.rect
    )
    framePanel.setFrame(region.displayFrame, display: true)
    framePanel.orderFrontRegardless()
    self.framePanel = framePanel

    let visibleFrame = NSScreen.screens
      .first { $0.frame == region.displayFrame }?.visibleFrame ?? region.displayFrame
    let controlPanel = LongCapturePanel(
      contentRect: LongCaptureLayout.panelFrame(
        region: region.globalRect,
        visibleFrame: visibleFrame
      ),
      styleMask: [.borderless, .nonactivatingPanel],
      backing: .buffered,
      defer: false
    )
    configure(controlPanel)
    controlPanel.hasShadow = true
    controlPanel.onCancel = { [weak self] in self?.cancel() }
    controlPanel.onFinish = { [weak self] in self?.finish() }
    controlPanel.contentView = NSHostingView(
      rootView: LongCapturePanelView(
        model: model,
        onCancel: { [weak self] in self?.cancel() },
        onFinish: { [weak self] in self?.finish() }
      )
    )
    controlPanel.orderFrontRegardless()
    controlPanel.makeKey()
    self.controlPanel = controlPanel

    // Clicking the page being captured moves key focus away from the panel.
    escapeMonitor = NSEvent.addGlobalMonitorForEvents(matching: .keyDown) {
      [weak self] event in
      guard event.keyCode == 53 else { return }
      Task { @MainActor [weak self] in self?.cancel() }
    }
  }

  private func configure(_ panel: NSPanel) {
    panel.isOpaque = false
    panel.backgroundColor = .clear
    panel.level = .screenSaver
    panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
    panel.hidesOnDeactivate = false
    panel.isReleasedWhenClosed = false
  }
}
