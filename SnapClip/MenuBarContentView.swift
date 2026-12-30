import AppKit
import ImageIO
import SwiftUI

struct MenuBarContentView: View {
  @ObservedObject var model: AppModel
  @ObservedObject private var history: HistoryStore
  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.openSettings) private var openSettings

  init(model: AppModel) {
    self.model = model
    _history = ObservedObject(wrappedValue: model.history)
  }

  var body: some View {
    ZStack {
      SnapClipDesign.background(for: colorScheme)
        .ignoresSafeArea()

      VStack(alignment: .leading, spacing: SnapClipDesign.spaceM) {
        header
        UpdateBanner(updater: model.updater)
        if model.isRecording {
          recordingSection
        } else {
          captureSection
        }
        historySection
        footer
      }
      .padding(SnapClipDesign.spaceM)
    }
    .frame(width: 376)
    .foregroundStyle(SnapClipDesign.textPrimary(for: colorScheme))
    .tint(SnapClipDesign.accent)
    .id(model.language)
    .onReceive(
      NotificationCenter.default.publisher(for: NSApplication.willTerminateNotification)
    ) { _ in
      model.shutdown()
    }
  }

  private var header: some View {
    HStack(spacing: SnapClipDesign.spaceSM) {
      SnapClipMark(size: 38)

      VStack(alignment: .leading, spacing: SnapClipDesign.spaceXS) {
        Text("SnapClip")
          .font(SnapClipDesign.brandTitle)

        HStack(spacing: 6) {
          Circle()
            .fill(model.statusIsError ? SnapClipDesign.accentStrong : SnapClipDesign.accent)
            .frame(width: 6, height: 6)

          Text(model.statusMessage)
            .font(SnapClipDesign.caption)
            .foregroundStyle(
              model.statusIsError
                ? SnapClipDesign.accentStrong
                : SnapClipDesign.textSecondary(for: colorScheme)
            )
            .lineLimit(2)
        }
      }

      Spacer(minLength: SnapClipDesign.spaceS)

      if model.isCapturing || model.recognizingItemID != nil || model.savingItemID != nil {
        ProgressView()
          .controlSize(.small)
          .tint(SnapClipDesign.accent)
          .accessibilityLabel(
            model.isCapturing
              ? tr("正在截图", "Taking screenshot")
              : model.recognizingItemID != nil
                ? tr("正在识别文字", "Recognizing text")
                : tr("正在保存图片", "Saving image")
          )
      }
    }
    .accessibilityElement(children: .combine)
  }

  private var recordingSection: some View {
    VStack(spacing: SnapClipDesign.spaceS) {
      CaptureButton(
        title: tr("结束并保存录屏", "Stop and Save Recording"),
        subtitle: tr("存到桌面，并放进剪贴板", "To the desktop and the clipboard"),
        systemImage: "stop.circle",
        shortcut: model.interactiveShortcut.displayString,
        disabled: false
      ) {
        model.finishRecording()
      }

      Button {
        model.toggleRecordingPause()
      } label: {
        Label(
          model.isRecordingPaused
            ? tr("继续录屏", "Resume Recording") : tr("暂停录屏", "Pause Recording"),
          systemImage: model.isRecordingPaused ? "play" : "pause"
        )
        .frame(maxWidth: .infinity, minHeight: 28)
        .contentShape(Rectangle())
      }
      .buttonStyle(.plain)
      .font(SnapClipDesign.body.weight(.semibold))
      .foregroundStyle(SnapClipDesign.textSecondary(for: colorScheme))
    }
  }

  private var captureSection: some View {
    VStack(spacing: SnapClipDesign.spaceS) {
      CaptureButton(
        title: tr("截取选区或窗口", "Capture Region or Window"),
        subtitle: tr("拖动框选，或点一下窗口", "Drag, or click a window"),
        systemImage: "rectangle.dashed",
        shortcut: model.interactiveShortcut.displayString,
        disabled: model.isCapturing
      ) {
        model.capture(.interactive)
      }

      CaptureButton(
        title: tr("截取主显示器", "Capture Main Display"),
        subtitle: tr("复制整个主屏幕", "Copy the entire main display"),
        systemImage: "display",
        shortcut: model.mainDisplayShortcut.displayString,
        disabled: model.isCapturing
      ) {
        model.capture(.mainDisplay)
      }

      if model.canOpenPermissionSettings {
        PermissionBanner(
          message: tr(
            "需要允许屏幕录制，截图内容才会进入剪贴板。",
            "Allow Screen Recording so SnapClip can take screenshots."),
          primaryTitle: tr("打开设置", "Open Settings"),
          primaryAction: model.openScreenCaptureSettings
        )
      }

      if model.hotKeyPermissionRequired {
        PermissionBanner(
          message: tr(
            "允许辅助功能后，SnapClip 才能接管系统截图键。",
            "Allow Accessibility so SnapClip can take over the system screenshot keys."),
          primaryTitle: tr("授予权限", "Allow"),
          primaryAction: model.requestHotKeyPermission,
          secondaryTitle: tr("重新检测", "Check Again"),
          secondaryAction: model.retryHotKeys
        )
      }
    }
  }

  private var historySection: some View {
    VStack(alignment: .leading, spacing: SnapClipDesign.spaceS) {
      HStack(spacing: SnapClipDesign.spaceS) {
        SnapClipSectionLabel(title: tr("最近截图", "Recent"), systemImage: "photo.stack")

        Spacer()

        if !history.items.isEmpty {
          Text(tr("\(history.items.count) 张", "\(history.items.count)"))
            .font(SnapClipDesign.caption)
            .foregroundStyle(SnapClipDesign.textSecondary(for: colorScheme))

          Button {
            model.askToClearHistory()
          } label: {
            Label(tr("清空…", "Clear…"), systemImage: "trash")
              .labelStyle(.titleAndIcon)
          }
          .disabled(model.isEditing)
          .buttonStyle(.plain)
          .font(SnapClipDesign.caption.weight(.semibold))
          .foregroundStyle(SnapClipDesign.textSecondary(for: colorScheme))
          .accessibilityLabel(tr("清空截图历史", "Clear screenshot history"))
        }
      }

      if history.items.isEmpty {
        EmptyHistoryView()
      } else {
        let shown = Self.listed(
          of: history.items.count, screenHeight: NSScreen.main?.frame.height ?? 900)
        ForEach(Array(history.items.prefix(shown).enumerated()), id: \.element.id) { index, item in
          HistoryItemView(item: item, position: index + 1, model: model)
        }
        if shown < history.items.count {
          Button {
            model.openLibrary()
          } label: {
            Text(tr("查看全部 \(history.items.count) 张", "View All \(history.items.count)"))
              .frame(maxWidth: .infinity)
          }
          .buttonStyle(SettingsSecondaryButtonStyle())
        }
      }
    }
    .onAppear { history.forgetMissing() }
  }

  /// At most five, and fewer where the menu would not fit on the screen.
  static func listed(of count: Int, screenHeight: CGFloat) -> Int {
    // A row takes 94 points, everything else about 410 with the menu bar.
    let fitting = Int((screenHeight - 410) / 94)
    return min(count, HistoryStore.menuCapacity, max(1, fitting))
  }

  private var footer: some View {
    HStack(spacing: SnapClipDesign.spaceS) {
      Button {
        NSApp.activate(ignoringOtherApps: true)
        openSettings()
      } label: {
        Label(tr("设置…", "Settings…"), systemImage: "gearshape")
          .frame(minHeight: 32)
          .contentShape(Rectangle())
      }

      Spacer()

      if model.pinCount > 0 {
        Button {
          model.closeAllPins()
        } label: {
          Label(tr(
            "关闭全部贴图（\(model.pinCount)）",
            "Close All Pins (\(model.pinCount))"), systemImage: "pin.slash")
            .frame(minHeight: 32)
            .contentShape(Rectangle())
        }

        Spacer()
      }

      Button {
        NSApp.terminate(nil)
      } label: {
        Label(tr("退出", "Quit"), systemImage: "power")
          .frame(minHeight: 32)
          .contentShape(Rectangle())
      }
    }
    .buttonStyle(.plain)
    .font(SnapClipDesign.caption.weight(.semibold))
    .foregroundStyle(SnapClipDesign.textSecondary(for: colorScheme))
    .padding(.top, SnapClipDesign.spaceXS)
    .overlay(alignment: .top) {
      Rectangle()
        .fill(SnapClipDesign.divider(for: colorScheme))
        .frame(height: 1)
    }
  }
}

private struct CaptureButton: View {
  @State private var isHovered = false

  let title: String
  let subtitle: String
  let systemImage: String
  let shortcut: String
  let disabled: Bool
  let action: () -> Void

  private var showsHoverState: Bool {
    isHovered && !disabled
  }

  var body: some View {
    Button(action: action) {
      HStack(spacing: SnapClipDesign.spaceSM) {
        Image(systemName: systemImage)
          .font(.system(size: 17, weight: .semibold))
          .symbolRenderingMode(.hierarchical)
          .frame(width: 22)

        VStack(alignment: .leading, spacing: 2) {
          Text(title)
            .font(SnapClipDesign.heading)
          Text(subtitle)
            .font(SnapClipDesign.caption)
            .opacity(0.7)
        }

        Spacer(minLength: SnapClipDesign.spaceS)

        Text(shortcut)
          .font(SnapClipDesign.metadata)
          .padding(.horizontal, SnapClipDesign.spaceS)
          .padding(.vertical, 6)
          .background(
            showsHoverState
              ? SnapClipDesign.porcelain.opacity(0.2)
              : SnapClipDesign.graphite.opacity(0.07),
            in: RoundedRectangle(cornerRadius: 6, style: .continuous)
          )
      }
      .padding(.horizontal, SnapClipDesign.spaceSM)
      .frame(maxWidth: .infinity, minHeight: 48, alignment: .leading)
      .contentShape(Rectangle())
    }
    .buttonStyle(SnapClipCaptureButtonStyle(isHovered: showsHoverState))
    .disabled(disabled)
    .opacity(disabled ? 0.55 : 1)
    .onHover { hovering in
      withAnimation(.easeOut(duration: 0.12)) {
        isHovered = hovering
      }
    }
    .accessibilityLabel(tr("\(title)，快捷键 \(shortcut)", "\(title), shortcut \(shortcut)"))
  }
}

private struct PermissionBanner: View {
  @Environment(\.colorScheme) private var colorScheme

  let message: String
  let primaryTitle: String
  let primaryAction: () -> Void
  var secondaryTitle: String?
  var secondaryAction: (() -> Void)?

  var body: some View {
    HStack(alignment: .top, spacing: SnapClipDesign.spaceS) {
      Image(systemName: "exclamationmark.triangle.fill")
        .foregroundStyle(SnapClipDesign.accent)
        .symbolRenderingMode(.hierarchical)

      VStack(alignment: .leading, spacing: 6) {
        Text(message)
          .font(SnapClipDesign.caption)
          .foregroundStyle(SnapClipDesign.textPrimary(for: colorScheme))

        HStack(spacing: SnapClipDesign.spaceSM) {
          Button(primaryTitle, action: primaryAction)
          if let secondaryTitle, let secondaryAction {
            Button(secondaryTitle, action: secondaryAction)
          }
        }
        .buttonStyle(.link)
        .font(SnapClipDesign.caption.weight(.semibold))
      }

      Spacer(minLength: 0)
    }
    .padding(SnapClipDesign.spaceSM)
    .frame(maxWidth: .infinity, alignment: .leading)
    .background(
      SnapClipDesign.accentSoft(for: colorScheme),
      in: RoundedRectangle(cornerRadius: SnapClipDesign.radiusS, style: .continuous)
    )
    .overlay {
      RoundedRectangle(cornerRadius: SnapClipDesign.radiusS, style: .continuous)
        .stroke(SnapClipDesign.accent.opacity(0.36), lineWidth: 1)
    }
  }
}

private struct UpdateBanner: View {
  @ObservedObject var updater: AppUpdater

  var body: some View {
    if let version = updater.availableVersion {
      PermissionBanner(
        message: updater.isInstalling
          ? tr(
            "正在更新到 v\(version)，完成后会自动重新打开。",
            "Updating to v\(version). SnapClip will reopen when it's done.")
          : tr(
            "新版本 v\(version) 可用。更新会重启 SnapClip 并关闭贴图。",
            "Version \(version) is available. Updating restarts SnapClip and closes pins."),
        primaryTitle: updater.isInstalling
          ? tr("正在更新…", "Updating…")
          : tr("更新并重启", "Update and Restart"),
        primaryAction: updater.installNow
      )
      .disabled(updater.isInstalling)
    }
  }
}

private struct EmptyHistoryView: View {
  @Environment(\.colorScheme) private var colorScheme

  var body: some View {
    VStack(spacing: SnapClipDesign.spaceS) {
      ZStack {
        RoundedRectangle(cornerRadius: 7, style: .continuous)
          .strokeBorder(
            SnapClipDesign.divider(for: colorScheme),
            style: StrokeStyle(lineWidth: 1, dash: [4, 3])
          )
          .frame(width: 48, height: 34)
          .rotationEffect(.degrees(-5))

        Image(systemName: "viewfinder")
          .font(.system(size: 22, weight: .medium))
          .foregroundStyle(SnapClipDesign.accent)
      }

      Text(tr("等待第一张截图", "No screenshots yet"))
        .font(SnapClipDesign.heading)

      Text(tr(
        "截图会自动复制，并保留在这里。",
        "Screenshots are copied automatically and kept here."))
        .font(SnapClipDesign.caption)
        .foregroundStyle(SnapClipDesign.textSecondary(for: colorScheme))
        .multilineTextAlignment(.center)
    }
    .padding(.horizontal, SnapClipDesign.spaceM)
    .frame(maxWidth: .infinity, minHeight: 116)
    .snapClipSurface()
    .accessibilityElement(children: .combine)
  }
}

/// A row in the menu or, `isCard`, a card in the library.
struct HistoryItemView: View {
  @State private var isHovered = false

  let item: ScreenshotItem
  let position: Int
  var isCard = false
  @ObservedObject var model: AppModel
  @Environment(\.colorScheme) private var colorScheme

  var body: some View {
    let layout =
      isCard
      ? AnyLayout(VStackLayout(spacing: SnapClipDesign.spaceS))
      : AnyLayout(HStackLayout(spacing: SnapClipDesign.spaceSM))
    layout {
      Button {
        model.copyImage(item)
      } label: {
        HistoryThumbnail(item: item, isLarge: isCard)
          .overlay(alignment: .bottomTrailing) {
            Image(systemName: "doc.on.doc")
              .font(.system(size: 9, weight: .bold))
              .foregroundStyle(SnapClipDesign.porcelain)
              .padding(5)
              .background(SnapClipDesign.graphiteStrong.opacity(0.78), in: Circle())
              .padding(5)
          }
      }
      .buttonStyle(.plain)
      .accessibilityLabel(tr("复制 \(timeText) 的截图", "Copy the screenshot from \(timeText)"))

      VStack(alignment: .center, spacing: 6) {
        HStack(spacing: SnapClipDesign.spaceS) {
          Text(String(format: tr("截图 %02d", "Shot %02d"), position))
            .font(SnapClipDesign.metadata)
            .foregroundStyle(SnapClipDesign.accent)

          Text(timeText)
            .font(SnapClipDesign.caption)
            .foregroundStyle(SnapClipDesign.textSecondary(for: colorScheme))

          Button {
            model.pin(item)
          } label: {
            Image(systemName: "pin")
              .font(.system(size: 11, weight: .semibold))
              .foregroundStyle(SnapClipDesign.accent)
              .frame(width: 22, height: 18)
              .contentShape(Rectangle())
          }
          .buttonStyle(.plain)
          .help(tr("贴图：把截图钉在屏幕最前面", "Pin: keep the screenshot on top of other windows"))
          .accessibilityLabel(tr("把 \(timeText) 的截图贴到屏幕上", "Pin the screenshot from \(timeText)"))
        }

        HStack(spacing: SnapClipDesign.spaceXS) {
          Button {
            model.openPreview(item)
          } label: {
            Label(tr("编辑", "Edit"), systemImage: "pencil")
          }
          .buttonStyle(SnapClipCompactButtonStyle())

          Button {
            model.copyRecognizedText(item)
          } label: {
            Label(ocrButtonTitle, systemImage: "text.viewfinder")
          }
          .buttonStyle(SnapClipCompactButtonStyle())
          .disabled(
            model.isEditing
              || item.ocrState == .recognizing
              || (model.recognizingItemID != nil && item.recognizedText == nil)
          )

          Button {
            model.saveToDesktop(item)
          } label: {
            Label(tr("保存", "Save"), systemImage: "square.and.arrow.down")
          }
          .buttonStyle(SnapClipCompactButtonStyle())
          .disabled(model.savingItemID != nil)
          .help(tr("保存到桌面", "Save to Desktop"))
          .accessibilityLabel(tr("保存截图到桌面", "Save the screenshot to the desktop"))
        }

        if case .failed(let message) = item.ocrState {
          Text(message)
            .font(SnapClipDesign.caption)
            .foregroundStyle(SnapClipDesign.accentStrong)
            .multilineTextAlignment(.center)
            .lineLimit(2)
        }
      }
      .frame(maxWidth: .infinity, minHeight: isCard ? 56 : 70, alignment: .center)
    }
    .padding(SnapClipDesign.spaceS)
    .snapClipSurface(isHovered: isHovered)
    .onHover { hovering in
      withAnimation(.easeOut(duration: 0.12)) {
        isHovered = hovering
      }
    }
  }

  private var timeText: String {
    Calendar.current.isDateInToday(item.capturedAt)
      ? item.capturedAt.formatted(date: .omitted, time: .standard)
      : item.capturedAt.formatted(
        .dateTime.month(.twoDigits).day(.twoDigits).hour().minute())
  }

  private var ocrButtonTitle: String {
    switch item.ocrState {
    case .recognizing:
      return tr("识别中…", "Reading…")
    case .completed:
      return tr("再次复制", "Copy Again")
    case .idle, .failed:
      return tr("复制文字", "Copy Text")
    }
  }
}

private struct HistoryThumbnail: View {
  let item: ScreenshotItem
  let isLarge: Bool
  @State private var image: CGImage?
  @State private var didDecode = false
  @Environment(\.colorScheme) private var colorScheme

  var body: some View {
    Color.clear
      .overlay {
        if let image {
          Image(decorative: image, scale: 2)
            .resizable()
            .scaledToFill()
        } else if didDecode {
          Image(systemName: "exclamationmark.triangle")
            .foregroundStyle(SnapClipDesign.accentStrong)
        }
      }
      .frame(width: isLarge ? nil : 112, height: isLarge ? nil : 70)
      .aspectRatio(1.6, contentMode: .fit)
      .background(SnapClipDesign.background(for: colorScheme))
      .clipShape(RoundedRectangle(cornerRadius: SnapClipDesign.radiusS, style: .continuous))
      .contentShape(Rectangle())
      .overlay {
        RoundedRectangle(cornerRadius: SnapClipDesign.radiusS, style: .continuous)
          .stroke(SnapClipDesign.materialEdge(for: colorScheme), lineWidth: 1)
      }
      .task(id: "\(item.id) \(item.imageRevision)") {
        let size = isLarge ? CGSize(width: 512, height: 320) : CGSize(width: 224, height: 140)
        let decoded = await ThumbnailDecoder.shared.image(of: item, filling: size)
        guard !Task.isCancelled else { return }
        image = decoded
        didDecode = true
      }
      // A long library would otherwise collect every thumbnail it has shown.
      .onDisappear {
        image = nil
        didDecode = false
      }
  }
}

/// Decodes one picture at a time, away from the main thread.
actor ThumbnailDecoder {
  static let shared = ThumbnailDecoder()

  func image(of item: ScreenshotItem, filling size: CGSize) -> CGImage? {
    // Scrolled past while waiting.
    guard !Task.isCancelled else { return nil }
    return Self.image(from: item.pngData, filling: size)
  }

  /// Covers the size and has its shape. Of tall pictures it shows the top,
  /// because all of it would shrink to a sliver.
  static func image(from pngData: Data, filling size: CGSize) -> CGImage? {
    guard
      let source = CGImageSourceCreateWithData(
        pngData as CFData, [kCGImageSourceShouldCache: false] as CFDictionary),
      let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
      let width = properties[kCGImagePropertyPixelWidth] as? CGFloat,
      let height = properties[kCGImagePropertyPixelHeight] as? CGFloat,
      width > 0, height > 0
    else { return nil }
    let scale = min(1, max(size.width / width, size.height / height))
    guard
      let thumbnail = CGImageSourceCreateThumbnailAtIndex(
        source, 0,
        [
          kCGImageSourceCreateThumbnailFromImageAlways: true,
          kCGImageSourceThumbnailMaxPixelSize: (max(width, height) * scale).rounded(),
          kCGImageSourceShouldCacheImmediately: true,
        ] as CFDictionary)
    else { return nil }

    // Drawn anew, because a cropped image keeps all of the original alive.
    let (w, h) = (CGFloat(thumbnail.width), CGFloat(thumbnail.height))
    let shape = size.width / size.height
    let crop = CGSize(width: min(w, (h * shape).rounded(.up)), height: min(h, (w / shape).rounded(.up)))
    let isTall = height > width * 2 / shape
    guard
      let context = CGContext(
        data: nil, width: Int(crop.width), height: Int(crop.height), bitsPerComponent: 8,
        bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
    else { return nil }
    context.draw(
      thumbnail,
      in: CGRect(
        x: ((crop.width - w) / 2).rounded(),
        y: isTall ? crop.height - h : ((crop.height - h) / 2).rounded(),
        width: w, height: h))
    return context.makeImage()
  }
}
