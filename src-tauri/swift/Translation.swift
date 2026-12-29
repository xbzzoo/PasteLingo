// 系统自带的翻译。这个框架只有 Swift 接口，这里包成 C 函数给 Rust 用（见 platform/macos/translation.rs）。
//
// 只支持 macOS 26 起：更早的版本必须挂在 SwiftUI 界面上，还会自己弹窗口，不适合在后台翻译。

import Foundation
import NaturalLanguage
import Translation

/// 与 Rust 那边的 `Outcome` 一一对应
private enum Outcome: Int32 {
  case translated = 0
  /// 语言包没下载，附带原文语言
  case notInstalled = 1
  /// 不支持这两种语言互译，附带原文语言
  case unsupported = 2
  case failed = 3
}

public typealias Callback = @convention(c) (UnsafeMutableRawPointer, Int32, UnsafePointer<CChar>) -> Void

@_cdecl("pl_translation_available")
public func translationAvailable() -> Bool {
  if #available(macOS 26, *) { return true }
  return false
}

/// `source` 为空时自动识别原文语言。要求主线程在跑事件循环，否则框架一直不返回（macOS 26.5 实测）。
/// 结果通过 `callback` 返回，恰好调用一次，不一定在哪个线程。
@_cdecl("pl_translate")
public func translate(
  _ text: UnsafePointer<CChar>, _ source: UnsafePointer<CChar>, _ target: UnsafePointer<CChar>,
  _ context: UnsafeMutableRawPointer, _ callback: @escaping Callback
) {
  let text = String(cString: text)
  let source = String(cString: source)
  let target = String(cString: target)
  let context = UInt(bitPattern: context)
  let finish: @Sendable (Outcome, String) -> Void = { outcome, detail in
    detail.withCString { callback(UnsafeMutableRawPointer(bitPattern: context)!, outcome.rawValue, $0) }
  }
  guard #available(macOS 26, *) else {
    return finish(.failed, "需要 macOS 26")
  }
  Task.detached {
    let (outcome, detail) = await run(text, from: source.isEmpty ? detect(text) : source, to: target)
    finish(outcome, detail)
  }
}

@available(macOS 26, *)
private func run(_ text: String, from source: String?, to target: String) async -> (Outcome, String) {
  // 认不出语言的多半是数字、符号，没什么可翻
  guard let source, source != target || source == "zh-Hans" else {
    return (.translated, text)
  }
  if source == "zh-Hans", target.hasPrefix("zh") {
    // 框架不管简繁转换，用系统的字形转换
    let transform = target == "zh-Hans" ? "Hant-Hans" : "Hans-Hant"
    return (.translated, text.applyingTransform(StringTransform(transform), reverse: false) ?? text)
  }

  // 每行单独翻，换行、空行和缩进就能原样保留
  var lines = text.components(separatedBy: "\n")
  let requests = lines.enumerated().compactMap { index, line in
    let content = line.trimmingCharacters(in: .whitespaces)
    return content.isEmpty
      ? nil : TranslationSession.Request(sourceText: content, clientIdentifier: String(index))
  }
  let from = Locale.Language(identifier: source)
  let to = Locale.Language(identifier: target)
  do {
    let session = TranslationSession(installedSource: from, target: to)
    for response in try await session.translations(from: requests) {
      guard let index = response.clientIdentifier.flatMap(Int.init) else { continue }
      let indent = lines[index].prefix { $0 == " " || $0 == "\t" }
      lines[index] = indent + response.targetText
    }
    return (.translated, lines.joined(separator: "\n"))
  } catch {
    if TranslationError.notInstalled ~= error { return (.notInstalled, source) }
    if TranslationError.unsupportedLanguagePairing ~= error
      || TranslationError.unsupportedSourceLanguage ~= error
      || TranslationError.unsupportedTargetLanguage ~= error
    {
      return (.unsupported, source)
    }
    return (.failed, error.localizedDescription)
  }
}

/// 识别原文语言。框架自己也会识别，但认不准时会弹窗口问，而且短词常常认错（「OK」认成波兰语）。
private func detect(_ text: String) -> String? {
  let recognizer = NLLanguageRecognizer()
  recognizer.languageConstraints = [
    .simplifiedChinese, .traditionalChinese, .english, .japanese, .korean, .french, .german,
    .spanish, .portuguese, .russian, .italian, .arabic, .thai, .vietnamese, .dutch, .polish,
    .turkish, .ukrainian, .indonesian, .hindi,
  ]
  // 拿不准时偏向英文；其余一视同仁，长一点的文字不受影响
  recognizer.languageHints = Dictionary(
    uniqueKeysWithValues: recognizer.languageConstraints.map { ($0, $0 == .english ? 0.5 : 0.03) })
  recognizer.processString(text)
  // 繁体也按简体送：同一个中文语言包都认识，短词的简繁本来就分不清
  return recognizer.dominantLanguage.map {
    $0 == .traditionalChinese ? "zh-Hans" : $0.rawValue
  }
}
