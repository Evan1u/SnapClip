import AppKit
import NaturalLanguage
import SwiftUI
@preconcurrency import Translation

struct TranslationJob: Equatable, Sendable {
  let id: UUID
  let passages: [TextPassage]
  let direction: TranslationDirection

  init(passages: [TextPassage], direction: TranslationDirection) {
    id = UUID()
    self.passages = passages
    self.direction = direction
  }

  /// Places of the passages that the system has to translate.
  var pending: [Int] {
    passages.indices.filter {
      direction.needsTranslation(passages[$0].text) && glossaryTranslation(at: $0) == nil
    }
  }

  var hasGlossaryWords: Bool {
    passages.indices.contains { glossaryTranslation(at: $0) != nil }
  }

  func filled(with translations: [String]) -> [TextPassage] {
    var result = passages
    for index in passages.indices {
      result[index].text = glossaryTranslation(at: index) ?? passages[index].text
    }
    for (index, text) in zip(pending, translations) {
      // The system puts spaces between Chinese sentences.
      result[index].text =
        direction == .toChinese
        ? text.replacingOccurrences(
          of: "([，。！？；：、]) +", with: "$1", options: .regularExpression) : text
    }
    return result
  }

  var missingLanguagesMessage: String {
    languages.source == Locale.Language(identifier: "zh-Hant")
      ? tr(
        "还没有下载翻译用的语言。可以再点一次“翻译”，或在“系统设置 > 通用 > 语言与地区 > 翻译语言”里下载繁体中文和英文。",
        "The translation languages are not downloaded. Click Translate again, or download Traditional Chinese and English in System Settings > General > Language & Region > Translation Languages.")
      : tr(
        "还没有下载翻译用的语言。可以再点一次“翻译”，或在“系统设置 > 通用 > 语言与地区 > 翻译语言”里下载简体中文和英文。",
        "The translation languages are not downloaded. Click Translate again, or download Simplified Chinese and English in System Settings > General > Language & Region > Translation Languages.")
  }

  private func glossaryTranslation(at index: Int) -> String? {
    TranslationGlossary.translation(of: passages[index].text, to: direction)
  }

  /// Traditional Chinese has a language pack of its own.
  var languages: (source: Locale.Language, target: Locale.Language) {
    let simplified = Locale.Language(identifier: "zh-Hans")
    let english = Locale.Language(identifier: "en")
    guard direction == .toEnglish else { return (english, simplified) }
    let recognizer = NLLanguageRecognizer()
    recognizer.languageConstraints = [.simplifiedChinese, .traditionalChinese]
    recognizer.processString(pending.map { passages[$0].text }.joined(separator: "\n"))
    return recognizer.dominantLanguage == .traditionalChinese
      ? (Locale.Language(identifier: "zh-Hant"), english) : (simplified, english)
  }
}

/// What the OCR panel shows about the translation.
enum TranslationState: Equatable {
  case none
  case reading
  case working(TranslationJob)
  case done(TranslationJob, [TextPassage])
  /// Without a job, the text itself could not be read.
  case failed(String, TranslationJob?)

  var job: TranslationJob? {
    switch self {
    case .none, .reading: nil
    case .working(let job), .done(let job, _): job
    case .failed(_, let job): job
    }
  }

  var isBusy: Bool {
    switch self {
    case .reading, .working: true
    default: false
    }
  }
}

struct TranslationSection: View {
  let state: TranslationState
  let width: CGFloat
  let onAction: (EditorStyleMenuAction) -> Void

  var body: some View {
    VStack(alignment: .leading, spacing: 8) {
      if let job = state.job {
        HStack {
          Text(
            job.direction == .toChinese
              ? tr("译成中文", "To Chinese") : tr("译成英文", "To English")
          )
          .fontWeight(.semibold)
          Spacer()
          Button {
            onAction(.translate(job.direction.reversed))
          } label: {
            Label(
              job.direction == .toChinese
                ? tr("改译英文", "Switch to English") : tr("改译中文", "Switch to Chinese"),
              systemImage: "arrow.left.arrow.right")
          }
          .buttonStyle(.borderless)
        }
        .font(.system(size: 12))
      }
      switch state {
      case .none:
        EmptyView()
      case .reading, .working:
        HStack(spacing: 8) {
          ProgressView().controlSize(.small)
          Text(tr("正在翻译…", "Translating…"))
            .font(.system(size: 12))
            .foregroundStyle(.secondary)
        }
        .frame(maxWidth: .infinity)
        .frame(height: 44)
      case .done(_, let passages):
        result(TextPassages.layout(passages))
      case .failed(let message, _):
        Text(message)
          .font(.system(size: 12))
          .foregroundStyle(.secondary)
          .fixedSize(horizontal: false, vertical: true)
          .frame(maxWidth: .infinity, alignment: .leading)
      }
    }
    .background {
      if #available(macOS 15, *), case .working(let job) = state {
        TranslationRunner(job: job, onAction: onAction).id(job.id)
      }
    }
  }

  private func result(_ text: String) -> some View {
    VStack(spacing: 8) {
      // A short text takes only the room that it needs.
      ScrollView {
        Text(text)
          .font(.system(size: 13))
          .lineSpacing(3)
          .fixedSize(horizontal: false, vertical: true)
          .frame(maxWidth: .infinity, alignment: .leading)
          .padding(8)
      }
      .frame(height: min(height(of: text), 260))
      .background(Color.primary.opacity(0.05), in: RoundedRectangle(cornerRadius: 6))
      Button {
        onAction(.copyTranslation)
      } label: {
        Label(tr("复制译文", "Copy Translation"), systemImage: "doc.on.doc")
          .frame(maxWidth: .infinity)
      }
    }
  }

  private func height(of text: String) -> CGFloat {
    let style = NSMutableParagraphStyle()
    style.lineSpacing = 3
    let size = NSAttributedString(
      string: text, attributes: [.font: NSFont.systemFont(ofSize: 13), .paragraphStyle: style]
    ).boundingRect(
      with: CGSize(width: width - 16, height: .greatestFiniteMagnitude),
      options: [.usesLineFragmentOrigin, .usesFontLeading])
    return ceil(size.height) + 20
  }
}

/// The system translates only for a view, which also lets it ask for the
/// download of a language. Everything stays on this Mac.
@available(macOS 15, *)
private struct TranslationRunner: View {
  let job: TranslationJob
  let onAction: (EditorStyleMenuAction) -> Void
  @State private var configuration: TranslationSession.Configuration?

  /// Keeps the requests, which can't cross threads, in one place.
  private nonisolated static func translate(
    _ texts: [String], with session: TranslationSession
  ) async throws -> [String] {
    let requests = texts.map { TranslationSession.Request(sourceText: $0) }
    return try await session.translations(from: requests).map(\.targetText)
  }

  var body: some View {
    Color.clear
      .translationTask(configuration) { session in
        nonisolated(unsafe) let session = session
        do {
          let texts = try await Self.translate(
            job.pending.map { job.passages[$0].text }, with: session)
          onAction(.finishTranslation(job.id, texts))
        } catch {
          guard !Task.isCancelled else { return }
          let languages = job.languages
          let isInstalled =
            await LanguageAvailability().status(from: languages.source, to: languages.target)
            == .installed
          onAction(
            .failTranslation(
              job.id,
              isInstalled
                ? tr(
                  "翻译失败：\(error.localizedDescription)",
                  "Translation failed: \(error.localizedDescription)")
                : job.missingLanguagesMessage
            ))
        }
      }
      .onAppear {
        let languages = job.languages
        configuration = .init(source: languages.source, target: languages.target)
      }
  }
}
