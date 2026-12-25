import AppKit
import CoreGraphics
import Foundation

struct WindowHitTestResult: Sendable, Equatable {
  let windowID: CGWindowID
  /// AppKit global screen points (bottom-left origin).
  let frameInAppKitPoints: CGRect
  let ownerPID: pid_t
}

/// The windows a click can take, listed once when the screens are frozen: the
/// frozen picture does not change afterwards, and asking the window server on
/// every mouse move is slow. This reads window geometry only; actual window
/// pixels come from ScreenCaptureKit.
struct WindowHitTester: Sendable {
  struct Window: Sendable {
    let windowID: CGWindowID
    let quartzBounds: CGRect
    let ownerPID: pid_t

    var area: CGFloat {
      quartzBounds.width * quartzBounds.height
    }
  }

  private static let systemProcessBlacklist: Set<String> = [
    "Window Server",
    "Dock",
    "SystemUIServer",
  ]

  /// Front to back.
  let windows: [Window]
  let mainDisplayHeight: CGFloat

  /// What is on screen now, without this app's own windows.
  static func current() -> WindowHitTester {
    let mainBounds = CGDisplayBounds(CGMainDisplayID())
    let options: CGWindowListOption = [.optionOnScreenOnly, .excludeDesktopElements]
    guard
      mainBounds.width > 0, mainBounds.height > 0,
      let list = CGWindowListCopyWindowInfo(options, kCGNullWindowID)
        as? [[String: Any]]
    else {
      return WindowHitTester(windows: [], mainDisplayHeight: mainBounds.height)
    }

    let ownPID = getpid()
    let normalLevel = Int(CGWindowLevelForKey(.normalWindow))
    let popupLevel = Int(CGWindowLevelForKey(.popUpMenuWindow))
    let windows: [Window] = list.compactMap { info in
      guard
        let boundsValue = info[kCGWindowBounds as String] as? [String: Any],
        let quartzBounds = CGRect(
          dictionaryRepresentation: boundsValue as CFDictionary
        ),
        let number = info[kCGWindowNumber as String] as? NSNumber
      else {
        return nil
      }
      let ownerPID = (info[kCGWindowOwnerPID as String] as? NSNumber)
        .map { pid_t($0.int32Value) } ?? 0
      guard ownerPID != ownPID else { return nil }

      let layer = (info[kCGWindowLayer as String] as? NSNumber)?.intValue ?? 0
      guard layer >= normalLevel, layer <= popupLevel else { return nil }

      if let alpha = info[kCGWindowAlpha as String] as? NSNumber,
        alpha.doubleValue <= 0
      {
        return nil
      }
      if let ownerName = info[kCGWindowOwnerName as String] as? String,
        systemProcessBlacklist.contains(ownerName)
      {
        return nil
      }
      // Skip system full-screen overlays such as Mission Control and Spaces.
      if quartzBounds.width >= mainBounds.width - 1,
        quartzBounds.height >= mainBounds.height - 1
      {
        return nil
      }
      return Window(
        windowID: number.uint32Value,
        quartzBounds: quartzBounds,
        ownerPID: ownerPID
      )
    }
    return WindowHitTester(windows: windows, mainDisplayHeight: mainBounds.height)
  }

  func hitTest(appKitPoint: CGPoint) -> WindowHitTestResult? {
    let point = CaptureGeometry.quartzPoint(
      fromAppKitPoint: appKitPoint,
      mainDisplayHeight: mainDisplayHeight
    )
    let hits = windows.filter { $0.quartzBounds.contains(point) }
    guard let frontmost = hits.first else { return nil }

    // Promote a same-PID parent window that fully contains the frontmost
    // one (Chromium/Electron child windows).
    let containment = frontmost.quartzBounds.insetBy(dx: -1, dy: -1)
    var best = frontmost
    for window in hits.dropFirst()
    where window.ownerPID == frontmost.ownerPID
      && window.quartzBounds.contains(containment)
      && window.area > best.area
    {
      best = window
    }
    return WindowHitTestResult(
      windowID: best.windowID,
      frameInAppKitPoints: CaptureGeometry.appKitRect(
        fromQuartzRect: best.quartzBounds,
        mainDisplayHeight: mainDisplayHeight
      ),
      ownerPID: best.ownerPID
    )
  }
}
