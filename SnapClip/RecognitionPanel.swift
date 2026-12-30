import AppKit
import Combine
import SwiftUI

/// The window with the results of text recognition. It stays open next to the
/// picture, so that both can be compared, and can be dragged anywhere.
@MainActor
final class RecognitionPanelController {
  private var panel: RecognitionPanel?
  private var changes: AnyCancellable?
  private var places: (() -> (picture: CGRect, toolbar: CGRect, screen: CGRect))?
  private var staysApart: (() -> Bool)?
  private weak var host: NSWindow?
  /// Where the panel left the window that it belongs to.
  private var frameBeforeLeaving: CGRect?
  private var wasDraggedBeforeLeaving = false
  /// Where the panel was put. It is somewhere else once it was dragged.
  private var placedFrame = CGRect.zero

  var frame: CGRect? { panel?.frame }

  func show(
    _ content: some View,
    updatingWith changes: AnyPublisher<Void, Never>,
    above window: NSWindow,
    staysApart: @escaping () -> Bool = { false },
    places: @escaping () -> (picture: CGRect, toolbar: CGRect, screen: CGRect)
  ) {
    close()
    self.places = places
    self.staysApart = staysApart
    host = window
    let panel = RecognitionPanel(content: content)
    panel.level = window.level
    panel.collectionBehavior = window.collectionBehavior
    self.panel = panel
    resize()
    window.addChildWindow(panel, ordered: .above)
    // Values are published before they are set.
    self.changes = changes.receive(on: DispatchQueue.main).sink { [weak self] in
      self?.updateAttachment()
      self?.resize()
    }
  }

  /// The system may ask to download a language in a sheet on this panel, and
  /// moves the panel to make room. An attached window would move along, which
  /// is the whole screenshot, so the panel stands alone for that time.
  private func updateAttachment() {
    guard let panel, let host else { return }
    if staysApart?() == true {
      guard frameBeforeLeaving == nil else { return }
      frameBeforeLeaving = panel.frame
      wasDraggedBeforeLeaving = isDragged(panel)
      host.removeChildWindow(panel)
      panel.orderFrontRegardless()
    } else if let frame = frameBeforeLeaving {
      frameBeforeLeaving = nil
      panel.setFrameTopLeftPoint(CGPoint(x: frame.minX, y: frame.maxY))
      if !wasDraggedBeforeLeaving { placedFrame = panel.frame }
      host.addChildWindow(panel, ordered: .above)
    }
  }

  /// The window grows with its content by itself, down from the top left
  /// corner, so only that corner tells whether it was dragged.
  private func isDragged(_ panel: RecognitionPanel) -> Bool {
    panel.isPlaced
      && (abs(panel.frame.minX - placedFrame.minX) > 0.5
        || abs(panel.frame.maxY - placedFrame.maxY) > 0.5)
  }

  func close() {
    changes = nil
    places = nil
    staysApart = nil
    host = nil
    frameBeforeLeaving = nil
    guard let panel else { return }
    self.panel = nil
    panel.parent?.removeChildWindow(panel)
    panel.orderOut(nil)
  }

  private func resize() {
    guard let panel, let places, let content = panel.contentView else { return }
    let size = content.fittingSize
    let (picture, toolbar, screen) = places()
    if isDragged(panel) {
      // It stays where it was put, as far as it still fits there.
      let moved = CGRect(
        x: panel.frame.minX, y: panel.frame.maxY - size.height,
        width: size.width, height: size.height)
      let current = NSScreen.screens.first { $0.frame.intersects(panel.frame) }?.frame ?? screen
      panel.setFrame(EditorOverlayLayout.shift(moved, into: current), display: true)
      return
    }
    placedFrame = EditorOverlayLayout.panelFrame(
      picture: picture, toolbar: toolbar, screenBounds: screen, panelSize: size)
    panel.setFrame(placedFrame, display: true)
    placedFrame = panel.frame
    panel.isPlaced = true
  }
}

private final class RecognitionPanel: NSPanel {
  var isPlaced = false

  init(content: some View) {
    super.init(
      contentRect: CGRect(x: 0, y: 0, width: 320, height: 120),
      styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
    isOpaque = false
    backgroundColor = .clear
    hasShadow = true
    hidesOnDeactivate = false
    isReleasedWhenClosed = false
    isMovableByWindowBackground = true
    contentView = FirstMouseHostingView(rootView: content)
  }

  // Shortcuts keep working in the editor.
  override var canBecomeKey: Bool { false }
}

struct RecognitionPanelView: View {
  @ObservedObject var viewModel: EditorToolbarViewModel
  var tool = EditorTool.ocr
  let onAction: (EditorStyleMenuAction) -> Void
  let onClose: () -> Void

  var body: some View {
    VStack(spacing: 0) {
      HStack(spacing: 6) {
        Image(systemName: "line.3.horizontal")
          .foregroundStyle(.secondary)
        Text(
          tool == .translate
            ? tr("翻译", "Translate") : tr("文字识别", "Text Recognition")
        )
          .fontWeight(.semibold)
        Spacer()
        Image(systemName: "xmark").hidden()
      }
      .font(.system(size: 12))
      .padding(.horizontal, 12)
      .frame(height: 32)
      .overlay {
        WindowDragArea()
          .help(tr("拖动可以移动窗口", "Drag to move the window"))
      }
      .overlay(alignment: .trailing) {
        Button(action: onClose) {
          Image(systemName: "xmark")
            .font(.system(size: 11, weight: .semibold))
            .foregroundStyle(.secondary)
            .frame(width: 32, height: 32)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(tr("关闭", "Close"))
        .accessibilityLabel(tr("关闭", "Close"))
      }
      Divider()
      EditorToolStylePanel(
        model: viewModel.model,
        tool: tool,
        tableSearch: viewModel.tableSearch,
        translation: viewModel.translation,
        onAction: onAction,
        onDismiss: {},
        onPalette: {}
      )
    }
    .fixedSize()
    .background(Color(nsColor: .windowBackgroundColor))
    .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
    .overlay {
      RoundedRectangle(cornerRadius: 12, style: .continuous)
        .strokeBorder(Color.primary.opacity(0.12), lineWidth: 1)
    }
  }
}

/// Moves the window that it is in.
private struct WindowDragArea: NSViewRepresentable {
  final class DragView: NSView {
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with event: NSEvent) { window?.performDrag(with: event) }
    override func resetCursorRects() { addCursorRect(bounds, cursor: .openHand) }
  }

  func makeNSView(context: Context) -> DragView { DragView() }
  func updateNSView(_ view: DragView, context: Context) {}
}
