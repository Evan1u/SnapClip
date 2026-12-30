import AppKit
import SwiftUI

/// Buttons react to the first click, even while another app is in front.
final class FirstMouseHostingView<Content: View>: NSHostingView<Content> {
  override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
}

@MainActor
final class CaptureModeModel: ObservableObject {
  @Published var kind = CaptureKind.screenshot
}

/// The dark bar at the top of the screen that switches between the kinds of
/// captures. It can be dragged, and moves along to the display in use.
@MainActor
final class CaptureModeBar: NSView {
  private static let gripWidth: CGFloat = 26

  let model = CaptureModeModel()
  private let hosting: FirstMouseHostingView<CaptureModeButtons>
  /// Where it was dragged to, else it is centered.
  private var movedOrigin: CGPoint?
  private var dragOffset: CGPoint?

  init(onSelect: @escaping (CaptureKind) -> Void) {
    hosting = FirstMouseHostingView(
      rootView: CaptureModeButtons(model: model, onSelect: onSelect))
    super.init(frame: .zero)
    let size = hosting.fittingSize
    frame.size = CGSize(width: Self.gripWidth + size.width, height: size.height)
    hosting.frame = CGRect(
      x: Self.gripWidth, y: 0, width: size.width, height: size.height)
    addSubview(hosting)
    setAccessibilityLabel(tr("截图方式", "Kind of capture"))
  }

  required init?(coder: NSCoder) {
    fatalError("init(coder:) is not supported")
  }

  /// `topInset` keeps it clear of the menu bar and the camera housing.
  func attach(to view: NSView, topInset: CGFloat) {
    if superview !== view {
      removeFromSuperview()
      view.addSubview(self)
    }
    place(in: view.bounds, topInset: topInset)
  }

  func place(in bounds: CGRect, topInset: CGFloat) {
    let origin =
      movedOrigin
      ?? CGPoint(
        x: (bounds.midX - frame.width / 2).rounded(),
        y: bounds.maxY - topInset - 12 - frame.height)
    setFrameOrigin(clamped(origin, in: bounds))
  }

  private func clamped(_ origin: CGPoint, in bounds: CGRect) -> CGPoint {
    CGPoint(
      x: min(max(origin.x, bounds.minX + 4), bounds.maxX - 4 - frame.width),
      y: min(max(origin.y, bounds.minY + 4), bounds.maxY - 4 - frame.height))
  }

  override func draw(_ dirtyRect: NSRect) {
    let outline = NSBezierPath(
      roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), xRadius: 10, yRadius: 10)
    NSColor(srgbRed: 0x26 / 255, green: 0x26 / 255, blue: 0x25 / 255, alpha: 0.97).setFill()
    outline.fill()
    NSColor.white.withAlphaComponent(0.14).setStroke()
    outline.stroke()
    NSColor.white.withAlphaComponent(0.45).setFill()
    for row in -1...1 {
      for column in 0...1 {
        let center = CGPoint(x: 12 + CGFloat(column) * 5, y: bounds.midY + CGFloat(row) * 5)
        NSBezierPath(ovalIn: CGRect(x: center.x - 1.2, y: center.y - 1.2, width: 2.4, height: 2.4))
          .fill()
      }
    }
  }

  override func resetCursorRects() {
    addCursorRect(bounds, cursor: .arrow)
  }

  // Clicks between the buttons must not reach the view below either.

  override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

  override func mouseDown(with event: NSEvent) {
    guard let superview else { return }
    let point = superview.convert(event.locationInWindow, from: nil)
    dragOffset = CGPoint(x: point.x - frame.minX, y: point.y - frame.minY)
  }

  override func mouseDragged(with event: NSEvent) {
    guard let superview, let dragOffset else { return }
    let point = superview.convert(event.locationInWindow, from: nil)
    let origin = clamped(
      CGPoint(x: point.x - dragOffset.x, y: point.y - dragOffset.y), in: superview.bounds)
    movedOrigin = origin
    setFrameOrigin(origin)
  }

  override func mouseUp(with event: NSEvent) {
    dragOffset = nil
  }
}

struct CaptureModeButtons: View {
  @ObservedObject var model: CaptureModeModel
  let onSelect: (CaptureKind) -> Void
  @State private var hovered: CaptureKind?

  var body: some View {
    HStack(spacing: 4) {
      ForEach(CaptureKind.visibleCases, id: \.self) { kind in
        let isSelected = kind == model.kind
        Button {
          onSelect(kind)
        } label: {
          Text(kind.title)
            .font(.system(size: 13, weight: isSelected ? .semibold : .regular))
            .foregroundStyle(isSelected ? Color(hex: "262625") : .white.opacity(0.95))
            .fixedSize()
            .padding(.horizontal, 13)
            .frame(height: 28)
            .background(
              .white.opacity(isSelected ? 1 : hovered == kind ? 0.14 : 0),
              in: RoundedRectangle(cornerRadius: 6, style: .continuous)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovered = $0 ? kind : nil }
        .accessibilityAddTraits(isSelected ? .isSelected : [])
      }
    }
    .padding(.vertical, 7)
    .padding(.trailing, 8)
  }
}
