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
  static let version = "2.5.0"
  /// The version that ran last. Versions before 2.3.0 did not store it.
  static let preferenceKey = "lastVersion"

  static var notes: [Note] {
    [
      Note(
        symbol: "photo.stack",
        title: tr("历史截图会保留", "Screenshots Are Kept"),
        text: tr(
          "以前只在内存里放三张，现在存成本机的图片文件，退出和更新后还在。默认保留 20 张，可以改成 50、100、200 张或不限。更多的在“截图仓库”里，点“查看全部”打开。",
          "Your history used to be three pictures in memory. Now it is saved as files on this Mac and survives quitting and updates. It keeps 20 by default, or 50, 100, 200 or all of them. Click View All to open the library."
        )),
      Note(
        symbol: "lock.open",
        title: tr("这些文件没有加密", "The Files Are Not Encrypted"),
        text: tr(
          "历史截图不上传，也不加密。在“设置 → 历史截图”里可以看占用的空间，随时清空。",
          "The history is never uploaded, and it is not encrypted. See its size and clear it at any time in Settings → History."
        )),
      Note(
        symbol: "switch.2",
        title: tr("选择显示哪些功能", "Choose What You See"),
        text: tr(
          "在“设置 → 功能”里关掉用不到的功能，工具栏和屏幕上方的工具条会跟着变短，对应的快捷键也停用。",
          "Turn off what you don't use in Settings → Features. The toolbar and the bar at the top get shorter, and the keys of hidden features stop working."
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
