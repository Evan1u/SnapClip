import SwiftUI

enum SettingsPane: String, CaseIterable, Identifiable {
  case shortcuts
  case features
  case general
  case history
  case privacy

  var id: Self { self }

  var title: String {
    switch self {
    case .shortcuts: tr("快捷键", "Shortcuts")
    case .features: tr("功能", "Features")
    case .general: tr("通用", "General")
    case .history: tr("历史截图", "History")
    case .privacy: tr("隐私与权限", "Privacy & Permissions")
    }
  }

  var systemImage: String {
    switch self {
    case .shortcuts: "keyboard"
    case .features: "square.grid.2x2"
    case .general: "switch.2"
    case .history: "photo.stack"
    case .privacy: "checkmark.shield"
    }
  }
}

struct PreferencesView: View {
  @ObservedObject var model: AppModel
  @Environment(\.colorScheme) private var colorScheme
  @State private var selectedPane: SettingsPane = .shortcuts

  var body: some View {
    HStack(spacing: 0) {
      SettingsSidebar(model: model, selection: $selectedPane)
        .frame(width: 216)

      Rectangle()
        .fill(SnapClipDesign.divider(for: colorScheme))
        .frame(width: 1)

      VStack(spacing: 0) {
        Text(selectedPane.title)
          .font(SnapClipDesign.heading)
          .accessibilityAddTraits(.isHeader)
          .padding(.horizontal, 28)
          .frame(maxWidth: .infinity, minHeight: 52, alignment: .leading)

        Rectangle()
          .fill(SnapClipDesign.divider(for: colorScheme))
          .frame(height: 1)

        ScrollView {
          VStack(alignment: .leading, spacing: 20) {
            paneContent
          }
          .padding(.horizontal, 28)
          .padding(.top, 20)
          .padding(.bottom, 28)
          .frame(maxWidth: .infinity, alignment: .leading)
        }
      }
    }
    .frame(width: 760, height: 540)
    .background(SnapClipDesign.background(for: colorScheme).ignoresSafeArea())
    .foregroundStyle(SnapClipDesign.textPrimary(for: colorScheme))
    .tint(SnapClipDesign.accent)
    .navigationTitle(tr("SnapClip 设置", "SnapClip Settings"))
    // Rebuilds every row, including those whose inputs did not change.
    .id(model.language)
    .onAppear {
      model.refreshLoginItemStatus()
    }
  }

  @ViewBuilder
  private var paneContent: some View {
    switch selectedPane {
    case .shortcuts:
      shortcutsPane
    case .features:
      FeatureSettings(
        hidden: model.hiddenFeatures,
        onChange: { model.setFeature($0, isVisible: $1) },
        onShowAll: model.showAllFeatures
      )
    case .general:
      generalPane
    case .history:
      HistorySettings(model: model)
    case .privacy:
      privacyPane
    }
  }

  // MARK: - Shortcuts

  @ViewBuilder
  private var shortcutsPane: some View {
    SettingsSection(title: tr("截图快捷键", "Screenshot Shortcuts"), systemImage: "keyboard") {
      ShortcutRow(
        title: tr("选区或窗口", "Region or Window"),
        subtitle: tr(
          "拖动框选，或点一下鼠标下的窗口。",
          "Drag to select a region, or click the window under the mouse."),
        shortcut: model.interactiveShortcut,
        hasError: model.shortcutError?.action == .interactiveCapture,
        onChange: { model.updateShortcut($0, for: .interactiveCapture) },
        onRecordingChanged: model.setHotKeyRecording
      )

      SettingsRowDivider()

      ShortcutRow(
        title: tr("主显示器全屏", "Main Display"),
        subtitle: tr("截取当前主显示器并直接复制。", "Capture the main display and copy it right away."),
        shortcut: model.mainDisplayShortcut,
        hasError: model.shortcutError?.action == .mainDisplayCapture,
        onChange: { model.updateShortcut($0, for: .mainDisplayCapture) },
        onRecordingChanged: model.setHotKeyRecording
      )

      SettingsRowDivider()

      if let error = model.shortcutError {
        InlineErrorRow(message: error.message)
        SettingsRowDivider()
      }

      Label(
        tr(
          "单击快捷键框后按下新组合，按 Esc 取消。组合中必须包含修饰键。",
          "Click a shortcut, then press new keys with a modifier. Press Esc to cancel."),
        systemImage: "info.circle"
      )
      .font(SnapClipDesign.caption)
      .foregroundStyle(SnapClipDesign.textSecondary(for: colorScheme))
      .padding(.horizontal, SnapClipDesign.spaceM)
      .padding(.vertical, 10)
      .frame(maxWidth: .infinity, alignment: .leading)
    }

    if model.hotKeyPermissionRequired {
      SettingsCallout(
        systemImage: "exclamationmark.triangle.fill",
        title: tr("需要辅助功能权限", "Accessibility Permission Needed"),
        message: tr(
          "使用 ⇧⌘3 / ⇧⌘4 时，SnapClip 需要接管按键并阻止系统重复截图。",
          "To use ⇧⌘3 / ⇧⌘4, SnapClip has to take over these keys so that macOS doesn't take a second screenshot.")
      ) {
        HStack(spacing: SnapClipDesign.spaceS) {
          Button(tr("请求权限", "Request Permission"), action: model.requestHotKeyPermission)
            .buttonStyle(SettingsPrimaryButtonStyle())
          Button(tr("打开系统设置", "Open System Settings"), action: model.openAccessibilitySettings)
            .buttonStyle(SettingsSecondaryButtonStyle())
          Button(tr("重新检测", "Check Again"), action: model.retryHotKeys)
            .buttonStyle(SettingsLinkButtonStyle())
        }
      }
    }
  }

  // MARK: - General

  @ViewBuilder
  private var generalPane: some View {
    SettingsSection(title: tr("行为", "Behavior"), systemImage: "switch.2") {
      ToggleRow(
        title: tr("播放截图音效", "Play Sound"),
        subtitle: tr(
          "每次截图成功后播放系统截图音效。",
          "Play the system screenshot sound after each capture."),
        isOn: Binding(
          get: { model.soundEnabled },
          set: { model.setSoundEnabled($0) }
        )
      )

      SettingsRowDivider()

      ToggleRow(
        title: tr("登录时启动", "Launch at Login"),
        subtitle: tr(
          "登录这台 Mac 后自动在菜单栏运行 SnapClip。",
          "Start SnapClip in the menu bar when you log in to this Mac."),
        isOn: Binding(
          get: { model.launchAtLoginEnabled },
          set: { model.setLaunchAtLogin($0) }
        )
      )

      SettingsRowDivider()

      SettingsRow(
        title: tr("语言", "Language"),
        subtitle: tr("切换后立即生效。", "Changes take effect right away.")
      ) {
        Picker(
          tr("语言", "Language"),
          selection: Binding(
            get: { model.language },
            set: { model.setLanguage($0) }
          )
        ) {
          ForEach(AppLanguage.allCases) { language in
            Text(language.title).tag(language)
          }
        }
        .labelsHidden()
        .fixedSize()
      }

      if model.loginItemRequiresApproval {
        SettingsRowDivider()
        InlineNoticeRow(
          message: tr(
            "系统需要你批准 SnapClip 登录项，批准后才会自动启动。",
            "macOS needs you to approve SnapClip as a login item before it can start automatically."),
          actionTitle: tr("打开登录项设置", "Open Login Items"),
          action: model.openLoginItemSettings
        )
      }
    }

    UpdateSettingsSection(updater: model.updater)

    SettingsSection(title: tr("默认设置", "Defaults"), systemImage: "arrow.counterclockwise") {
      SettingsRow(
        title: tr("恢复快捷键与音效", "Restore Shortcuts and Sound"),
        subtitle: tr(
          "不会修改其他设置和截图历史。",
          "Your other settings and screenshot history stay as they are.")
      ) {
        Button {
          model.restoreDefaults()
        } label: {
          Label(tr("恢复默认", "Restore Defaults"), systemImage: "arrow.counterclockwise")
        }
        .buttonStyle(SettingsSecondaryButtonStyle())
      }
    }
  }

  // MARK: - Privacy

  @ViewBuilder
  private var privacyPane: some View {
    VStack(alignment: .leading, spacing: SnapClipDesign.spaceS) {
      SnapClipSectionLabel(title: tr("本机处理", "On This Mac"), systemImage: "lock")
        .padding(.horizontal, SnapClipDesign.spaceXS)

      SettingsCallout(
        systemImage: "checkmark.shield.fill",
        title: tr("仅在本机", "Only on this Mac"),
        message: model.history.folder?.isChosen == true ? tr(
          "SnapClip 不上传任何截图，只在检查和下载更新时访问 GitHub。历史截图存在你选的文件夹里，没有加密；同步或共享的文件夹里，别人也可能看到。",
          "SnapClip uploads no screenshots and only contacts GitHub to check for and download updates. The history is in the folder you chose, not encrypted. If it is synced or shared, others may see it.")
        : tr(
          "截图历史和 OCR 不离开这台 Mac；SnapClip 只在检查和下载更新时访问 GitHub。历史截图存在只有你能访问的文件夹里，没有加密，可以随时清空。",
          "Screenshot history and text recognition never leave this Mac. SnapClip only contacts GitHub to check for and download updates. The history is in a folder only you can open, not encrypted, and you can clear it at any time.")
      ) {
        EmptyView()
      }
    }

    SettingsSection(title: tr("系统权限", "System Permissions"), systemImage: "hand.raised") {
      SettingsRow(
        title: tr("屏幕录制", "Screen Recording"),
        subtitle: tr(
          "截图需要此权限，可随时在系统设置中撤销。",
          "Needed for screenshots. You can revoke it in System Settings at any time.")
      ) {
        Button(tr("打开系统设置", "Open System Settings"), action: model.openScreenCaptureSettings)
          .buttonStyle(SettingsSecondaryButtonStyle())
      }

      SettingsRowDivider()

      SettingsRow(
        title: tr("辅助功能", "Accessibility"),
        subtitle: tr(
          "使用 ⇧⌘3 / ⇧⌘4 时用于接管系统截图按键。",
          "Used to take over the system screenshot keys ⇧⌘3 / ⇧⌘4.")
      ) {
        Button(tr("打开系统设置", "Open System Settings"), action: model.openAccessibilitySettings)
          .buttonStyle(SettingsSecondaryButtonStyle())
      }
    }
  }
}

/// How many screenshots to keep, and what they take.
struct HistorySettings: View {
  @ObservedObject var model: AppModel
  @ObservedObject private var history: HistoryStore
  @Environment(\.colorScheme) private var colorScheme

  init(model: AppModel) {
    self.model = model
    _history = ObservedObject(wrappedValue: model.history)
  }

  var body: some View {
    VStack(alignment: .leading, spacing: SnapClipDesign.spaceSM) {
      SettingsSection(title: tr("历史截图", "History"), systemImage: "photo.stack") {
        SettingsRow(
          title: tr("保留张数", "Keep"),
          subtitle: tr("超出后删掉最旧的。", "The oldest ones go first.")
        ) {
          Picker(
            tr("保留张数", "Keep"),
            selection: Binding(
              get: { model.historyLimit },
              set: { model.setHistoryLimit($0) }
            )
          ) {
            ForEach(HistoryLimit.allCases) { limit in
              Text(limit.title).tag(limit)
            }
          }
          .pickerStyle(.segmented)
          .labelsHidden()
          .fixedSize()
        }

        SettingsRowDivider()

        SettingsRow(
          title: tr("已保存 \(history.items.count) 张", "Screenshots: \(history.items.count)"),
          subtitle: tr("占用 \(history.sizeText)", "Using \(history.sizeText)")
        ) {
          HStack(spacing: SnapClipDesign.spaceS) {
            Button(tr("打开截图仓库", "Open Library"), action: model.openLibrary)
              .buttonStyle(SettingsSecondaryButtonStyle())
            if !history.items.isEmpty {
              Button(tr("清空…", "Clear…"), action: model.askToClearHistory)
                .buttonStyle(SettingsSecondaryButtonStyle())
                .disabled(model.isEditing)
            }
          }
          .fixedSize()
        }

        SettingsRowDivider()

        SettingsRow(title: tr("保存位置", "Location"), subtitle: location) {
          HStack(spacing: SnapClipDesign.spaceS) {
            if history.folder?.isChosen == true {
              Button(tr("恢复默认", "Use Default"), action: model.useStandardHistoryFolder)
                .buttonStyle(SettingsSecondaryButtonStyle())
            }
            Button(tr("更改…", "Change…"), action: model.chooseHistoryFolder)
              .buttonStyle(SettingsSecondaryButtonStyle())
          }
          .fixedSize()
          .disabled(model.isMovingHistory || model.isEditing)
        }
      }
      .onAppear { history.sync() }

      Text(
        tr(
          "截图是没有加密的图片文件，退出后还在。更换位置时，已有的截图会一起搬过去。调小张数后，下次截图时才会删掉多出的。",
          "Screenshots are image files, not encrypted, and stay after you quit. They move along when you change the location. After you lower the number, extra ones are deleted at the next screenshot."
        )
      )
      .font(SnapClipDesign.caption)
      .foregroundStyle(SnapClipDesign.textSecondary(for: colorScheme))
      .fixedSize(horizontal: false, vertical: true)
      .padding(.horizontal, SnapClipDesign.spaceXS)
    }
  }
}

extension HistorySettings {
  fileprivate var location: String {
    if model.isMovingHistory { return tr("正在搬移截图…", "Moving the screenshots…") }
    let path = history.folder?.path ?? ""
    return history.isLost ? tr("找不到 \(path)", "Not found: \(path)") : path
  }
}

/// Chooses what the toolbar and the bar at the top of the screen show.
struct FeatureSettings: View {
  let hidden: Set<EditorFeature>
  let onChange: (EditorFeature, Bool) -> Void
  let onShowAll: () -> Void
  @Environment(\.colorScheme) private var colorScheme

  var body: some View {
    VStack(alignment: .leading, spacing: 20) {
      SettingsSection(title: tr("标注工具", "Drawing Tools"), systemImage: "pencil.tip") {
        rows(EditorFeature.drawing)
      }
      SettingsSection(title: tr("其他功能", "Other Features"), systemImage: "square.grid.2x2") {
        rows(EditorFeature.others)
      }
      HStack(alignment: .top, spacing: SnapClipDesign.spaceM) {
        Text(
          tr(
            "关闭的功能不会出现在截图工具栏和屏幕顶部的切换条上，对应按键也会停用。选择、撤销、取消和完成始终显示。",
            "Hidden features leave the toolbar and the bar at the top of the screen, and their keys stop working. Select, Undo, Cancel and Done always stay."
          )
        )
        .font(SnapClipDesign.caption)
        .foregroundStyle(SnapClipDesign.textSecondary(for: colorScheme))
        .fixedSize(horizontal: false, vertical: true)
        Spacer(minLength: 0)
        if !hidden.isEmpty {
          Button(tr("全部显示", "Show All"), action: onShowAll)
            .buttonStyle(SettingsSecondaryButtonStyle())
            .fixedSize()
        }
      }
      .padding(.horizontal, SnapClipDesign.spaceXS)
    }
  }

  /// Two columns.
  @ViewBuilder
  private func rows(_ features: [EditorFeature]) -> some View {
    ForEach(Array(stride(from: 0, to: features.count, by: 2)), id: \.self) { index in
      if index > 0 {
        SettingsRowDivider()
      }
      HStack(spacing: 0) {
        cell(features[index])
        if index + 1 < features.count {
          cell(features[index + 1])
        } else {
          Color.clear.frame(maxWidth: .infinity, maxHeight: 1)
        }
      }
    }
  }

  private func cell(_ feature: EditorFeature) -> some View {
    let isVisible = !hidden.contains(feature)
    return HStack(spacing: SnapClipDesign.spaceS) {
      // The whole cell toggles too, so the target is larger than the switch.
      HStack(spacing: SnapClipDesign.spaceS) {
        Image(systemName: feature.symbol)
          .font(.system(size: 13, weight: .medium))
          .frame(width: 20)
        Text(feature.title)
          .font(.system(size: 13))
          .lineLimit(1)
        Spacer(minLength: 0)
      }
      .opacity(isVisible ? 1 : 0.55)
      .contentShape(Rectangle())
      .onTapGesture { onChange(feature, !isVisible) }
      .accessibilityHidden(true)

      Toggle(
        feature.title,
        isOn: Binding(get: { isVisible }, set: { onChange(feature, $0) })
      )
      .labelsHidden()
      .toggleStyle(.switch)
      .controlSize(.small)
    }
    .padding(.horizontal, SnapClipDesign.spaceM)
    .frame(maxWidth: .infinity, minHeight: 38)
  }
}

private struct UpdateSettingsSection: View {
  @ObservedObject var updater: AppUpdater

  @ViewBuilder
  private var updateButton: some View {
    if updater.availableVersion == nil {
      Button(tr("检查更新", "Check for Updates"), action: updater.checkNow)
    } else {
      Button(tr("更新并重启", "Update and Restart"), action: updater.installNow)
    }
  }

  var body: some View {
    SettingsSection(title: tr("更新", "Updates"), systemImage: "arrow.down.circle") {
      ToggleRow(
        title: tr("自动更新", "Automatic Updates"),
        subtitle: tr(
          "定期检查 GitHub 上的新版本，在空闲且没有贴图时自动安装。",
          "Regularly check GitHub for new versions, and install them when SnapClip is idle with no pins open."),
        isOn: Binding(
          get: { updater.automaticUpdatesEnabled },
          set: { updater.setAutomaticUpdates($0) }
        )
      )

      SettingsRowDivider()

      SettingsRow(
        title: tr("当前版本 v\(updater.currentVersion)", "Current Version v\(updater.currentVersion)"),
        subtitle: updater.statusText
      ) {
        HStack(spacing: SnapClipDesign.spaceS) {
          Button(tr("更新内容", "What's New")) { WhatsNewWindow.shared.show(activating: true) }
            .buttonStyle(SettingsLinkButtonStyle())
          updateButton
            .buttonStyle(SettingsSecondaryButtonStyle())
            .disabled(updater.isBusy)
        }
      }
    }
  }
}

// MARK: - Sidebar

private struct SettingsSidebar: View {
  @ObservedObject var model: AppModel
  @Binding var selection: SettingsPane
  @Environment(\.colorScheme) private var colorScheme

  var body: some View {
    VStack(alignment: .leading, spacing: SnapClipDesign.spaceL) {
      HStack(spacing: SnapClipDesign.spaceSM) {
        SnapClipMark(size: 44)

        VStack(alignment: .leading, spacing: SnapClipDesign.spaceXS) {
          Text("SnapClip")
            .font(SnapClipDesign.brandTitle)
          Text(tr("快捷、安静，只保留需要的内容。", "Quick, quiet, and only what you need."))
            .font(SnapClipDesign.caption)
            .foregroundStyle(SnapClipDesign.textSecondary(for: colorScheme))
            .fixedSize(horizontal: false, vertical: true)
        }
      }
      .padding(.horizontal, SnapClipDesign.spaceXS)
      .accessibilityElement(children: .combine)

      VStack(spacing: 2) {
        ForEach(SettingsPane.allCases) { pane in
          SidebarItem(pane: pane, isSelected: selection == pane) {
            selection = pane
          }
        }
      }

      Spacer(minLength: 0)

      SettingsStatusCard(model: model)
    }
    .padding(.horizontal, SnapClipDesign.spaceSM)
    .padding(.top, 20)
    .padding(.bottom, SnapClipDesign.spaceM)
  }
}

private struct SidebarItem: View {
  let pane: SettingsPane
  let isSelected: Bool
  let action: () -> Void

  @State private var isHovered = false

  var body: some View {
    Button(action: action) {
      // The symbols differ in width. A fixed column keeps the titles aligned.
      HStack(spacing: SnapClipDesign.spaceS) {
        Image(systemName: pane.systemImage)
          .frame(width: 22)
          .accessibilityHidden(true)
        Text(pane.title)
      }
      .font(SnapClipDesign.heading)
      .frame(maxWidth: .infinity, alignment: .leading)
    }
    .buttonStyle(SidebarItemButtonStyle(isSelected: isSelected, isHovered: isHovered))
    .onHover { hovering in
      withAnimation(.easeOut(duration: 0.12)) {
        isHovered = hovering
      }
    }
    .accessibilityAddTraits(isSelected ? .isSelected : [])
  }
}

private struct SidebarItemButtonStyle: ButtonStyle {
  @Environment(\.colorScheme) private var colorScheme

  let isSelected: Bool
  let isHovered: Bool

  func makeBody(configuration: Configuration) -> some View {
    configuration.label
      .padding(.horizontal, 10)
      .frame(minHeight: 34)
      .foregroundStyle(
        isSelected ? SnapClipDesign.porcelain : SnapClipDesign.textPrimary(for: colorScheme)
      )
      .background(
        background(isPressed: configuration.isPressed),
        in: RoundedRectangle(cornerRadius: SnapClipDesign.radiusS, style: .continuous)
      )
      .contentShape(RoundedRectangle(cornerRadius: SnapClipDesign.radiusS, style: .continuous))
  }

  private func background(isPressed: Bool) -> Color {
    if isSelected {
      return colorScheme == .dark ? SnapClipDesign.graphiteHighlight : SnapClipDesign.graphite
    }
    if isPressed || isHovered {
      return SnapClipDesign.porcelain(for: colorScheme)
    }
    return .clear
  }
}

private struct SettingsStatusCard: View {
  @ObservedObject var model: AppModel
  @Environment(\.colorScheme) private var colorScheme

  var body: some View {
    VStack(alignment: .leading, spacing: 6) {
      HStack(spacing: 6) {
        if model.statusIsError {
          Image(systemName: "exclamationmark.triangle.fill")
            .font(.system(size: 10, weight: .semibold))
            .foregroundStyle(SnapClipDesign.accentStrong)
        } else {
          Circle()
            .fill(SnapClipDesign.accent)
            .frame(width: 7, height: 7)
        }

        Text(model.statusIsError ? tr("需要处理", "Needs Attention") : tr("运行正常", "Running"))
          .font(SnapClipDesign.metadata)
          .tracking(0.7)
          .foregroundStyle(titleColor)
      }

      Text(model.statusMessage)
        .font(SnapClipDesign.caption)
        .foregroundStyle(SnapClipDesign.textSecondary(for: colorScheme))
        .fixedSize(horizontal: false, vertical: true)
        .textSelection(.enabled)
    }
    .padding(SnapClipDesign.spaceSM)
    .frame(maxWidth: .infinity, alignment: .leading)
    .snapClipSurface()
    .accessibilityElement(children: .combine)
  }

  private var titleColor: Color {
    guard model.statusIsError else {
      return SnapClipDesign.textSecondary(for: colorScheme)
    }
    // Coral Strong is too dark to read on the graphite surface.
    return colorScheme == .dark
      ? SnapClipDesign.textPrimary(for: colorScheme)
      : SnapClipDesign.accentStrong
  }
}

// MARK: - Sections and rows

private struct SettingsSection<Content: View>: View {
  let title: String
  let systemImage: String
  let content: Content

  init(
    title: String,
    systemImage: String,
    @ViewBuilder content: () -> Content
  ) {
    self.title = title
    self.systemImage = systemImage
    self.content = content()
  }

  var body: some View {
    VStack(alignment: .leading, spacing: SnapClipDesign.spaceS) {
      SnapClipSectionLabel(title: title, systemImage: systemImage)
        .padding(.horizontal, SnapClipDesign.spaceXS)

      VStack(spacing: 0) {
        content
      }
      .clipShape(RoundedRectangle(cornerRadius: SnapClipDesign.radiusM, style: .continuous))
      .snapClipSurface()
    }
  }
}

private struct SettingsRowDivider: View {
  @Environment(\.colorScheme) private var colorScheme

  var body: some View {
    Rectangle()
      .fill(colorScheme == .dark ? SnapClipDesign.graphiteHighlight : SnapClipDesign.porcelain)
      .frame(height: 1)
  }
}

private struct RowText: View {
  let title: String
  let subtitle: String
  @Environment(\.colorScheme) private var colorScheme

  var body: some View {
    VStack(alignment: .leading, spacing: 3) {
      Text(title)
        .font(SnapClipDesign.heading)
      Text(subtitle)
        .font(SnapClipDesign.caption)
        .foregroundStyle(SnapClipDesign.textSecondary(for: colorScheme))
        .fixedSize(horizontal: false, vertical: true)
    }
  }
}

private struct SettingsRow<Trailing: View>: View {
  let title: String
  let subtitle: String
  let trailing: Trailing

  init(
    title: String,
    subtitle: String,
    @ViewBuilder trailing: () -> Trailing
  ) {
    self.title = title
    self.subtitle = subtitle
    self.trailing = trailing()
  }

  var body: some View {
    HStack(spacing: SnapClipDesign.spaceM) {
      RowText(title: title, subtitle: subtitle)
      Spacer(minLength: SnapClipDesign.spaceM)
      trailing
    }
    .padding(.horizontal, SnapClipDesign.spaceM)
    .padding(.vertical, 10)
    .frame(minHeight: 60)
  }
}

private struct ShortcutRow: View {
  let title: String
  let subtitle: String
  let shortcut: HotKeyShortcut
  let hasError: Bool
  let onChange: (HotKeyShortcut) -> Void
  let onRecordingChanged: (Bool) -> Void

  var body: some View {
    SettingsRow(title: title, subtitle: subtitle) {
      HotKeyRecorder(
        shortcut: shortcut,
        onChange: onChange,
        onRecordingChanged: onRecordingChanged
      )
      .frame(width: 160, height: 30)
      .overlay {
        if hasError {
          RoundedRectangle(cornerRadius: 6, style: .continuous)
            .stroke(SnapClipDesign.accentStrong, lineWidth: 1.5)
            .allowsHitTesting(false)
        }
      }
      .accessibilityLabel(tr("\(title)快捷键", "\(title) shortcut"))
      .accessibilityValue(shortcut.displayString)
      .accessibilityHint(tr("单击后按下新的快捷键组合", "Click, then press the new shortcut"))
    }
  }
}

private struct ToggleRow: View {
  let title: String
  let subtitle: String
  @Binding var isOn: Bool

  var body: some View {
    HStack(spacing: SnapClipDesign.spaceM) {
      // The whole text area toggles too, so the target is larger than the switch.
      HStack(spacing: SnapClipDesign.spaceM) {
        RowText(title: title, subtitle: subtitle)
        Spacer(minLength: SnapClipDesign.spaceM)
      }
      .contentShape(Rectangle())
      .onTapGesture { isOn.toggle() }
      .accessibilityHidden(true)

      Toggle(title, isOn: $isOn)
        .labelsHidden()
        .toggleStyle(.switch)
        .accessibilityHint(subtitle)
    }
    .padding(.horizontal, SnapClipDesign.spaceM)
    .padding(.vertical, 10)
    .frame(minHeight: 60)
  }
}

private struct InlineErrorRow: View {
  let message: String
  @Environment(\.colorScheme) private var colorScheme

  var body: some View {
    HStack(spacing: SnapClipDesign.spaceS) {
      Image(systemName: "exclamationmark.triangle.fill")
        .foregroundStyle(SnapClipDesign.accentStrong)
      Text(message)
        .font(SnapClipDesign.caption.weight(.semibold))
        .foregroundStyle(
          colorScheme == .dark
            ? SnapClipDesign.textPrimary(for: colorScheme)
            : SnapClipDesign.accentStrong
        )
        .fixedSize(horizontal: false, vertical: true)
      Spacer(minLength: 0)
    }
    .padding(.horizontal, SnapClipDesign.spaceM)
    .padding(.vertical, 10)
    .background(SnapClipDesign.accentSoft(for: colorScheme))
    .accessibilityElement(children: .combine)
  }
}

private struct InlineNoticeRow: View {
  let message: String
  let actionTitle: String
  let action: () -> Void
  @Environment(\.colorScheme) private var colorScheme

  var body: some View {
    HStack(spacing: 10) {
      Image(systemName: "exclamationmark.triangle.fill")
        .foregroundStyle(SnapClipDesign.accent)
        .accessibilityHidden(true)
      Text(message)
        .font(SnapClipDesign.caption)
        .fixedSize(horizontal: false, vertical: true)
      Spacer(minLength: SnapClipDesign.spaceS)
      Button(actionTitle, action: action)
        .buttonStyle(SettingsLinkButtonStyle())
    }
    .padding(.horizontal, SnapClipDesign.spaceM)
    .padding(.vertical, SnapClipDesign.spaceS)
    .background(SnapClipDesign.accentSoft(for: colorScheme))
  }
}

private struct SettingsCallout<Actions: View>: View {
  let systemImage: String
  let title: String
  let message: String
  let actions: Actions
  @Environment(\.colorScheme) private var colorScheme

  init(
    systemImage: String,
    title: String,
    message: String,
    @ViewBuilder actions: () -> Actions
  ) {
    self.systemImage = systemImage
    self.title = title
    self.message = message
    self.actions = actions()
  }

  var body: some View {
    HStack(alignment: .top, spacing: SnapClipDesign.spaceSM) {
      Image(systemName: systemImage)
        .font(.system(size: 17, weight: .semibold))
        .foregroundStyle(SnapClipDesign.accent)
        .accessibilityHidden(true)

      VStack(alignment: .leading, spacing: 10) {
        VStack(alignment: .leading, spacing: 3) {
          Text(title)
            .font(SnapClipDesign.heading)
          Text(message)
            .font(SnapClipDesign.body)
            .fixedSize(horizontal: false, vertical: true)
        }
        .accessibilityElement(children: .combine)

        actions
      }

      Spacer(minLength: 0)
    }
    .padding(SnapClipDesign.spaceM)
    .background(
      SnapClipDesign.accentSoft(for: colorScheme),
      in: RoundedRectangle(cornerRadius: SnapClipDesign.radiusM, style: .continuous)
    )
  }
}

// MARK: - Buttons

private struct SettingsPrimaryButtonStyle: ButtonStyle {
  @Environment(\.colorScheme) private var colorScheme

  func makeBody(configuration: Configuration) -> some View {
    let isDark = colorScheme == .dark
    return configuration.label
      .font(.system(size: 12, weight: .semibold))
      .foregroundStyle(isDark ? SnapClipDesign.graphiteStrong : SnapClipDesign.porcelain)
      .padding(.horizontal, SnapClipDesign.spaceSM)
      .frame(minHeight: 28)
      .background(
        background(isPressed: configuration.isPressed, isDark: isDark),
        in: RoundedRectangle(cornerRadius: SnapClipDesign.radiusS, style: .continuous)
      )
  }

  private func background(isPressed: Bool, isDark: Bool) -> Color {
    if isDark {
      return isPressed ? SnapClipDesign.porcelainShadow : SnapClipDesign.porcelain
    }
    return isPressed ? SnapClipDesign.graphite : SnapClipDesign.graphiteStrong
  }
}

struct SettingsSecondaryButtonStyle: ButtonStyle {
  @Environment(\.colorScheme) private var colorScheme

  func makeBody(configuration: Configuration) -> some View {
    configuration.label
      .font(.system(size: 12, weight: .semibold))
      .foregroundStyle(SnapClipDesign.textPrimary(for: colorScheme))
      .padding(.horizontal, SnapClipDesign.spaceSM)
      .frame(minHeight: 28)
      .background(
        configuration.isPressed
          ? SnapClipDesign.accentSoft(for: colorScheme)
          : SnapClipDesign.porcelain(for: colorScheme),
        in: RoundedRectangle(cornerRadius: SnapClipDesign.radiusS, style: .continuous)
      )
      .overlay {
        RoundedRectangle(cornerRadius: SnapClipDesign.radiusS, style: .continuous)
          .stroke(SnapClipDesign.materialEdge(for: colorScheme), lineWidth: 1)
      }
  }
}

private struct SettingsLinkButtonStyle: ButtonStyle {
  @Environment(\.colorScheme) private var colorScheme

  func makeBody(configuration: Configuration) -> some View {
    configuration.label
      .font(.system(size: 12, weight: .semibold))
      // Coral Strong passes contrast on the soft coral fill in light mode only.
      .foregroundStyle(
        colorScheme == .dark ? SnapClipDesign.porcelain : SnapClipDesign.accentStrong
      )
      .padding(.horizontal, 6)
      .frame(minHeight: 28)
      .contentShape(Rectangle())
      .opacity(configuration.isPressed ? 0.7 : 1)
  }
}
