import Foundation
import os

/// The language of the interface. Every text sits next to its translation in a
/// `tr` call, so switching takes effect right away, without a restart.
enum AppLanguage: String, CaseIterable, Identifiable, Sendable {
  case system
  case chinese = "zh-Hans"
  case english = "en"

  static let preferenceKey = "language"

  var id: Self { self }

  /// Languages are listed under their own name, so that anyone can find theirs.
  var title: String {
    switch self {
    case .system: tr("跟随系统", "System")
    case .chinese: "简体中文"
    case .english: "English"
    }
  }

  /// Error descriptions are also built off the main thread, hence the lock.
  private static let selection = OSAllocatedUnfairLock(
    initialState: stored(in: .standard))

  static var current: AppLanguage {
    get { selection.withLock { $0 } }
    set { selection.withLock { $0 = newValue } }
  }

  static func stored(in userDefaults: UserDefaults) -> AppLanguage {
    userDefaults.string(forKey: preferenceKey).flatMap(AppLanguage.init) ?? .system
  }

  /// `preferredLanguages` also covers a language chosen for this app alone in
  /// System Settings.
  func usesChinese(preferredLanguages: [String] = Locale.preferredLanguages) -> Bool {
    switch self {
    case .system: preferredLanguages.first?.hasPrefix("zh") ?? false
    case .chinese: true
    case .english: false
    }
  }
}

/// Picks the text for the current language.
func tr(_ chinese: String, _ english: String) -> String {
  AppLanguage.current.usesChinese() ? chinese : english
}
