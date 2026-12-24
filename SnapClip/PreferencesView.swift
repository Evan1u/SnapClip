import SwiftUI

enum SettingsPane: String, CaseIterable, Identifiable {
  case shortcuts
  case general
  case privacy

  var id: Self { self }

  var title: String {
    switch self {
    case .shortcuts: "快捷键"
    case .general: "通用"
    case .privacy: "隐私与权限"
    }
  }

  var systemImage: String {
    switch self {
    case .shortcuts: "keyboard"
    case .general: "switch.2"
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
    .onAppear {
      model.refreshLoginItemStatus()
    }
  }

  @ViewBuilder
  private var paneContent: some View {
    switch selectedPane {
    case .shortcuts:
      shortcutsPane
    case .general:
      generalPane
    case .privacy:
      privacyPane
    }
  }

  // MARK: - Shortcuts

  @ViewBuilder
  private var shortcutsPane: some View {
    SettingsSection(title: "截图快捷键", systemImage: "keyboard") {
      ShortcutRow(
        title: "选区或窗口",
        subtitle: "进入选区模式，按空格可切换到窗口截图。",
        shortcut: model.interactiveShortcut,
        hasError: model.shortcutError?.action == .interactiveCapture,
        onChange: { model.updateShortcut($0, for: .interactiveCapture) },
        onRecordingChanged: model.setHotKeyRecording
      )

      SettingsRowDivider()

      ShortcutRow(
        title: "主显示器全屏",
        subtitle: "截取当前主显示器并直接复制。",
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
        "单击快捷键框后按下新组合，按 Esc 取消。组合中必须包含修饰键。",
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
        title: "需要辅助功能权限",
        message: "使用 ⇧⌘3 / ⇧⌘4 时，SnapClip 需要接管按键并阻止系统重复截图。"
      ) {
        HStack(spacing: SnapClipDesign.spaceS) {
          Button("请求权限", action: model.requestHotKeyPermission)
            .buttonStyle(SettingsPrimaryButtonStyle())
          Button("打开系统设置", action: model.openAccessibilitySettings)
            .buttonStyle(SettingsSecondaryButtonStyle())
          Button("重新检测", action: model.retryHotKeys)
            .buttonStyle(SettingsLinkButtonStyle())
        }
      }
    }
  }

  // MARK: - General

  @ViewBuilder
  private var generalPane: some View {
    SettingsSection(title: "行为", systemImage: "switch.2") {
      ToggleRow(
        title: "播放截图音效",
        subtitle: "每次截图成功后播放系统截图音效。",
        isOn: Binding(
          get: { model.soundEnabled },
          set: { model.setSoundEnabled($0) }
        )
      )

      SettingsRowDivider()

      ToggleRow(
        title: "登录时启动",
        subtitle: "登录这台 Mac 后自动在菜单栏运行 SnapClip。",
        isOn: Binding(
          get: { model.launchAtLoginEnabled },
          set: { model.setLaunchAtLogin($0) }
        )
      )

      if model.loginItemRequiresApproval {
        SettingsRowDivider()
        InlineNoticeRow(
          message: "系统需要你批准 SnapClip 登录项，批准后才会自动启动。",
          actionTitle: "打开登录项设置",
          action: model.openLoginItemSettings
        )
      }
    }

    UpdateSettingsSection(updater: model.updater)

    SettingsSection(title: "默认设置", systemImage: "arrow.counterclockwise") {
      SettingsRow(
        title: "恢复快捷键与音效",
        subtitle: "不会修改登录启动状态或清空截图历史。"
      ) {
        Button {
          model.restoreDefaults()
        } label: {
          Label("恢复默认", systemImage: "arrow.counterclockwise")
        }
        .buttonStyle(SettingsSecondaryButtonStyle())
      }
    }
  }

  // MARK: - Privacy

  @ViewBuilder
  private var privacyPane: some View {
    VStack(alignment: .leading, spacing: SnapClipDesign.spaceS) {
      SnapClipSectionLabel(title: "本机处理", systemImage: "lock")
        .padding(.horizontal, SnapClipDesign.spaceXS)

      SettingsCallout(
        systemImage: "checkmark.shield.fill",
        title: "仅在本机，且仅限当前会话",
        message: "截图历史和 OCR 不离开这台 Mac；SnapClip 只在检查和下载更新时访问 GitHub，退出后自动清空历史。"
      ) {
        EmptyView()
      }
    }

    SettingsSection(title: "系统权限", systemImage: "hand.raised") {
      SettingsRow(
        title: "屏幕录制",
        subtitle: "截图需要此权限，可随时在系统设置中撤销。"
      ) {
        Button("打开系统设置", action: model.openScreenCaptureSettings)
          .buttonStyle(SettingsSecondaryButtonStyle())
      }

      SettingsRowDivider()

      SettingsRow(
        title: "辅助功能",
        subtitle: "使用 ⇧⌘3 / ⇧⌘4 时用于接管系统截图按键。"
      ) {
        Button("打开系统设置", action: model.openAccessibilitySettings)
          .buttonStyle(SettingsSecondaryButtonStyle())
      }
    }
  }
}

private struct UpdateSettingsSection: View {
  @ObservedObject var updater: AppUpdater

  @ViewBuilder
  private var updateButton: some View {
    if updater.availableVersion == nil {
      Button("检查更新", action: updater.checkNow)
    } else {
      Button("更新并重启", action: updater.installNow)
    }
  }

  var body: some View {
    SettingsSection(title: "更新", systemImage: "arrow.down.circle") {
      ToggleRow(
        title: "自动更新",
        subtitle: "定期检查 GitHub 上的新版本，在没有截图记录和贴图且空闲时自动安装。",
        isOn: Binding(
          get: { updater.automaticUpdatesEnabled },
          set: { updater.setAutomaticUpdates($0) }
        )
      )

      SettingsRowDivider()

      SettingsRow(
        title: "当前版本 v\(updater.currentVersion)",
        subtitle: updater.statusText
      ) {
        updateButton
          .buttonStyle(SettingsSecondaryButtonStyle())
          .disabled(updater.isBusy)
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
          Text("快捷、安静，只保留需要的内容。")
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
      Label(pane.title, systemImage: pane.systemImage)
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

        Text(model.statusIsError ? "需要处理" : "运行正常")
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
      .accessibilityLabel("\(title)快捷键")
      .accessibilityValue(shortcut.displayString)
      .accessibilityHint("单击后按下新的快捷键组合")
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

private struct SettingsSecondaryButtonStyle: ButtonStyle {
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
