import CoreGraphics
import Foundation

/// Pure placement rules for the in-place editor. The coordinate space is the
/// display-local, bottom-left AppKit point space used by overlay panels.
enum EditorOverlayLayout {
  static let margin: CGFloat = 12
  static let statusSpacing: CGFloat = 8

  static func toolbarFrame(
    relativeTo selection: CGRect,
    screenBounds: CGRect,
    toolbarSize: CGSize
  ) -> CGRect {
    guard !selection.isEmpty, !screenBounds.isEmpty else { return .zero }

    let width = min(max(toolbarSize.width, 1), screenBounds.width - margin * 2)
    let height = max(toolbarSize.height, 1)
    let centerX = max(
      screenBounds.minX + margin,
      min(
        screenBounds.maxX - margin - width,
        selection.midX - width / 2
      )
    )

    let belowY = selection.minY - margin - height
    if belowY >= screenBounds.minY + margin {
      return CGRect(x: centerX, y: belowY, width: width, height: height)
    }

    let aboveY = selection.maxY + margin
    if aboveY + height <= screenBounds.maxY - margin {
      return CGRect(x: centerX, y: aboveY, width: width, height: height)
    }

    // Very tall/full-screen selection: dock at the edge with the most room.
    let bottomRoom = screenBounds.minY + margin
    let topEdgeY = screenBounds.maxY - margin - height
    if selection.midY >= screenBounds.midY {
      return CGRect(x: centerX, y: bottomRoom, width: width, height: height)
    }
    return CGRect(x: centerX, y: topEdgeY, width: width, height: height)
  }

  static func statusFrame(
    relativeTo toolbar: CGRect,
    screenBounds: CGRect,
    statusSize: CGSize
  ) -> CGRect {
    guard !toolbar.isEmpty, !screenBounds.isEmpty else { return .zero }
    let width = min(max(statusSize.width, 1), screenBounds.width - margin * 2)
    let height = max(statusSize.height, 1)
    let centerX = max(
      screenBounds.minX + margin,
      min(screenBounds.maxX - margin - width, toolbar.midX - width / 2)
    )

    let y: CGFloat
    if toolbar.minY > screenBounds.midY {
      y = min(toolbar.maxY + statusSpacing, screenBounds.maxY - margin - height)
    } else {
      y = max(toolbar.minY - statusSpacing - height, screenBounds.minY + margin)
    }
    return CGRect(x: centerX, y: y, width: width, height: height)
  }
}

/// Long screenshots shrunk to fit a window become an unreadable strip, so the
/// editor window shows them at a readable width and scrolls instead.
enum EditorTallImageLayout {
  /// Extra room so the floating toolbar never hides the end of the image.
  static let bottomPadding: CGFloat = 84

  static func isTall(pixelSize: CGSize, viewport: CGSize) -> Bool {
    guard pixelSize.width > 0, pixelSize.height > 0, viewport.height > 0 else {
      return false
    }
    let fittedWidth = pixelSize.width * viewport.height / pixelSize.height
    return pixelSize.height >= pixelSize.width * 2.5
      && fittedWidth < min(viewport.width * 0.45, pixelSize.width)
  }

  /// View points per image pixel.
  static func displayScale(
    pixelWidth: CGFloat,
    viewportWidth: CGFloat,
    backingScale: CGFloat
  ) -> CGFloat {
    guard pixelWidth > 0 else { return 1 }
    return min(1 / max(backingScale, 1), viewportWidth / pixelWidth)
  }

  static func maximumOffset(displayHeight: CGFloat, viewportHeight: CGFloat) -> CGFloat {
    max(displayHeight + bottomPadding - viewportHeight, 0)
  }
}
