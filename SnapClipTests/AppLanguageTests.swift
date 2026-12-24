import XCTest

@testable import SnapClip

@MainActor
final class AppLanguageTests: XCTestCase {
  private var original = AppLanguage.system

  override func setUp() async throws {
    original = AppLanguage.current
  }

  override func tearDown() async throws {
    AppLanguage.current = original
  }

  func testSystemFollowsThePreferredLanguage() {
    XCTAssertTrue(AppLanguage.system.usesChinese(preferredLanguages: ["zh-Hans-CN", "en-US"]))
    XCTAssertTrue(AppLanguage.system.usesChinese(preferredLanguages: ["zh-Hant-TW"]))
    XCTAssertFalse(AppLanguage.system.usesChinese(preferredLanguages: ["en-US", "zh-Hans-CN"]))
    XCTAssertFalse(AppLanguage.system.usesChinese(preferredLanguages: ["fr-FR"]))
    XCTAssertFalse(AppLanguage.system.usesChinese(preferredLanguages: []))
  }

  func testAChosenLanguageWinsOverTheSystem() {
    XCTAssertTrue(AppLanguage.chinese.usesChinese(preferredLanguages: ["en-US"]))
    XCTAssertFalse(AppLanguage.english.usesChinese(preferredLanguages: ["zh-Hans-CN"]))
  }

  func testStoredLanguage() throws {
    let suiteName = "AppLanguageTests.\(UUID().uuidString)"
    let defaults = try XCTUnwrap(UserDefaults(suiteName: suiteName))
    defer { defaults.removePersistentDomain(forName: suiteName) }

    XCTAssertEqual(AppLanguage.stored(in: defaults), .system)
    defaults.set("en", forKey: AppLanguage.preferenceKey)
    XCTAssertEqual(AppLanguage.stored(in: defaults), .english)
    defaults.set("tlh", forKey: AppLanguage.preferenceKey)
    XCTAssertEqual(AppLanguage.stored(in: defaults), .system)
  }

  func testTextFollowsTheLanguageRightAway() {
    AppLanguage.current = .english
    XCTAssertEqual(SettingsPane.general.title, "General")
    XCTAssertEqual(OCRExecutionError.busy.localizedDescription,
      "Wait for the current text recognition to finish.")
    AppLanguage.current = .chinese
    XCTAssertEqual(SettingsPane.general.title, "通用")
    XCTAssertEqual(OCRExecutionError.busy.localizedDescription, "请等待当前文字识别完成。")
  }
}
