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

  /// A place for a panel that belongs to the picture without covering it: next
  /// to the toolbar, beside the picture, or on its other side. Where nothing is
  /// free, the place that covers least of the picture.
  static func panelFrame(
    picture: CGRect,
    toolbar: CGRect,
    screenBounds: CGRect,
    panelSize: CGSize
  ) -> CGRect {
    let area = screenBounds.insetBy(dx: margin, dy: margin)
    // Messages appear at the toolbar, on the side of the nearer screen edge.
    let isStatusAbove = toolbar.minY > screenBounds.midY
    let taken = CGRect(
      x: toolbar.minX, y: toolbar.minY - (isStatusAbove ? 0 : 28),
      width: toolbar.width, height: toolbar.height + 28)
    let (width, height) = (panelSize.width, panelSize.height)
    let right = picture.maxX + margin
    let left = picture.minX - margin - width
    let below = min(picture.minY, taken.minY) - margin - height
    let above = max(picture.maxY, taken.maxY) + margin
    let isToolbarBelow = toolbar.midY < picture.midY
    let center = picture.midX - width / 2
    let sideRows = [
      picture.maxY - height, taken.maxY + margin, taken.minY - margin - height,
    ]
    var origins = [CGPoint(x: center, y: isToolbarBelow ? below : above)]
    origins += [right, left].flatMap { x in sideRows.map { CGPoint(x: x, y: $0) } }
    origins.append(CGPoint(x: center, y: isToolbarBelow ? above : below))
    for x in [area.maxX - width, area.minX] {
      for y in [area.minY, taken.maxY + margin, taken.minY - margin - height, area.maxY - height] {
        origins.append(CGPoint(x: x, y: y))
      }
    }
    let frames = origins.map { shift(CGRect(origin: $0, size: panelSize), into: area) }
    func covered(_ frame: CGRect, _ other: CGRect) -> CGFloat {
      let shared = frame.intersection(other)
      return shared.isNull ? 0 : shared.width * shared.height
    }
    // The buttons of the toolbar matter more than the picture. The first of
    // equal places wins.
    let costs = frames.map { covered($0, picture) + covered($0, taken) * 100 }
    return frames[costs.firstIndex(of: costs.min()!)!]
  }

  static func shift(_ frame: CGRect, into area: CGRect) -> CGRect {
    var frame = frame
    frame.origin.x = max(min(frame.minX, area.maxX - frame.width), area.minX)
    // The top stays visible in any case, as the panel is dragged there.
    frame.origin.y = min(max(frame.minY, area.minY), area.maxY - frame.height)
    return frame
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
