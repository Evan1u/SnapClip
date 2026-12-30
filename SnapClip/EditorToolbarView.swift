import SwiftUI

extension EditorTool: Identifiable {
  public var id: String {
    String(describing: self)
  }
}

struct EditorToolbarModel {
  var tool: EditorTool
  var canUndo: Bool
  var isFrozen: Bool
  var isSaving: Bool
  var hasCropDraft: Bool
  var showsLongCapture = false
  var canLongCapture = false
  var strokeWidth: CGFloat = 4
  var strokeColor: RGBAColor = .coral
  var mosaicWidth: CGFloat = 24
  var mosaicMode: MosaicMode = .blackout
  var textFontDesign: EditorFontDesign = .system
  var textFontSize: CGFloat = 18
  var textRotation: Double = 0
  var textColor: RGBAColor = .coral
  var isOCRWorking = false
  var isQRCodeWorking = false
  var selectionIsText = false
  var highlightShape: HighlightShape = .roundedRectangle
  var highlightOpacity = 0.75
  var selectionIsHighlight = false
  var hiddenFeatures: Set<EditorFeature> = []

  func shows(_ feature: EditorFeature?) -> Bool {
    feature.map { !hiddenFeatures.contains($0) } ?? true
  }

  /// Otherwise its divider would stand next to the following one.
  var showsRecognitionGroup: Bool {
    shows(.ocr) || shows(.translate) || shows(.qrCode) || shows(.pin) || (showsLongCapture && shows(.longCapture))
  }
}

enum EditorStyleMenuAction: Equatable {
  case strokeWidth(CGFloat)
  case strokeColor(RGBAColor)
  case mosaicWidth(CGFloat)
  case mosaicMode(MosaicMode)
  case highlightShape(HighlightShape)
  case highlightOpacity(Double)
  case endHighlightOpacityChange
  case textFont(EditorFontDesign)
  case textFontSize(CGFloat)
  case textRotation(Double)
  case textColor(RGBAColor)
  case copyAllOCRText
  /// Without a direction, the text decides.
  case translate(TranslationDirection?)
  case finishTranslation(UUID, [String])
  case failTranslation(UUID, String)
  case copyTranslation
  case copyTable
  case copyTableAsMarkdown
  case previewStrokeColor(RGBAColor)
  case previewTextColor(RGBAColor)
  case cancelColorTransaction(RGBAColor, isText: Bool)
}

@MainActor
final class EditorToolbarViewModel: ObservableObject {
  @Published var model: EditorToolbarModel
  @Published var styleMenuPresentedTool: EditorTool?
  @Published var tableSearch: TableSearchState = .none
  @Published var translation: TranslationState = .none

  init(model: EditorToolbarModel) {
    self.model = model
  }
}

struct EditorToolbarView: View {
  @Environment(\.colorScheme) private var colorScheme
  @ObservedObject var viewModel: EditorToolbarViewModel

  let onSelectTool: (EditorTool) -> Void
  let onUndo: () -> Void
  let onLongCapture: () -> Void
  let onPin: () -> Void
  let onSaveToDesktop: () -> Void
  let onCancel: () -> Void
  let onConfirm: () -> Void
  let onStyleAction: (EditorStyleMenuAction) -> Void
  let onPresentColorPanel: (
    RGBAColor,
    @escaping (RGBAColor) -> Void,
    @escaping (RGBAColor) -> Void,
    @escaping () -> Void
  ) -> Void

  var body: some View {
    HStack(spacing: 2) {
      // Drawing on the image.
      toolButton(.selection, title: tr("选择", "Select"), symbol: "cursorarrow")
      toolButton(.rectangle, title: tr("矩形", "Rectangle"), symbol: "rectangle")
      toolButton(.ellipse, title: tr("椭圆", "Ellipse"), symbol: "circle")
      toolButton(.line, title: tr("直线", "Line"), symbol: "line.diagonal")
      toolButton(.arrow, title: tr("箭头", "Arrow"), symbol: "arrow.up.right")
      toolButton(
        .step,
        title: tr(
          "序号（N），拖动带箭头，双击改数字",
          "Number (N). Drag for an arrow, double-click to change"),
        symbol: "1.circle")
      toolButton(.brush, title: tr("画笔", "Brush"), symbol: "scribble")
      toolButton(.text, title: tr("文字", "Text"), symbol: "t.square")
      toolButton(.mosaic, title: tr("马赛克", "Mosaic"), symbol: "square.grid.3x3")
      toolButton(.highlight, title: tr("高亮选框", "Spotlight"), symbol: "rectangle.inset.filled")
      toolButton(.crop, title: tr("裁剪", "Crop"), symbol: "crop")

      if viewModel.model.showsRecognitionGroup {
        divider
      }

      // Doing something else with it.
      toolButton(.ocr, title: "OCR", symbol: "text.viewfinder")
      toolButton(.translate, title: tr("翻译", "Translate"), symbol: "character.bubble")
      toolButton(.qrCode, title: tr("二维码识别", "Scan QR Code"), symbol: "qrcode.viewfinder")
      if viewModel.model.showsLongCapture, viewModel.model.shows(.longCapture) {
        actionButton(
          viewModel.model.canLongCapture
            ? tr("长截图（L）", "Long Screenshot (L)")
            : tr(
            "已有标注，不能截长图",
            "A long screenshot has to start before you annotate"),
          symbol: "arrow.up.and.down.square",
          disabled: isBusy || !viewModel.model.canLongCapture,
          action: onLongCapture
        )
      }
      if viewModel.model.shows(.pin) {
        actionButton(tr("贴图（P）", "Pin (P)"), symbol: "pin", disabled: isBusy, action: onPin)
      }

      divider

      // Finishing.
      actionButton(
        tr("撤销", "Undo"),
        symbol: "arrow.uturn.backward",
        disabled: !viewModel.model.canUndo || viewModel.model.isFrozen,
        action: onUndo
      )
      if viewModel.model.shows(.save) {
        actionButton(
          tr("保存到桌面", "Save to Desktop"),
          symbol: "square.and.arrow.down",
          disabled: isBusy,
          action: onSaveToDesktop
        )
      }
      actionButton(
        tr("取消", "Cancel"), symbol: "xmark", disabled: viewModel.model.isFrozen, action: onCancel)
      actionButton(
        tr("确认", "Done"),
        symbol: "checkmark",
        isPrimary: true,
        disabled: viewModel.model.isFrozen,
        action: onConfirm
      )
    }
    .padding(.horizontal, 10)
    .padding(.vertical, 8)
    .background(toolbarSurface)
    .overlay {
      RoundedRectangle(cornerRadius: 12, style: .continuous)
        .strokeBorder(dividerColor.opacity(0.5), lineWidth: 1)
    }
    .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
    .popover(item: $viewModel.styleMenuPresentedTool, arrowEdge: .bottom) { tool in
      EditorToolStylePanel(
        model: viewModel.model,
        tool: tool,
        tableSearch: viewModel.tableSearch,
        translation: viewModel.translation,
        onAction: onStyleAction,
        onDismiss: {
          viewModel.styleMenuPresentedTool = nil
        },
        onPalette: {
          let initial = tool == .text
            ? viewModel.model.textColor
            : viewModel.model.strokeColor
          onPresentColorPanel(
            initial,
            { color in
              switch tool {
              case .text:
                onStyleAction(.previewTextColor(color))
              default:
                onStyleAction(.previewStrokeColor(color))
              }
            },
            { color in
              switch tool {
              case .text:
                onStyleAction(.textColor(color))
              default:
                onStyleAction(.strokeColor(color))
              }
            },
            {
              onStyleAction(
                .cancelColorTransaction(
                  initial,
                  isText: tool == .text
                )
              )
            }
          )
        }
      )
    }
  }

  @ViewBuilder
  private func toolButton(
    _ tool: EditorTool,
    title: String,
    symbol: String
  ) -> some View {
    if viewModel.model.shows(tool.feature) {
      visibleToolButton(tool, title: title, symbol: symbol)
    }
  }

  private func visibleToolButton(
    _ tool: EditorTool,
    title: String,
    symbol: String
  ) -> some View {
    let isSelected = viewModel.model.tool == tool
    return Button {
      onSelectTool(tool)
    } label: {
      VStack(spacing: 2) {
        if tool == .qrCode, viewModel.model.isQRCodeWorking {
          ProgressView()
            .controlSize(.small)
            .frame(width: 32, height: 28)
        } else {
          icon(symbol)
        }
        if tool == .crop, viewModel.model.hasCropDraft {
          Circle()
            .fill(accent)
            .frame(width: 5, height: 5)
        }
      }
      .frame(width: 38, height: 40)
      .background {
        RoundedRectangle(cornerRadius: 8, style: .continuous)
          .fill(isSelected ? accent.opacity(0.22) : Color.clear)
      }
      .foregroundStyle(isSelected ? accent : primaryText)
    }
    .buttonStyle(.plain)
    .disabled(
      viewModel.model.isFrozen
        || ((tool == .ocr || tool == .qrCode)
          && (viewModel.model.isOCRWorking || viewModel.model.isQRCodeWorking))
    )
    .help(title)
    .accessibilityLabel(title)
    .accessibilityAddTraits(isSelected ? .isSelected : [])
  }

  private func actionButton(
    _ title: String,
    symbol: String,
    isPrimary: Bool = false,
    disabled: Bool,
    action: @escaping () -> Void
  ) -> some View {
    Button(action: action) {
      icon(symbol)
        .frame(width: 38, height: 40)
        .background {
          if isPrimary {
            RoundedRectangle(cornerRadius: 8, style: .continuous)
              .fill(accent.opacity(disabled ? 0.4 : 1))
          }
        }
        .foregroundStyle(
          isPrimary ? Color.white : disabled ? Color.secondary.opacity(0.5) : primaryText
        )
    }
    .buttonStyle(.plain)
    .disabled(disabled)
    .help(title)
    .accessibilityLabel(title)
  }

  /// Every toolbar symbol shares one size and stroke weight.
  private func icon(_ symbol: String) -> some View {
    Image(systemName: symbol)
      .font(.system(size: 15, weight: .medium))
      .frame(width: 32, height: 28)
      .contentShape(Rectangle())
  }

  private var isBusy: Bool {
    viewModel.model.isFrozen || viewModel.model.isSaving
  }

  private var divider: some View {
    Rectangle()
      .fill(dividerColor)
      .frame(width: 1, height: 24)
      .padding(.horizontal, 3)
  }

  private var toolbarSurface: Color {
    colorScheme == .dark
      ? Color(nsColor: .windowBackgroundColor).opacity(0.96)
      : Color.white.opacity(0.96)
  }

  private var dividerColor: Color {
    colorScheme == .dark ? Color.white.opacity(0.14) : Color.black.opacity(0.1)
  }

  private var primaryText: Color {
    colorScheme == .dark ? Color.white : Color.black.opacity(0.85)
  }

  private var accent: Color {
    Color(red: 0xE9 / 255.0, green: 0x65 / 255.0, blue: 0x48 / 255.0)
  }
}

struct EditorToolStylePanel: View {
  let model: EditorToolbarModel
  let tool: EditorTool
  var tableSearch: TableSearchState = .none
  var translation: TranslationState = .none
  let onAction: (EditorStyleMenuAction) -> Void
  let onDismiss: () -> Void
  let onPalette: () -> Void
  @State private var hasSelectedWidth = false
  @State private var hasSelectedColor = false

  var body: some View {
    Group {
      switch tool {
      case .rectangle, .ellipse, .line, .arrow, .step, .brush:
        shapeMenu
      case .text:
        textMenu
      case .mosaic:
        mosaicMenu
      case .highlight:
        highlightMenu
      case .ocr:
        ocrMenu
      case .translate:
        translationMenu
      case .qrCode:
        EmptyView()
      case .selection:
        if model.selectionIsText {
          textMenu
        } else if model.selectionIsHighlight {
          highlightMenu
        } else {
          shapeMenu
        }
      default:
        EmptyView()
      }
    }
    .padding(12)
    .frame(width: panelWidth)
  }

  private var panelWidth: CGFloat {
    if tool == .ocr, case .found = tableSearch { return 500 }
    if tool == .translate || tool == .ocr && translation != .none { return 400 }
    return 320
  }

  private var shapeMenu: some View {
    HStack(spacing: 8) {
      HStack(spacing: 6) {
        ForEach([CGFloat(2), 4, 8], id: \.self) { width in
          Button {
            hasSelectedWidth = true
            onAction(.strokeWidth(width))
            if hasSelectedWidth && hasSelectedColor {
              onDismiss()
            }
          } label: {
            Circle()
              .fill(model.strokeColor.color)
              .frame(
                width: width == 2 ? 8 : width == 4 ? 11 : 14,
                height: width == 2 ? 8 : width == 4 ? 11 : 14
              )
              .frame(maxWidth: .infinity)
          }
          .buttonStyle(.plain)
        }
      }
      Rectangle()
        .fill(Color.black.opacity(0.12))
        .frame(width: 1, height: 34)
      colorRow(selected: model.strokeColor) { color in
        hasSelectedColor = true
        onAction(.strokeColor(color))
        if hasSelectedWidth && hasSelectedColor {
          onDismiss()
        }
      } onPalette: {
        onPalette()
      }
    }
  }

  private var mosaicMenu: some View {
    HStack(spacing: 8) {
      HStack(spacing: 2) {
        mosaicModeButton(.blackout, title: tr("涂黑", "Blackout"))
        mosaicModeButton(.pixelate, title: tr("像素化", "Pixelate"))
      }
      .padding(2)
      .background(Color.black.opacity(0.05), in: RoundedRectangle(cornerRadius: 7))

      ForEach([CGFloat(12), 24, 40], id: \.self) { width in
        Button {
          onAction(.mosaicWidth(width))
          onDismiss()
        } label: {
          // Swatch is drawn at the brush's real on-screen size and shape.
          mosaicSwatch(width: width)
            .frame(width: 44, height: 44)
            .background(
              RoundedRectangle(cornerRadius: 6)
                .fill(
                  width == model.mosaicWidth
                    ? Color.accentColor.opacity(0.18)
                    : Color.clear
                )
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help("\(Int(width)) pt")
      }
    }
  }

  @ViewBuilder
  private func mosaicSwatch(width: CGFloat) -> some View {
    switch model.mosaicMode {
    case .blackout:
      Rectangle()
        .fill(Color.black)
        .overlay { Rectangle().strokeBorder(Color.primary.opacity(0.25), lineWidth: 1) }
        .frame(width: width, height: width)
    case .pixelate:
      Circle()
        .fill(Color.black.opacity(0.75))
        .overlay { Circle().strokeBorder(Color.primary.opacity(0.25), lineWidth: 1) }
        .frame(width: width, height: width)
    }
  }

  private func mosaicModeButton(_ mode: MosaicMode, title: String) -> some View {
    Button {
      onAction(.mosaicMode(mode))
    } label: {
      Text(title)
        .font(.system(size: 12, weight: mode == model.mosaicMode ? .semibold : .regular))
        .frame(height: 24)
        .padding(.horizontal, 8)
        .background(
          RoundedRectangle(cornerRadius: 5)
            .fill(mode == model.mosaicMode ? Color.accentColor.opacity(0.18) : Color.clear)
        )
        .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
  }

  private var highlightMenu: some View {
    VStack(spacing: 10) {
      HStack(spacing: 2) {
        highlightShapeButton(.rectangle, title: tr("矩形", "Rectangle"), shape: Rectangle())
        highlightShapeButton(
          .roundedRectangle, title: tr("圆角矩形", "Rounded"), shape: RoundedRectangle(cornerRadius: 4))
        highlightShapeButton(.ellipse, title: tr("圆形", "Ellipse"), shape: Ellipse())
      }
      .padding(2)
      .background(Color.primary.opacity(0.05), in: RoundedRectangle(cornerRadius: 7))

      HStack(spacing: 8) {
        Text(tr("遮罩浓度", "Dimming"))
        Slider(
          value: Binding(
            get: { model.highlightOpacity },
            set: { onAction(.highlightOpacity($0)) }
          ),
          in: HighlightStyle.opacityRange
        ) { isEditing in
          if !isEditing {
            onAction(.endHighlightOpacityChange)
          }
        }
        .accessibilityLabel(tr("遮罩浓度", "Dimming"))
        Text("\(Int((model.highlightOpacity * 100).rounded()))%")
          .monospacedDigit()
          .frame(width: 36, alignment: .trailing)
      }
      .font(.system(size: 12))
    }
  }

  private func highlightShapeButton(
    _ value: HighlightShape,
    title: String,
    shape: some InsettableShape
  ) -> some View {
    let isSelected = value == model.highlightShape
    return Button {
      onAction(.highlightShape(value))
    } label: {
      HStack(spacing: 6) {
        shape
          .strokeBorder(Color.primary, lineWidth: 1.5)
          .frame(width: 18, height: 13)
        Text(title)
          .font(.system(size: 12, weight: isSelected ? .semibold : .regular))
      }
      .frame(maxWidth: .infinity)
      .frame(height: 26)
      .background {
        if isSelected {
          RoundedRectangle(cornerRadius: 5).fill(Color.accentColor.opacity(0.18))
        }
      }
      .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .accessibilityAddTraits(isSelected ? .isSelected : [])
  }

  @ViewBuilder
  private var translationMenu: some View {
    if translation == .none {
      // The picture has changed since.
      Button {
        onAction(.translate(nil))
      } label: {
        Text(tr("翻译", "Translate")).frame(maxWidth: .infinity)
      }
    } else {
      TranslationSection(state: translation, width: panelWidth - 24, onAction: onAction)
    }
  }

  private var ocrMenu: some View {
    VStack(spacing: 10) {
      HStack {
        Button {
          onAction(.copyAllOCRText)
        } label: {
          Label(tr("复制全部文字", "Copy All Text"), systemImage: "doc.on.doc")
            .frame(maxWidth: .infinity)
        }
        .disabled(model.isOCRWorking)
        if model.shows(.translate) {
          Button {
            onAction(.translate(nil))
          } label: {
            Label(tr("翻译", "Translate"), systemImage: "character.bubble")
              .frame(maxWidth: .infinity)
          }
          .disabled(translation.isBusy)
        }
      }
      if model.isOCRWorking {
        ProgressView()
          .controlSize(.small)
      }
      if translation != .none {
        Divider()
        TranslationSection(state: translation, width: panelWidth - 24, onAction: onAction)
      }
      switch tableSearch {
      case .none:
        EmptyView()
      case .searching:
        Text(tr("正在查找表格…", "Looking for a table…"))
          .font(.system(size: 12))
          .foregroundStyle(.secondary)
      case .found(let table):
        Divider()
        TablePreview(
          table: table,
          onCopyTable: { onAction(.copyTable) },
          onCopyMarkdown: { onAction(.copyTableAsMarkdown) }
        )
      }
    }
  }

  private var textMenu: some View {
    HStack(spacing: 8) {
      Menu {
        ForEach(EditorFontDesign.allCases, id: \.self) { design in
          Button {
            onAction(.textFont(design))
          } label: {
            if design == model.textFontDesign {
              Label(design.shortName, systemImage: "checkmark")
            } else {
              Text(design.shortName)
            }
          }
        }
      } label: {
        Text("T")
          .font(.system(size: 15, weight: .bold))
          .frame(width: 34, height: 28)
          .background(Color.black.opacity(0.05), in: RoundedRectangle(cornerRadius: 6))
      }
      .menuStyle(.borderlessButton)
      .fixedSize()

      Menu {
        ForEach([10, 12, 14, 16, 18, 24, 32, 48, 64, 72, 96], id: \.self) { size in
          Button {
            onAction(.textFontSize(CGFloat(size)))
          } label: {
            if size == Int(model.textFontSize) {
              Label("\(size) pt", systemImage: "checkmark")
            } else {
              Text("\(size) pt")
            }
          }
        }
      } label: {
        Text("\(Int(model.textFontSize))")
          .font(.system(size: 14))
          .frame(width: 38, height: 28)
          .background(Color.black.opacity(0.05), in: RoundedRectangle(cornerRadius: 6))
      }
      .menuStyle(.borderlessButton)
      .fixedSize()

      colorRow(selected: model.textColor) { color in
        onAction(.textColor(color))
      } onPalette: {
        onPalette()
      }
    }
  }

  private func colorRow(
    selected: RGBAColor,
    action: @escaping (RGBAColor) -> Void,
    onPalette: @escaping () -> Void
  ) -> some View {
    HStack(spacing: 6) {
      ForEach([RGBAColor.coral, .red, .green, .blue, .white, .graphite], id: \.self) { color in
        Button {
          action(color)
        } label: {
          Circle()
            .strokeBorder(Color.black.opacity(0.2), lineWidth: 1)
            .background(Circle().fill(color.color))
            .frame(width: 22, height: 22)
            .overlay {
              if color == selected {
                Image(systemName: "checkmark")
                  .font(.system(size: 9, weight: .bold))
                  .foregroundStyle(color.isDark ? Color.white : Color.black)
              }
            }
        }
        .buttonStyle(.plain)
      }
      Button {
        onPalette()
      } label: {
        Image(systemName: "paintpalette")
          .font(.system(size: 15))
          .frame(width: 22, height: 22)
          .overlay {
            Circle()
              .strokeBorder(Color.black.opacity(0.2), lineWidth: 1)
          }
      }
      .buttonStyle(.plain)
    }
  }
}

private extension EditorFontDesign {
  var shortName: String {
    switch self {
    case .system:
      return tr("黑体", "Sans")
    case .serif:
      return tr("衬线", "Serif")
    case .rounded:
      return tr("圆体", "Rounded")
    case .monospaced:
      return tr("等宽", "Mono")
    }
  }
}

private extension RGBAColor {
  var color: Color {
    Color(red: red, green: green, blue: blue, opacity: alpha)
  }

  var isDark: Bool {
    let luminance = 0.299 * red + 0.587 * green + 0.114 * blue
    return luminance < 0.5
  }
}

extension EditorToolbarView {
  init(core: EditorSessionCore) {
    self.init(
      viewModel: core.toolbarModel,
      onSelectTool: { [weak core] in core?.handleToolSelection($0) },
      onUndo: { [weak core] in core?.canvas.undo() },
      onLongCapture: { [weak core] in core?.startLongCapture() },
      onPin: { [weak core] in core?.pin() },
      onSaveToDesktop: { [weak core] in core?.saveToDesktop() },
      onCancel: { [weak core] in core?.cancelSession() },
      onConfirm: { [weak core] in core?.confirm() },
      onStyleAction: { [weak core] in core?.handleStyleAction($0) },
      onPresentColorPanel: { [weak core] initialColor, preview, completion, cancel in
        core?.presentColorPanel(
          initialColor: initialColor,
          onColor: completion,
          onPreview: preview,
          onCancel: cancel
        )
      }
    )
  }
}
