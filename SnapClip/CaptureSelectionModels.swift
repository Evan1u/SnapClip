import CoreGraphics
import Foundation

enum UserCancelReason: Equatable, Sendable {
  case escape
  case rightClick
  case tooSmall
}

enum CaptureSelectionDecision: Equatable, Sendable {
  case region(displayID: CGDirectDisplayID, rectInDisplayPoints: CGRect)
  case window(CaptureWindowDescriptor)
  case cancelled(UserCancelReason)
}

/// Pure drag bookkeeping. All coordinates are display-local AppKit points
/// (bottom-left origin).
struct CaptureDragState: Equatable, Sendable {
  let startPoint: CGPoint
  var currentPoint: CGPoint

  init(startPoint: CGPoint, currentPoint: CGPoint? = nil) {
    self.startPoint = startPoint
    self.currentPoint = currentPoint ?? startPoint
  }

  var movement: CGSize {
    CGSize(
      width: currentPoint.x - startPoint.x,
      height: currentPoint.y - startPoint.y
    )
  }

  var isClick: Bool {
    abs(movement.width) <= CaptureSelectionMetrics.clickThresholdPoints
      && abs(movement.height) <= CaptureSelectionMetrics.clickThresholdPoints
  }
}

enum CaptureSelectionMetrics {
  static let minSelectionSize: CGFloat = 10
  static let clickThresholdPoints: CGFloat = 6
}

enum CaptureSelectionMath {
  static func normalizedRect(
    start: CGPoint,
    end: CGPoint
  ) -> CGRect {
    CGRect(
      x: min(start.x, end.x),
      y: min(start.y, end.y),
      width: abs(end.x - start.x),
      height: abs(end.y - start.y)
    )
  }

  /// Column and row, from the top left, of the image pixel under a point.
  static func pixel(
    at point: CGPoint, height: CGFloat, pointScale: CGFloat
  ) -> (x: Int, y: Int) {
    (
      Int((point.x * pointScale).rounded(.down)),
      Int(((height - point.y) * pointScale).rounded(.down))
    )
  }

  /// Every pixel from `start` to `end`, both included, in points and within
  /// `bounds`. Returns nil when the result is too small.
  static func pixelSelectionRect(
    start: CGPoint,
    end: CGPoint,
    bounds: CGRect,
    pointScale: CGFloat
  ) -> CGRect? {
    let a = pixel(at: start, height: bounds.height, pointScale: pointScale)
    let b = pixel(at: end, height: bounds.height, pointScale: pointScale)
    let left = CGFloat(min(a.x, b.x)) / pointScale
    let right = CGFloat(max(a.x, b.x) + 1) / pointScale
    let top = bounds.height - CGFloat(min(a.y, b.y)) / pointScale
    let bottom = bounds.height - CGFloat(max(a.y, b.y) + 1) / pointScale
    return validSelectionRect(
      start: CGPoint(x: left, y: bottom),
      end: CGPoint(x: right, y: top),
      bounds: bounds
    )
  }

  /// Clamps to `bounds` and returns nil when the result is too small to be a
  /// meaningful screenshot.
  static func validSelectionRect(
    start: CGPoint,
    end: CGPoint,
    bounds: CGRect
  ) -> CGRect? {
    let raw = normalizedRect(start: start, end: end)
    let clamped = raw.intersection(bounds)
    guard
      !clamped.isNull,
      !clamped.isEmpty,
      clamped.width >= CaptureSelectionMetrics.minSelectionSize,
      clamped.height >= CaptureSelectionMetrics.minSelectionSize
    else {
      return nil
    }
    return clamped
  }
}
