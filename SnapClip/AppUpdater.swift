import AppKit
import Combine
import Foundation

enum UpdateCheckResult: Equatable, Sendable {
  case current
  case available(version: String)
}

struct UpdateError: LocalizedError, Equatable {
  let message: String
  var errorDescription: String? { message }
}

@MainActor
protocol UpdateRunning {
  func check() async throws -> UpdateCheckResult
  /// Downloads and verifies the update, then asks `shouldInstall` right before
  /// the app would be quit. Returns false when `shouldInstall` declined.
  /// On success the updater quits this process, so it normally never returns.
  func install(shouldInstall: @escaping @MainActor (String) -> Bool) async throws -> Bool
}

/// Keeps the installed app in step with the newest GitHub Release.
@MainActor
final class AppUpdater: ObservableObject {
  enum PreferenceKey {
    static let automaticUpdates = "automaticUpdatesEnabled"
    static let attemptedVersion = "updateAttemptedVersion"
  }

  private enum Activity {
    case idle, checking, installing
  }

  let currentVersion: String

  @Published private(set) var automaticUpdatesEnabled: Bool
  @Published private(set) var availableVersion: String?
  @Published private var status: () -> String = {
    tr("尚未检查更新。", "Haven't checked for updates yet.")
  }
  @Published private var activity = Activity.idle

  /// Looked up whenever it is shown, so it follows a change of language.
  var statusText: String { status() }
  var isBusy: Bool { activity != .idle }
  var isInstalling: Bool { activity == .installing }

  private let runner: any UpdateRunning
  private let userDefaults: UserDefaults
  private let isSupported: Bool
  private let checkInterval: Duration
  private let failureRetryInterval: Duration
  private let idleRetryInterval: Duration
  private var canRestartSilently: @MainActor () -> Bool = { false }
  /// Stops a failing download from repeating every idle minute.
  private var failedSinceLastCheck = false
  private var loopTask: Task<Void, Never>?
  private var manualTask: Task<Void, Never>?

  init(
    runner: any UpdateRunning = ScriptUpdateRunner(),
    userDefaults: UserDefaults = .standard,
    currentVersion: String = Bundle.main.object(
      forInfoDictionaryKey: "CFBundleShortVersionString"
    ) as? String ?? "0.0.0",
    isSupported: Bool = AppUpdater.isInstalledCopy(Bundle.main.bundleURL),
    checkInterval: Duration = .seconds(6 * 60 * 60),
    failureRetryInterval: Duration = .seconds(15 * 60),
    idleRetryInterval: Duration = .seconds(60)
  ) {
    self.runner = runner
    self.userDefaults = userDefaults
    self.currentVersion = currentVersion
    self.isSupported = isSupported
    self.checkInterval = checkInterval
    self.failureRetryInterval = failureRetryInterval
    self.idleRetryInterval = idleRetryInterval
    automaticUpdatesEnabled =
      userDefaults.object(forKey: PreferenceKey.automaticUpdates) as? Bool ?? true
    if !isSupported {
      status = {
        tr(
          "只有安装在“应用程序”文件夹中的 SnapClip 才能更新。",
          "SnapClip can only update itself from the Applications folder.")
      }
    }
  }

  /// Development builds and test hosts must never replace themselves.
  nonisolated static func isInstalledCopy(_ bundleURL: URL) -> Bool {
    let parent = bundleURL.standardizedFileURL.deletingLastPathComponent().path
    let userApplications = FileManager.default.homeDirectoryForCurrentUser
      .appendingPathComponent("Applications").path
    return parent == "/Applications" || parent == userApplications
  }

  func start(canRestartSilently: @escaping @MainActor () -> Bool) {
    self.canRestartSilently = canRestartSilently
    if isSupported { UpdateScriptSession.removeLeftovers() }
    startLoopIfNeeded()
  }

  func stop() {
    loopTask?.cancel()
    loopTask = nil
    // An install in progress outlives this process on purpose.
  }

  func setAutomaticUpdates(_ enabled: Bool) {
    automaticUpdatesEnabled = enabled
    userDefaults.set(enabled, forKey: PreferenceKey.automaticUpdates)
    if enabled {
      startLoopIfNeeded()
    } else {
      stop()
    }
  }

  func checkNow() {
    guard isSupported, !isBusy else { return }
    manualTask = Task { await check() }
  }

  func installNow() {
    guard isSupported, !isBusy else { return }
    manualTask = Task { await install(automatic: false) }
  }

  private func startLoopIfNeeded() {
    guard isSupported, automaticUpdatesEnabled, loopTask == nil else { return }
    loopTask = Task { [weak self, checkInterval, failureRetryInterval, idleRetryInterval] in
      while !Task.isCancelled {
        // Right after login the network is often not up yet.
        let succeeded = await self?.check() ?? false
        let nextCheck = ContinuousClock.now.advanced(
          by: succeeded ? checkInterval : failureRetryInterval)
        while !Task.isCancelled, ContinuousClock.now < nextCheck {
          await self?.installIfIdle()
          // Without a waiting update there is nothing to poll for.
          let isWaiting = self?.hasPendingAutomaticInstall ?? false
          let wake = ContinuousClock.now.advanced(by: idleRetryInterval)
          try? await Task.sleep(until: isWaiting ? min(wake, nextCheck) : nextCheck)
        }
      }
    }
  }

  /// A version that was already tried once and came back rolled back must not
  /// restart the app again on its own. The user can still retry by hand.
  private var hasPendingAutomaticInstall: Bool {
    guard automaticUpdatesEnabled, !failedSinceLastCheck, let availableVersion else { return false }
    return userDefaults.string(forKey: PreferenceKey.attemptedVersion) != availableVersion
  }

  private func installIfIdle() async {
    guard !isBusy, hasPendingAutomaticInstall, canRestartSilently() else { return }
    await install(automatic: true)
  }

  @discardableResult
  private func check() async -> Bool {
    guard !isBusy else { return true }
    activity = .checking
    failedSinceLastCheck = false
    status = { tr("正在检查更新…", "Checking for updates…") }
    defer { activity = .idle }

    do {
      switch try await runner.check() {
      case .current:
        availableVersion = nil
        status = { tr("已是最新版本。", "SnapClip is up to date.") }
      case .available(let version):
        availableVersion = version
        if userDefaults.string(forKey: PreferenceKey.attemptedVersion) == version {
          status = {
            tr(
              "v\(version) 上次安装失败，已恢复原版本。可手动重试。",
              "v\(version) failed to install. The previous version was restored; you can try again.")
          }
        } else {
          status = { tr("新版本 v\(version) 可用。", "Version \(version) is available.") }
        }
      }
      return true
    } catch {
      status = {
        tr(
          "检查更新失败：\(error.localizedDescription)",
          "Couldn't check for updates: \(error.localizedDescription)")
      }
      return false
    }
  }

  private func install(automatic: Bool) async {
    guard !isBusy else { return }
    activity = .installing
    status = { tr("正在下载并验证更新…", "Downloading and verifying the update…") }
    defer { activity = .idle }

    do {
      let installed = try await runner.install { [weak self] version in
        guard let self else { return false }
        // The download takes a while: a screenshot may have been taken since,
        // or automatic updates switched off.
        if automatic, !(automaticUpdatesEnabled && canRestartSilently()) { return false }
        userDefaults.set(version, forKey: PreferenceKey.attemptedVersion)
        return true
      }
      if !installed {
        if let availableVersion {
          status = {
            tr(
              "新版本 v\(availableVersion) 可用，将在空闲时安装。",
              "Version \(availableVersion) is available and will be installed when SnapClip is idle.")
          }
        } else {
          status = { tr("已是最新版本。", "SnapClip is up to date.") }
        }
      }
    } catch {
      failedSinceLastCheck = true
      // Still running, so nothing was replaced and a later retry is safe.
      userDefaults.removeObject(forKey: PreferenceKey.attemptedVersion)
      status = {
        tr(
          "更新失败：\(error.localizedDescription)",
          "Update failed: \(error.localizedDescription)")
      }
    }
  }
}

/// Runs the bundled `update-snapclip.sh`, which verifies the download and swaps
/// the app with rollback after this process has quit.
@MainActor
struct ScriptUpdateRunner: UpdateRunning {
  var scriptURL = Bundle.main.url(forResource: "update-snapclip", withExtension: "sh")
  var appURL = Bundle.main.bundleURL

  func check() async throws -> UpdateCheckResult {
    let session = try UpdateScriptSession(mode: "--app-check", scriptURL: scriptURL, appURL: appURL)
    let line = await session.firstLine()
    try await session.finish()
    let words = line.split(separator: " ")
    switch words.first {
    case "current": return .current
    case "available" where words.count == 2: return .available(version: String(words[1]))
    default: throw UpdateError(message: tr("更新脚本没有返回结果。", "The update script returned no result."))
    }
  }

  func install(shouldInstall: @escaping @MainActor (String) -> Bool) async throws -> Bool {
    let session = try UpdateScriptSession(
      mode: "--app-install", scriptURL: scriptURL, appURL: appURL)
    let words = await session.firstLine().split(separator: " ")
    if words.first == "ready", words.count == 2 {
      guard shouldInstall(String(words[1])) else {
        session.reply(nil)
        try? await session.finish()
        return false
      }
      session.reply("install\n")
      do {
        try await session.finish()
      } catch {
        throw UpdateError(message: tr(
          "未能替换应用，详情见 ~/Library/Logs/SnapClip-Update.log。",
          "Couldn't replace the app. See ~/Library/Logs/SnapClip-Update.log."))
      }
      return true
    }
    try await session.finish()
    return false
  }
}

@MainActor
final class UpdateScriptSession {
  private static let directoryPrefix = "SnapClip-Updater-"

  private let process = Process()
  private let input = Pipe()
  private let output = Pipe()
  private let directory: URL
  private let errorURL: URL
  private let exitStatus: Task<Int32, Never>

  init(mode: String, scriptURL: URL?, appURL: URL) throws {
    guard let scriptURL else {
      throw UpdateError(
        message: tr("应用中缺少更新脚本。", "The update script is missing from the app."))
    }
    let fileManager = FileManager.default
    directory = fileManager.temporaryDirectory
      .appendingPathComponent(UpdateScriptSession.directoryPrefix + UUID().uuidString, isDirectory: true)
    try fileManager.createDirectory(
      at: directory, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
    // The shell reads a script while running it, and the original sits inside
    // the bundle that is about to be replaced.
    let scriptCopy = directory.appendingPathComponent("update-snapclip.sh")
    errorURL = directory.appendingPathComponent("errors.log")
    let (exits, exitContinuation) = AsyncStream<Int32>.makeStream()

    do {
      try fileManager.copyItem(at: scriptURL, to: scriptCopy)
      try Data().write(to: errorURL)
      process.executableURL = URL(fileURLWithPath: "/bin/sh")
      process.arguments = [scriptCopy.path, mode]
      process.currentDirectoryURL = URL(fileURLWithPath: "/")
      var environment = ProcessInfo.processInfo.environment
      environment["SNAPCLIP_APP_PATH"] = appURL.path
      environment["SNAPCLIP_LANG"] = AppLanguage.current.usesChinese() ? "zh" : "en"
      environment["SNAPCLIP_UPDATE_LOG"] = UpdateScriptSession.logURL.path
      process.environment = environment
      process.standardInput = input
      process.standardOutput = output
      process.standardError = try FileHandle(forWritingTo: errorURL)
      process.terminationHandler = { finished in
        exitContinuation.yield(finished.terminationStatus)
        exitContinuation.finish()
      }
      try fileManager.createDirectory(
        at: UpdateScriptSession.logURL.deletingLastPathComponent(), withIntermediateDirectories: true)
      // Writing to a script that already exited must fail, not kill the app.
      _ = fcntl(input.fileHandleForWriting.fileDescriptor, F_SETNOSIGPIPE, 1)
      try process.run()
    } catch {
      try? fileManager.removeItem(at: directory)
      throw error
    }
    exitStatus = Task {
      for await status in exits { return status }
      return -1
    }
  }

  /// A successful update quits the app before `finish` can clean up, so the
  /// next launch does. The script may still be running: it keeps its file open.
  static func removeLeftovers(in folder: URL = FileManager.default.temporaryDirectory) {
    let names = (try? FileManager.default.contentsOfDirectory(atPath: folder.path)) ?? []
    for name in names where name.hasPrefix(directoryPrefix) {
      try? FileManager.default.removeItem(at: folder.appendingPathComponent(name))
    }
  }

  private static var logURL: URL {
    FileManager.default.homeDirectoryForCurrentUser
      .appendingPathComponent("Library/Logs/SnapClip-Update.log")
  }

  func firstLine() async -> String {
    do {
      for try await line in output.fileHandleForReading.bytes.lines { return line }
    } catch {}
    return ""
  }

  /// Answers the "ready" prompt; nil closes the pipe, which declines.
  func reply(_ text: String?) {
    if let text { try? input.fileHandleForWriting.write(contentsOf: Data(text.utf8)) }
    try? input.fileHandleForWriting.close()
  }

  func finish() async throws {
    let status = await exitStatus.value
    let errors = (try? String(contentsOf: errorURL, encoding: .utf8)) ?? ""
    try? FileManager.default.removeItem(at: directory)
    guard status != 0 else { return }
    let markers = ["错误：", "Error: "]
    for line in errors.split(separator: "\n").reversed() {
      if let range = markers.lazy.compactMap({ line.range(of: $0) }).first {
        throw UpdateError(message: String(line[range.upperBound...]))
      }
    }
    throw UpdateError(message: tr("更新脚本异常退出（\(status)）。", "The update script failed (\(status))."))
  }
}
