import UIKit

func say(_ what: String, _ text: String = "", _ a: Int = 0, _ b: Int = 0, _ c: Int = 0, _ d: Int = 0) {
    ape_say(what, text, Int32(clamping: a), Int32(clamping: b), Int32(clamping: c), Int32(clamping: d))
}

/// Passes on keys of an attached keyboard that do something else than write. Returns whether it did.
private func press(_ key: UIKey) -> Bool {
    let names: [UIKeyboardHIDUsage: String] = [
        .keyboardEscape: "Escape", .keyboardTab: "Tab", .keyboardDeleteForward: "Delete",
        .keyboardLeftArrow: "ArrowLeft", .keyboardRightArrow: "ArrowRight", .keyboardUpArrow: "ArrowUp", .keyboardDownArrow: "ArrowDown",
        .keyboardHome: "Home", .keyboardEnd: "End", .keyboardPageUp: "PageUp", .keyboardPageDown: "PageDown",
    ]
    let command = !key.modifierFlags.intersection([.command, .control]).isEmpty
    let letter = key.charactersIgnoringModifiers.uppercased()
    if command {
        switch letter {
        case "C": say("copy"); return true
        case "X": say("cut"); return true
        case "V": pasteText(); return true
        default: break
        }
    }
    guard let name = names[key.keyCode] ?? (command && letter.count == 1 ? letter : nil) else { return false }
    let flags = key.modifierFlags
    say("key", name, (flags.contains(.shift) ? 1 : 0) | (command ? 2 : 0) | (flags.contains(.alternate) ? 4 : 0))
    return true
}

func pasteText() {
    if let text = UIPasteboard.general.string, !text.isEmpty { say("paste", text) }
}

/// Covers what the app draws, and tells it about fingers and the edges of the screen.
final class Glass: UIView {
    let keyboard = Keyboard(frame: CGRect(x: 0, y: -2000, width: 320, height: 200), textContainer: nil)
    private var fingers: [ObjectIdentifier: UInt64] = [:]
    private var number: UInt64 = 1
    /// How much of the screen the keyboard covers.
    private var covered: CGFloat = 0

    init(over view: UIView) {
        super.init(frame: view.bounds)
        autoresizingMask = [.flexibleWidth, .flexibleHeight]
        isMultipleTouchEnabled = true
        backgroundColor = .clear
        // Far outside, so that nobody sees the cursor of this one.
        addSubview(keyboard)
        view.addSubview(self)
        NotificationCenter.default.addObserver(self, selector: #selector(moved), name: UIResponder.keyboardWillChangeFrameNotification, object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(moved), name: UIResponder.keyboardWillHideNotification, object: nil)
    }

    required init?(coder: NSCoder) { nil }

    @objc private func moved(_ note: Notification) {
        guard let end = note.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect else { return }
        let hidden = note.name == UIResponder.keyboardWillHideNotification
        covered = hidden ? 0 : max(0, bounds.maxY - convert(end, from: nil).minY)
        tell()
    }

    private func tell() {
        let edges = window?.safeAreaInsets ?? safeAreaInsets
        ape_edges(Float(edges.left), Float(edges.top), Float(edges.right), Float(max(edges.bottom, covered)), covered > 0)
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        tell()
    }

    override func safeAreaInsetsDidChange() {
        super.safeAreaInsetsDidChange()
        tell()
    }

    // The view below would turn them into something else, so it does not get them.
    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        for touch in touches {
            fingers[ObjectIdentifier(touch)] = number
            number += 1
        }
        pass(touches, 0)
    }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) { pass(touches, 1) }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) { pass(touches, 2) }

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) { pass(touches, 3) }

    private func pass(_ touches: Set<UITouch>, _ phase: Int32) {
        for touch in touches {
            guard let id = fingers[ObjectIdentifier(touch)] else { continue }
            let at = touch.location(in: self)
            ape_touch(id, phase, Float(at.x), Float(at.y))
            if phase > 1 { fingers[ObjectIdentifier(touch)] = nil }
        }
    }

    // For the keys of an attached keyboard while nothing is written.
    override var canBecomeFirstResponder: Bool { true }

    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        let left = presses.filter { $0.key.map(press) != true }
        if !left.isEmpty { super.pressesBegan(left, with: event) }
    }
}

/// A field outside of the screen that keyboards write into.
///
/// It holds the text around the cursor, as the app last told it. What a keyboard changes is
/// compared with what was there before, and passed on as one edit.
final class Keyboard: UITextView, UITextViewDelegate {
    private var lines = false
    /// How the text was when the app last heard of it.
    private var known: [UInt16] = []
    private var from = 0
    private var to = 0
    /// How many edits were sent.
    private var edits: Int32 = 0
    /// While the app changes the text itself.
    private var quiet = false

    override init(frame: CGRect, textContainer: NSTextContainer?) {
        super.init(frame: frame, textContainer: textContainer)
        delegate = self
        // These would change what Markdown means.
        smartQuotesType = .no
        smartDashesType = .no
        smartInsertDeleteType = .no
        if #available(iOS 17.0, *) { inlinePredictionType = .no }
        accessibilityElementsHidden = true
    }

    required init?(coder: NSCoder) { nil }

    /// What is in the field of the app now.
    func set(_ now: String, _ start: Int, _ end: Int, secret: Bool, lines: Bool, applied: Int32) {
        // More edits are on their way, and then the app will say more.
        if applied != edits { return }
        quiet = true
        defer { quiet = false }
        let units = Array(now.utf16)
        if units != Array(text.utf16) {
            // Whatever was being composed is over.
            unmarkText()
            // Otherwise the keyboard goes on with the words that it knew.
            inputDelegate?.textWillChange(self)
            text = now
            inputDelegate?.textDidChange(self)
        }
        let wanted = NSRange(location: min(start, units.count), length: max(0, min(end, units.count) - min(start, units.count)))
        if selectedRange != wanted { selectedRange = wanted }
        remember()
        let capitals: UITextAutocapitalizationType = lines ? .sentences : .none
        let correct: UITextAutocorrectionType = lines ? .default : .no
        if secret != isSecureTextEntry || lines != self.lines || capitals != autocapitalizationType {
            self.lines = lines
            isSecureTextEntry = secret
            autocapitalizationType = capitals
            autocorrectionType = correct
            spellCheckingType = .no
            returnKeyType = lines ? .default : .done
            if isFirstResponder { reloadInputViews() }
        }
    }

    private func remember() {
        known = Array(text.utf16)
        (from, to) = (selectedRange.location, selectedRange.location + selectedRange.length)
    }

    /// Passes on what is different since the last time.
    private func pass() {
        if quiet { return }
        let now = Array(text.utf16)
        let (start, end) = (selectedRange.location, selectedRange.location + selectedRange.length)
        if start == NSNotFound || now == known && start == from && end == to { return }
        edits += 1
        let c = Change.between(known, from, to, now, start, end)
        say("edit", c.text, c.before, c.after, c.start, c.end)
        remember()
    }

    func textViewDidChange(_ textView: UITextView) { pass() }

    func textViewDidChangeSelection(_ textView: UITextView) { pass() }

    func textView(_ textView: UITextView, shouldChangeTextIn range: NSRange, replacementText text: String) -> Bool {
        if text == "\n" && !lines {
            say("key", "Enter")
            return false
        }
        return true
    }

    override func deleteBackward() {
        // There can be more before what this field knows, or something else to delete.
        if selectedRange.length == 0 && selectedRange.location == 0 {
            say("key", "Backspace")
        } else {
            super.deleteBackward()
        }
    }

    override func paste(_ sender: Any?) { pasteText() }

    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        let left = presses.filter { $0.key.map(press) != true }
        if !left.isEmpty { super.pressesBegan(left, with: event) }
    }
}
