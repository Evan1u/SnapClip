import Foundation
import XCTest

@testable import SnapClip

@MainActor
private final class StubUpdateRunner: UpdateRunning {
  var checkResult = UpdateCheckResult.available(version: "9.0.0")
  var checkError: UpdateError?
  var installError: UpdateError?
  /// Runs while the "download" is in progress.
  var duringDownload: () -> Void = {}
  private(set) var checkCount = 0
  private(set) var downloadCount = 0
  private(set) var installCount = 0

  func check() async throws -> UpdateCheckResult {
    checkCount += 1
    if let checkError { throw checkError }
    return checkResult
  }

  func install(shouldInstall: @escaping @MainActor (String) -> Bool) async throws -> Bool {
    downloadCount += 1
    duringDownload()
    if let installError { throw installError }
    guard shouldInstall("9.0.0") else { return false }
    installCount += 1
    return true
  }
}

/// Whether a restart would lose anything right now.
@MainActor
private final class IdleFlag {
  var isIdle: Bool
  init(_ isIdle: Bool) { self.isIdle = isIdle }
}

@MainActor
final class AppUpdaterTests: XCTestCase {
  private var defaults: UserDefaults!
  private var suiteName = ""
  private var updater: AppUpdater?
  private var scripts: [URL] = []

  override func setUp() async throws {
    AppLanguage.current = .chinese
    suiteName = "AppUpdaterTests.\(UUID().uuidString)"
    defaults = UserDefaults(suiteName: suiteName)
  }

  override func tearDown() async throws {
    updater?.stop()
    updater = nil
    for script in scripts { try? FileManager.default.removeItem(at: script) }
    defaults.removePersistentDomain(forName: suiteName)
  }

  private func makeUpdater(
    _ runner: StubUpdateRunner, isSupported: Bool = true
  ) -> AppUpdater {
    let updater = AppUpdater(
      runner: runner,
      userDefaults: defaults,
      currentVersion: "1.0.0",
      isSupported: isSupported,
      checkInterval: .seconds(60),
      failureRetryInterval: .milliseconds(10),
      idleRetryInterval: .milliseconds(10)
    )
    self.updater = updater
    return updater
  }

  private func waitUntil(
    _ condition: () -> Bool, file: StaticString = #filePath, line: UInt = #line
  ) async {
    for _ in 0..<500 where !condition() {
      try? await Task.sleep(for: .milliseconds(10))
    }
    XCTAssertTrue(condition(), "timed out", file: file, line: line)
  }

  private func settle() async {
    try? await Task.sleep(for: .milliseconds(150))
  }

  func testInstallsAutomaticallyWhenIdle() async {
    let runner = StubUpdateRunner()
    makeUpdater(runner).start { true }
    await waitUntil { runner.installCount == 1 }
    await settle()
    XCTAssertEqual(runner.installCount, 1)
  }

  func testWaitsUntilThereIsNothingToLose() async {
    let runner = StubUpdateRunner()
    let updater = makeUpdater(runner)
    let flag = IdleFlag(false)
    updater.start { flag.isIdle }
    await waitUntil { updater.availableVersion == "9.0.0" }
    await settle()
    XCTAssertEqual(runner.downloadCount, 0)
    flag.isIdle = true
    await waitUntil { runner.installCount == 1 }
  }

  func testDoesNotRestartWhenScreenshotIsTakenDuringDownload() async {
    let runner = StubUpdateRunner()
    let flag = IdleFlag(true)
    runner.duringDownload = { flag.isIdle = false }
    makeUpdater(runner).start { flag.isIdle }
    await waitUntil { runner.downloadCount == 1 }
    await settle()
    XCTAssertEqual(runner.installCount, 0)
    XCTAssertNil(defaults.string(forKey: AppUpdater.PreferenceKey.attemptedVersion))
  }

  func testRolledBackVersionIsNotRetriedAutomaticallyButCanBeByHand() async {
    defaults.set("9.0.0", forKey: AppUpdater.PreferenceKey.attemptedVersion)
    let runner = StubUpdateRunner()
    let updater = makeUpdater(runner)
    updater.start { true }
    await waitUntil { updater.availableVersion == "9.0.0" }
    await settle()
    XCTAssertEqual(runner.downloadCount, 0)
    updater.installNow()
    await waitUntil { runner.installCount == 1 }
  }

  func testManualInstallIgnoresHistory() async {
    let runner = StubUpdateRunner()
    let updater = makeUpdater(runner)
    updater.start { false }
    await waitUntil { updater.availableVersion != nil && !updater.isBusy }
    updater.installNow()
    await waitUntil { runner.installCount == 1 }
  }

  func testDisabledUpdaterStaysOffline() async {
    defaults.set(false, forKey: AppUpdater.PreferenceKey.automaticUpdates)
    let runner = StubUpdateRunner()
    let updater = makeUpdater(runner)
    updater.start { true }
    await settle()
    XCTAssertEqual(runner.checkCount, 0)
    updater.setAutomaticUpdates(true)
    await waitUntil { runner.installCount == 1 }
  }

  func testDevelopmentBuildNeverUpdates() async {
    let runner = StubUpdateRunner()
    let updater = makeUpdater(runner, isSupported: false)
    updater.start { true }
    updater.checkNow()
    updater.installNow()
    await settle()
    XCTAssertEqual(runner.checkCount, 0)
    XCTAssertEqual(runner.downloadCount, 0)
    XCTAssertFalse(AppUpdater.isInstalledCopy(Bundle.main.bundleURL))
    XCTAssertTrue(AppUpdater.isInstalledCopy(URL(fileURLWithPath: "/Applications/SnapClip.app")))
  }

  func testInstallFailureIsReported() async {
    let runner = StubUpdateRunner()
    runner.installError = UpdateError(message: "下载更新包失败")
    let updater = makeUpdater(runner)
    updater.installNow()
    await waitUntil { updater.statusText == "更新失败：下载更新包失败" }
  }

  func testFailedAutomaticInstallWaitsForNextCheck() async {
    let runner = StubUpdateRunner()
    runner.installError = UpdateError(message: "下载更新包失败")
    makeUpdater(runner).start { true }
    await waitUntil { runner.downloadCount == 1 }
    await settle()
    XCTAssertEqual(runner.downloadCount, 1)
  }

  func testFailedCheckIsRetriedSoon() async {
    let runner = StubUpdateRunner()
    runner.checkError = UpdateError(message: "网络不可用")
    makeUpdater(runner).start { true }
    await waitUntil { runner.checkCount > 1 }
    runner.checkError = nil
    await waitUntil { runner.installCount == 1 }
  }

  // MARK: - Script protocol

  func testUpdateScriptIsBundled() {
    XCTAssertNotNil(ScriptUpdateRunner().scriptURL)
  }

  private func scriptRunner(_ body: String) throws -> ScriptUpdateRunner {
    let url = FileManager.default.temporaryDirectory
      .appendingPathComponent("\(UUID().uuidString).sh")
    try body.write(to: url, atomically: true, encoding: .utf8)
    scripts.append(url)
    return ScriptUpdateRunner(scriptURL: url)
  }

  func testLeftoversOfAFinishedUpdateAreRemoved() throws {
    let folder = FileManager.default.temporaryDirectory
      .appendingPathComponent(UUID().uuidString, isDirectory: true)
    scripts.append(folder)
    for name in ["SnapClip-Updater-1", "Other"] {
      try FileManager.default.createDirectory(
        at: folder.appendingPathComponent(name), withIntermediateDirectories: true)
    }
    UpdateScriptSession.removeLeftovers(in: folder)
    XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: folder.path), ["Other"])
  }

  func testScriptCheckResults() async throws {
    let available = try await scriptRunner("echo log >&2; echo available 2.0.0").check()
    XCTAssertEqual(available, .available(version: "2.0.0"))
    let current = try await scriptRunner("echo current 1.0.0").check()
    XCTAssertEqual(current, .current)
  }

  func testScriptErrorMessageIsSurfaced() async throws {
    let runner = try scriptRunner("echo 'SnapClip Updater: 错误：网络不可用' >&2; exit 1")
    do {
      _ = try await runner.check()
      XCTFail("expected an error")
    } catch {
      XCTAssertEqual(error as? UpdateError, UpdateError(message: "网络不可用"))
    }
  }

  func testScriptUsesTheLanguageOfTheApp() async throws {
    AppLanguage.current = .english
    let runner = try scriptRunner(
      "[ \"$SNAPCLIP_LANG\" = en ] && echo 'SnapClip Updater: Error: no network' >&2; exit 1")
    do {
      _ = try await runner.check()
      XCTFail("expected an error")
    } catch {
      XCTAssertEqual(error as? UpdateError, UpdateError(message: "no network"))
    }
  }

  func testScriptInstallWaitsForConfirmation() async throws {
    let body = "echo ready 2.0.0; read -r answer; [ \"$answer\" = install ]"
    let accepted = try await scriptRunner(body).install { $0 == "2.0.0" }
    XCTAssertTrue(accepted)
    let declined = try await scriptRunner(body).install { _ in false }
    XCTAssertFalse(declined)
  }
}
