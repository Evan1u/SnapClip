import AppKit
import SwiftUI

/// Every kept screenshot. The menu only lists the newest.
@MainActor
final class LibraryWindow: NSObject, NSWindowDelegate {
  static let shared = LibraryWindow()

  private var window: NSWindow?

  var isOpen: Bool { window != nil }

  func show(model: AppModel) {
    let window = window ?? makeWindow(model: model)
    self.window = window
    NSApp.activate(ignoringOtherApps: true)
    window.makeKeyAndOrderFront(nil)
  }

  func windowWillClose(_ notification: Notification) {
    // Frees the thumbnails.
    window?.contentView = nil
    window = nil
  }

  private func makeWindow(model: AppModel) -> NSWindow {
    let window = NSWindow(
      contentRect: CGRect(x: 0, y: 0, width: 780, height: 620),
      styleMask: [.titled, .closable, .miniaturizable, .resizable], backing: .buffered,
      defer: false)
    window.isReleasedWhenClosed = false
    window.delegate = self
    window.contentMinSize = CGSize(width: 540, height: 360)
    window.contentView = NSHostingView(
      rootView: LibraryView(model: model) { [weak window] in window?.title = $0 })
    window.setContentSize(CGSize(width: 780, height: 620))
    window.center()
    return window
  }
}

struct LibraryView: View {
  @ObservedObject var model: AppModel
  @ObservedObject private var history: HistoryStore
  private let onTitleChange: (String) -> Void
  @Environment(\.colorScheme) private var colorScheme

  init(model: AppModel, onTitleChange: @escaping (String) -> Void) {
    self.model = model
    self.onTitleChange = onTitleChange
    _history = ObservedObject(wrappedValue: model.history)
  }

  var body: some View {
    VStack(spacing: 0) {
      header
      Rectangle()
        .fill(SnapClipDesign.divider(for: colorScheme))
        .frame(height: 1)
      if history.items.isEmpty {
        ContentUnavailableView(
          history.isLost ? LostHistory.title : tr("还没有截图", "No screenshots yet"),
          systemImage: "photo.stack",
          description: history.isLost ? Text(LostHistory.hint) : nil)
          .frame(maxWidth: .infinity, maxHeight: .infinity)
      } else {
        ScrollView {
          LazyVGrid(
            columns: [GridItem(.adaptive(minimum: 232), spacing: SnapClipDesign.spaceSM)],
            spacing: SnapClipDesign.spaceSM
          ) {
            ForEach(Array(history.items.enumerated()), id: \.element.id) { index, item in
              HistoryItemView(item: item, position: index + 1, isCard: true, model: model)
            }
          }
          .padding(20)
        }
      }
    }
    .frame(minWidth: 540, maxWidth: .infinity, minHeight: 360, maxHeight: .infinity)
    .background(SnapClipDesign.background(for: colorScheme))
    .foregroundStyle(SnapClipDesign.textPrimary(for: colorScheme))
    .tint(SnapClipDesign.accent)
    .id(model.language)
    .onChange(of: model.language, initial: true) {
      onTitleChange(tr("截图仓库", "Screenshot Library"))
    }
  }

  private var header: some View {
    HStack {
      VStack(alignment: .leading, spacing: 3) {
        Text(
          tr(
            "共 \(history.items.count) 张，占用 \(history.sizeText)",
            "Screenshots: \(history.items.count), using \(history.sizeText)")
        )
        .font(SnapClipDesign.heading)
        HStack(spacing: 6) {
          Circle()
            .fill(model.statusIsError ? SnapClipDesign.accentStrong : SnapClipDesign.accent)
            .frame(width: 6, height: 6)
          Text(model.statusMessage)
            .font(SnapClipDesign.caption)
            .foregroundStyle(SnapClipDesign.textSecondary(for: colorScheme))
            .lineLimit(1)
        }
      }
      Spacer()
      if !history.items.isEmpty {
        Button(action: model.askToClearHistory) {
          Label(tr("清空…", "Clear…"), systemImage: "trash")
        }
        .buttonStyle(SettingsSecondaryButtonStyle())
        .disabled(model.isEditing)
      }
    }
    .padding(.horizontal, 20)
    .frame(height: 60)
  }
}
