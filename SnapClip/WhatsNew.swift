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
  static let version = "2.6.0"
  /// The version that ran last. Versions before 2.3.0 did not store it.
  static let preferenceKey = "lastVersion"

  static var notes: [Note] {
    [
      Note(
        symbol: "character.bubble",
        title: tr("截图翻译", "Translate a Screenshot"),
        text: tr(
          "点工具栏上的“翻译”，截图里的文字会译成中文或英文，译文可以复制。用 macOS 自带的翻译，在本机完成，需要 macOS 15。",
          "Click Translate in the toolbar to turn the text in a screenshot into Chinese or English, ready to copy. It uses the translation built into macOS, on this Mac, and needs macOS 15."
        )),
      Note(
        symbol: "text.viewfinder",
        title: tr("英文识别更准", "English Is Read More Accurately"),
        text: tr(
          "英文截图里容易认错的字母少了，“复制全部文字”也一样。",
          "Fewer letters are misread in English screenshots, also when you copy all text."
        )),
      Note(
        symbol: "folder",
        title: tr("自己选截图仓库的位置", "Choose Where the Library Is Kept"),
        text: tr(
          "在“设置 → 历史截图”里换一个文件夹，已有的截图会一起搬过去。这些图片没有加密，选同步文件夹时请留意。",
          "Pick another folder in Settings → History, and your screenshots move along. The pictures are not encrypted, so take care with synced folders."
        )),
      Note(
        symbol: "photo.stack",
        title: tr("截图仓库随时能打开", "The Library Is Always at Hand"),
        text: tr(
          "“截图仓库”按钮一直在菜单里“最近截图”的右侧。清空历史截图改到了仓库窗口和设置里。",
          "Its button is always to the right of Recent in the menu. Clearing the history is now in the library window and in Settings."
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
