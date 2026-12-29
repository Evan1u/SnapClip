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
  static let version = "2.4.0"
  /// The version that ran last. Versions before 2.3.0 did not store it.
  static let preferenceKey = "lastVersion"

  static var notes: [Note] {
    [
      Note(
        symbol: "1.circle",
        title: tr("序号标注", "Numbered Steps"),
        text: tr(
          "点工具栏的 ① 或按 N，单击依次放上 1、2、3。按住拖动会带出箭头，双击可以改数字，删掉一个后面的自动补上。",
          "Click ① in the toolbar or press N, then click to place 1, 2, 3. Drag to add an arrow, double-click to change a number, and delete one to renumber the rest."
        )),
      Note(
        symbol: "tablecells",
        title: tr("复制表格", "Copy Tables"),
        text: tr(
          "截图里有表格时，点工具栏的“OCR”，会列出行和列，可以复制到 Excel，或复制成 Markdown。容易认错的格子标成橙色。",
          "When a picture shows a table, OCR in the toolbar lists its rows and columns. Copy it for Excel or as Markdown. Cells that are easily misread are marked orange."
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
