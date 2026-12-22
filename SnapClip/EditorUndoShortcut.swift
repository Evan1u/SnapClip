import AppKit

/// Editor-only undo/redo shortcuts: ⌘Z, and ⌘Y or ⇧⌘Z.
enum EditorUndoShortcut: Equatable {
  case undo
  case redo

  init?(event: NSEvent) {
    guard event.type == .keyDown else { return nil }
    self.init(
      characters: event.charactersIgnoringModifiers,
      keyCode: event.keyCode,
      modifiers: event.modifierFlags
    )
  }

  init?(characters: String?, keyCode: UInt16, modifiers: NSEvent.ModifierFlags) {
    let relevant = modifiers.intersection([.command, .shift, .option, .control])
    let key: String
    if let characters, !characters.isEmpty, characters.allSatisfy(\.isASCII) {
      key = characters.lowercased()
    } else {
      // Non-Latin layouts: fall back to the physical Z and Y keys.
      switch keyCode {
      case 6: key = "z"
      case 16: key = "y"
      default: return nil
      }
    }

    switch (key, relevant) {
    case ("z", [.command]): self = .undo
    case ("y", [.command]), ("z", [.command, .shift]): self = .redo
    default: return nil
    }
  }
}

extension NSWindow {
  func isSameOrDescendant(of ancestor: NSWindow) -> Bool {
    var current: NSWindow? = self
    while let window = current {
      if window === ancestor { return true }
      current = window.parent
    }
    return false
  }
}
