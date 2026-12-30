import Foundation
import os

/// The functions that can be hidden from the toolbar and from the bar at the
/// top of the screen. Selecting, undoing, cancelling and finishing always stay.
/// The raw values are stored, so they must not change. New cases are visible to
/// everyone at first.
enum EditorFeature: String, CaseIterable, Identifiable, Sendable {
  case rectangle
  case ellipse
  case line
  case arrow
  case step
  case brush
  case text
  case mosaic
  case highlight
  case crop
  case ocr
  case translate
  case qrCode
  case longCapture
  case pin
  case recording
  case save

  static let preferenceKey = "hiddenFeatures"

  /// As listed in the settings: drawing on the picture, and everything else.
  static let drawing: [EditorFeature] = [
    .rectangle, .ellipse, .line, .arrow, .step, .brush, .text, .mosaic, .highlight, .crop,
  ]
  static let others: [EditorFeature] = [
    .ocr, .translate, .qrCode, .longCapture, .pin, .recording, .save,
  ]

  var id: Self { self }

  var title: String {
    switch self {
    case .rectangle: tr("矩形", "Rectangle")
    case .ellipse: tr("椭圆", "Ellipse")
    case .line: tr("直线", "Line")
    case .arrow: tr("箭头", "Arrow")
    case .step: tr("序号", "Number")
    case .brush: tr("画笔", "Brush")
    case .text: tr("文字", "Text")
    case .mosaic: tr("马赛克", "Mosaic")
    case .highlight: tr("高亮选框", "Spotlight")
    case .crop: tr("裁剪", "Crop")
    case .ocr: tr("文字识别", "Text Recognition")
    case .translate: tr("翻译", "Translate")
    case .qrCode: tr("二维码识别", "Scan QR Code")
    case .longCapture: tr("长截图", "Long Screenshot")
    case .pin: tr("贴图", "Pin")
    case .recording: tr("录屏", "Record")
    case .save: tr("保存到桌面", "Save to Desktop")
    }
  }

  /// The same symbols as in the toolbar.
  var symbol: String {
    switch self {
    case .rectangle: "rectangle"
    case .ellipse: "circle"
    case .line: "line.diagonal"
    case .arrow: "arrow.up.right"
    case .step: "1.circle"
    case .brush: "scribble"
    case .text: "t.square"
    case .mosaic: "square.grid.3x3"
    case .highlight: "rectangle.inset.filled"
    case .crop: "crop"
    case .ocr: "text.viewfinder"
    case .translate: "character.bubble"
    case .qrCode: "qrcode.viewfinder"
    case .longCapture: "arrow.up.and.down.square"
    case .pin: "pin"
    case .recording: "video"
    case .save: "square.and.arrow.down"
    }
  }

  private static let selection = OSAllocatedUnfairLock(initialState: stored(in: .standard))

  /// What the user has turned off.
  static var hidden: Set<EditorFeature> {
    get { selection.withLock { $0 } }
    set { selection.withLock { $0 = newValue } }
  }

  var isVisible: Bool { !Self.hidden.contains(self) }

  static func stored(in userDefaults: UserDefaults) -> Set<EditorFeature> {
    Set((userDefaults.stringArray(forKey: preferenceKey) ?? []).compactMap(EditorFeature.init))
  }

  static func store(_ hidden: Set<EditorFeature>, in userDefaults: UserDefaults) {
    userDefaults.set(hidden.map(\.rawValue).sorted(), forKey: preferenceKey)
  }
}

extension EditorTool {
  /// Nothing for the tool that is always there.
  var feature: EditorFeature? {
    switch self {
    case .selection: nil
    case .rectangle: .rectangle
    case .ellipse: .ellipse
    case .line: .line
    case .arrow: .arrow
    case .step: .step
    case .brush: .brush
    case .text: .text
    case .mosaic: .mosaic
    case .highlight: .highlight
    case .crop: .crop
    case .ocr: .ocr
    case .translate: .translate
    case .qrCode: .qrCode
    }
  }
}

extension CaptureKind {
  /// Nothing for the plain screenshot, which is always there.
  var feature: EditorFeature? {
    switch self {
    case .screenshot: nil
    case .long: .longCapture
    case .recording: .recording
    case .text: .ocr
    }
  }

  static var visibleCases: [CaptureKind] {
    allCases.filter { $0.feature?.isVisible ?? true }
  }
}
