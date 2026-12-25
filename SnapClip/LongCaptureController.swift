import AppKit
import SwiftUI

enum LongCaptureDestination: Equatable {
  case clipboard
  case editor
}

enum LongCaptureLayout {
  static let panelSize = CGSize(width: 188, height: 440)
  static let spacing: CGFloat = 8

  /// Shorter than this there is no useful preview above the buttons.
  static let minimumHeight: CGFloat = 190

  /// Follows the region: right of it, else left, else below or above
  /// (shorter if needed), and inside its lower right corner as a last resort.
  /// The panel is hidden from the capture in every case.
  static func panelFrame(
    region: CGRect,
    visibleFrame: CGRect,
    size: CGSize = panelSize
  ) -> CGRect {
    let area = visibleFrame.insetBy(dx: spacing, dy: spacing)
    let sideHeight = min(size.height, area.height)
    let sideY = min(max(region.minY, area.minY), area.maxY - sideHeight)

    if region.maxX + spacing + size.width <= area.maxX {
      return CGRect(
        x: region.maxX + spacing, y: sideY, width: size.width, height: sideHeight)
    }
    if region.minX - spacing - size.width >= area.minX {
      return CGRect(
        x: region.minX - spacing - size.width, y: sideY,
        width: size.width, height: sideHeight)
    }

    let x = min(max(region.midX - size.width / 2, area.minX), area.maxX - size.width)
    let below = region.minY - spacing - area.minY
    let above = area.maxY - region.maxY - spacing
    if max(below, above) >= minimumHeight {
      let height = min(size.height, max(below, above))
      let y = below >= above ? region.minY - spacing - height : region.maxY + spacing
      return CGRect(x: x, y: y, width: size.width, height: height)
    }

    return CGRect(
      x: min(region.maxX, area.maxX) - spacing - size.width,
      y: min(max(region.minY + spacing, area.minY), area.maxY - sideHeight),
      width: size.width,
      height: sideHeight
    )
  }
}

@MainActor
final class LongCaptureViewModel: ObservableObject {
  @Published var preview: CGImage?
  @Published var width = 0
  @Published var height = 0
  /// Only shown when there is something to say.
  @Published var message: String? = tr("在选区里上下滚动", "Scroll up or down inside the region")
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
      if needsAttention { show(nil) }
    case .moved:
      show(nil)
    case .lost:
      show(tr("没接上，请往回滚一点", "Lost the match. Scroll back a little."), needsAttention: true)
    case .full:
      show(tr("已到最大长度", "Maximum length reached"), needsAttention: true)
    }
  }

  func show(_ message: String?, needsAttention: Bool = false) {
    self.message = message
    self.needsAttention = needsAttention
  }
}

/// Just the joined picture with three buttons under it, no window around them.
struct LongCapturePanelView: View {
  static let previewSize = CGSize(width: 160, height: 300)

  @ObservedObject var model: LongCaptureViewModel
  let onEdit: () -> Void
  let onCancel: () -> Void
  let onFinish: () -> Void
  @Environment(\.colorScheme) private var colorScheme

  private var canFinish: Bool { !model.isFinishing && model.height > 0 }

  var body: some View {
    VStack(spacing: SnapClipDesign.spaceS) {
      Spacer(minLength: 0)

      if let message = model.message {
        Text(message)
          .font(.system(size: 11, weight: .medium))
          .foregroundStyle(.white)
          .multilineTextAlignment(.center)
          .padding(.horizontal, 10)
          .padding(.vertical, 5)
          .background(
            model.needsAttention
              ? SnapClipDesign.accentStrong
              : SnapClipDesign.graphiteStrong.opacity(0.88),
            in: RoundedRectangle(cornerRadius: SnapClipDesign.radiusS, style: .continuous)
          )
      }

      if let preview = model.preview {
        Image(decorative: preview, scale: 2)
          .resizable()
          .aspectRatio(contentMode: .fit)
          .frame(maxWidth: Self.previewSize.width, maxHeight: Self.previewSize.height)
          .shadow(color: .black.opacity(0.35), radius: 5, y: 2)
          .accessibilityLabel(tr(
            "长截图预览，高 \(model.height) 像素",
            "Long screenshot preview, \(model.height) pixels tall"))
      }

      HStack(spacing: 4) {
        button(tr("编辑", "Edit"), isEnabled: canFinish, action: onEdit) {
          PencilOutline()
            .stroke(style: StrokeStyle(lineWidth: 1.6, lineCap: .round, lineJoin: .round))
            .frame(width: 18, height: 18)
        }
        button(tr("取消（Esc）", "Cancel (Esc)"), isEnabled: true, action: onCancel) {
          Image(systemName: "xmark")
        }
        button(tr("完成（回车）", "Done (Return)"), isEnabled: canFinish, isPrimary: true, action: onFinish) {
          Image(systemName: "checkmark")
        }
      }
      .padding(4)
      .background {
        // Only the bar casts a shadow, not the icons on it.
        RoundedRectangle(cornerRadius: SnapClipDesign.radiusM, style: .continuous)
          .fill(SnapClipDesign.background(for: colorScheme))
          .shadow(color: .black.opacity(0.25), radius: 4, y: 1)
      }
    }
    .padding(10)
    .frame(width: LongCaptureLayout.panelSize.width)
    .frame(maxHeight: LongCaptureLayout.panelSize.height, alignment: .bottom)
    .foregroundStyle(SnapClipDesign.textPrimary(for: colorScheme))
  }

  /// Same icon size, weight and filled √ as the editor toolbar.
  private func button(
    _ title: String,
    isEnabled: Bool,
    isPrimary: Bool = false,
    action: @escaping () -> Void,
    @ViewBuilder icon: () -> some View
  ) -> some View {
    Button(action: action) {
      icon()
        .font(.system(size: 15, weight: .medium))
        .foregroundStyle(
          isPrimary ? Color.white : SnapClipDesign.textPrimary(for: colorScheme)
        )
        .frame(width: 40, height: 32)
        .background {
          if isPrimary {
            RoundedRectangle(cornerRadius: SnapClipDesign.radiusS, style: .continuous)
              .fill(SnapClipDesign.accent)
          }
        }
        .opacity(isEnabled ? 1 : 0.4)
        .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .disabled(!isEnabled)
    .help(title)
    .accessibilityLabel(title)
  }
}

/// The system pencil is a solid shape, unlike every other icon in the app.
struct PencilOutline: Shape {
  func path(in rect: CGRect) -> Path {
    // Drawn on a 24 × 24 grid.
    var path = Path()
    path.move(to: CGPoint(x: 4, y: 20))
    path.addLine(to: CGPoint(x: 5, y: 15.6))
    path.addArc(
      tangent1End: CGPoint(x: 17.7, y: 2.9), tangent2End: CGPoint(x: 21.1, y: 6.3), radius: 2)
    path.addArc(
      tangent1End: CGPoint(x: 21.1, y: 6.3), tangent2End: CGPoint(x: 8.4, y: 19), radius: 2)
    path.addLine(to: CGPoint(x: 8.4, y: 19))
    path.closeSubpath()
    path.move(to: CGPoint(x: 13.9, y: 6.7))
    path.addLine(to: CGPoint(x: 17.3, y: 10.1))
    return path.applying(
      CGAffineTransform(translationX: rect.minX, y: rect.minY)
        .scaledBy(x: rect.width / 24, y: rect.height / 24)
    )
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
  private let deliver: (Data, LongCaptureDestination) -> EditorCommitResult
  private let onClose: (_ isFinished: Bool) -> Void

  private var engine: LongCaptureEngine?
  private var framePanel: NSPanel?
  private var controlPanel: LongCapturePanel?
  private var escapeMonitor: Any?
  private var task: Task<Void, Never>?
  private var finishedData: Data?

  init(
    region: LongCaptureRegion,
    deliver: @escaping (Data, LongCaptureDestination) -> EditorCommitResult,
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
          self?.model.show(tr(
            "系统中断了录制，可以点完成保存已有部分",
            "The system stopped the recording. Click Done to keep what you have."), needsAttention: true)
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
        self?.model.show(tr(
          "无法开始：\(error.localizedDescription)",
          "Couldn't start: \(error.localizedDescription)"), needsAttention: true)
      }
    }
  }

  func cancel() {
    close(isFinished: false)
  }

  private func finish(to destination: LongCaptureDestination) {
    guard let engine, !model.isFinishing, model.height > 0 else { return }
    model.isFinishing = true
    model.show(tr("正在生成图片…", "Creating the image…"))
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
        switch deliver(data, destination) {
        case .accepted:
          close(isFinished: true)
        case .rejected(let message):
          model.isFinishing = false
          model.show(message, needsAttention: true)
        }
      } catch {
        guard let self, !Task.isCancelled else { return }
        model.isFinishing = false
        model.show(tr(
          "生成失败：\(error.localizedDescription)",
          "Couldn't create the image: \(error.localizedDescription)"), needsAttention: true)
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
    controlPanel.hasShadow = false
    controlPanel.onCancel = { [weak self] in self?.cancel() }
    controlPanel.onFinish = { [weak self] in self?.finish(to: .clipboard) }
    controlPanel.contentView = NSHostingView(
      rootView: LongCapturePanelView(
        model: model,
        onEdit: { [weak self] in self?.finish(to: .editor) },
        onCancel: { [weak self] in self?.cancel() },
        onFinish: { [weak self] in self?.finish(to: .clipboard) }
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
