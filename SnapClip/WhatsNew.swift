import AppKit
import SwiftUI

/// What is new, told once after an update.
enum WhatsNew {
  struct Note: Identifiable {
    let symbol: String
    let title: String
    let text: String
    var id: String { symbol }
  }

  /// The version these notes are about. Later ones without notes stay quiet.
  static let version = "2.3.0"
  /// The version that ran last. Versions before 2.3.0 did not store it.
  static let preferenceKey = "lastVersion"

  static var notes: [Note] {
    [
      Note(
        symbol: "video",
        title: tr("录屏", "Screen Recording"),
        text: tr(
          "按截图快捷键，点屏幕上方的“录屏”，框选区域就能录。可以存成 MP4 或 GIF，也能录下电脑声音、麦克风和摄像头。",
          "Press the capture shortcut, click Record at the top of the screen and choose an area. Save an MP4 or a GIF, with sound, microphone and camera."
        )),
      Note(
        symbol: "rectangle.topthird.inset.filled",
        title: tr("屏幕上方的工具条", "A Bar at the Top of the Screen"),
        text: tr(
          "截图时直接切换到长截图、录屏或提取文字。挡住内容时，可以拖到别处。",
          "Switch to a long screenshot, a recording or copying text while you capture. Drag the bar if it is in the way."
        )),
      Note(
        symbol: "macwindow",
        title: tr("自动框出窗口", "Windows Are Outlined"),
        text: tr(
          "鼠标下的窗口会自动框出来，点一下就截好，不用再按空格。按住拖动仍是自由框选。",
          "The window under the mouse is outlined. Click to capture it, without pressing Space, or drag for any region."
        )),
      Note(
        symbol: "plus.magnifyingglass",
        title: tr("放大镜", "Magnifier"),
        text: tr(
          "选择时显示放大的像素、坐标和颜色值。方向键每次移动 1 个像素，加 Shift 是 10 个。",
          "See enlarged pixels, position and color while you select. Arrow keys move by 1 pixel, with Shift by 10."
        )),
    ]
  }

  static func isDue(seen: String?, isNewComputer: Bool) -> Bool {
    guard let seen else { return !isNewComputer }
    return seen.compare(version, options: .numeric) == .orderedAscending
  }
}

/// It appears by itself after an update, so it never takes the keyboard away
/// from the app in use.
@MainActor
final class WhatsNewWindow {
  static let shared = WhatsNewWindow()

  private var window: NSWindow?

  func show(activating: Bool) {
    let window = window ?? makeWindow()
    self.window = window
    if activating {
      NSApp.activate(ignoringOtherApps: true)
      window.makeKeyAndOrderFront(nil)
    } else {
      window.orderFrontRegardless()
    }
  }

  private func makeWindow() -> NSWindow {
    let content = FirstMouseHostingView(
      rootView: WhatsNewView { [weak self] in
        self?.window?.close()
        self?.window = nil
      })
    let window = NSWindow(
      contentRect: CGRect(origin: .zero, size: content.fittingSize),
      styleMask: [.titled, .closable, .fullSizeContentView], backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.title = tr("SnapClip 更新内容", "What's New in SnapClip")
    window.titleVisibility = .hidden
    window.titlebarAppearsTransparent = true
    window.isMovableByWindowBackground = true
    window.contentView = content
    window.center()
    return window
  }
}

struct WhatsNewView: View {
  let onDone: () -> Void
  @Environment(\.colorScheme) private var colorScheme

  var body: some View {
    VStack(alignment: .leading, spacing: 20) {
      HStack(spacing: SnapClipDesign.spaceSM) {
        SnapClipMark(size: 44)
        VStack(alignment: .leading, spacing: SnapClipDesign.spaceXS) {
          Text(tr("SnapClip \(WhatsNew.version) 更新了", "SnapClip \(WhatsNew.version) Is Here"))
            .font(SnapClipDesign.brandTitle)
          Text(tr("这个版本有这些新内容：", "This is new in this version:"))
            .font(SnapClipDesign.caption)
            .foregroundStyle(SnapClipDesign.textSecondary(for: colorScheme))
        }
      }

      VStack(alignment: .leading, spacing: 16) {
        ForEach(WhatsNew.notes) { note in
          HStack(alignment: .top, spacing: 14) {
            Image(systemName: note.symbol)
              .font(.system(size: 16))
              .foregroundStyle(SnapClipDesign.accent)
              .frame(width: 24)
              .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 3) {
              Text(note.title).font(.system(size: 13, weight: .semibold))
              Text(note.text)
                .font(.system(size: 12))
                .foregroundStyle(SnapClipDesign.textSecondary(for: colorScheme))
                .fixedSize(horizontal: false, vertical: true)
            }
          }
        }
      }
      .padding(18)
      .frame(maxWidth: .infinity, alignment: .leading)
      .background(
        SnapClipDesign.surface(for: colorScheme),
        in: RoundedRectangle(cornerRadius: 12, style: .continuous))

      Button(action: onDone) {
        Text(tr("知道了", "Got It"))
          .font(.system(size: 13, weight: .semibold))
          .foregroundStyle(.white)
          .frame(width: 112, height: 34)
          .background(
            SnapClipDesign.accent,
            in: RoundedRectangle(cornerRadius: SnapClipDesign.radiusS, style: .continuous))
      }
      .buttonStyle(.plain)
      .keyboardShortcut(.defaultAction)
      .frame(maxWidth: .infinity, alignment: .trailing)
    }
    .padding(28)
    .padding(.top, 8)
    .frame(width: 460)
    .background(SnapClipDesign.background(for: colorScheme))
    .foregroundStyle(SnapClipDesign.textPrimary(for: colorScheme))
  }
}
