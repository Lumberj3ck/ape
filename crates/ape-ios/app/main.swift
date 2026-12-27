import UIKit
import UniformTypeIdentifiers

/// What iOS has to say to the app, and what the app asks of iOS.
final class Shell: NSObject, UIApplicationDelegate, UIDocumentPickerDelegate {
    private var glass: Glass?
    private var task = UIBackgroundTaskIdentifier.invalid
    /// The address that the app was started with, which iOS can bring twice.
    private var first: (String, Date)?

    private var presenter: UIViewController? {
        var top = glass?.window?.rootViewController
        while let next = top?.presentedViewController { top = next }
        return top
    }

    func watch() {
        let center = NotificationCenter.default
        center.addObserver(self, selector: #selector(launched), name: UIApplication.didFinishLaunchingNotification, object: nil)
        center.addObserver(self, selector: #selector(leaves), name: UIApplication.willResignActiveNotification, object: nil)
        center.addObserver(self, selector: #selector(comes), name: UIApplication.didBecomeActiveNotification, object: nil)
    }

    /// The window library starts the app without a delegate, so it gets this one afterwards.
    @objc private func launched(_ note: Notification) {
        UIApplication.shared.delegate = self
        if let url = note.userInfo?[UIApplication.LaunchOptionsKey.url] as? URL {
            first = (url.absoluteString, Date())
            say("link", url.absoluteString)
        } else if let item = note.userInfo?[UIApplication.LaunchOptionsKey.shortcutItem] as? UIApplicationShortcutItem {
            first = (item.type, Date())
            say("link", item.type)
        }
    }

    private func follow(_ link: String) {
        if let (last, when) = first, last == link, Date().timeIntervalSince(when) < 3 { return }
        say("link", link)
    }

    func application(_ app: UIApplication, open url: URL, options: [UIApplication.OpenURLOptionsKey: Any] = [:]) -> Bool {
        follow(url.absoluteString)
        return true
    }

    func application(_ application: UIApplication, performActionFor item: UIApplicationShortcutItem, completionHandler: @escaping (Bool) -> Void) {
        follow(item.type)
        completionHandler(true)
    }

    @objc private func leaves() {
        say("pause")
        // A little time for the sync that this starts.
        end()
        task = UIApplication.shared.beginBackgroundTask { [weak self] in self?.end() }
        let mine = task
        DispatchQueue.main.asyncAfter(deadline: .now() + 25) { [weak self] in
            if self?.task == mine { self?.end() }
        }
    }

    private func end() {
        if task != .invalid { UIApplication.shared.endBackgroundTask(task) }
        task = .invalid
    }

    @objc private func comes() {
        end()
        dark()
        say("resume")
    }

    /// The view has the look of the app, and the window that of the system.
    func dark() {
        guard let window = glass?.window else { return }
        say("dark", "", window.traitCollection.userInterfaceStyle == .dark ? 1 : 0)
    }

    func cover(_ view: UIView) {
        glass = Glass(over: view)
        glass?.window?.addSubview(Look())
        glass?.becomeFirstResponder()
        dark()
    }

    func obey(_ what: String, _ text: String, _ a: Int, _ b: Int, _ c: Int, _ d: Int32) {
        guard let glass else { return }
        switch what {
        case "field": glass.keyboard.set(text, a, b, secret: c & 1 != 0, lines: c & 2 != 0, applied: d)
        case "keyboard":
            if a != 0 { glass.keyboard.becomeFirstResponder() } else { glass.becomeFirstResponder() }
        case "copy": UIPasteboard.general.string = text
        case "paste": pasteText()
        case "open":
            if let url = URL(string: text) { UIApplication.shared.open(url) }
        case "file":
            let sheet = UIActivityViewController(activityItems: [URL(fileURLWithPath: text)], applicationActivities: nil)
            sheet.popoverPresentationController?.sourceView = glass
            sheet.popoverPresentationController?.sourceRect = CGRect(x: glass.bounds.midX, y: glass.bounds.midY, width: 1, height: 1)
            presenter?.present(sheet, animated: true)
        case "dark": glass.window?.rootViewController?.overrideUserInterfaceStyle = a != 0 ? .dark : .light
        case "held": UIImpactFeedbackGenerator(style: .medium).impactOccurred()
        case "access":
            let picker = UIDocumentPickerViewController(forOpeningContentTypes: [.folder])
            picker.delegate = self
            presenter?.present(picker, animated: true)
        default: break
        }
    }

    func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) {
        guard let url = urls.first, url.startAccessingSecurityScopedResource() else { return }
        Folders.keep(url)
        say("folder", url.path)
    }
}

/// Is in the window only to notice that the system became dark or light.
final class Look: UIView {
    override func traitCollectionDidChange(_ old: UITraitCollection?) {
        super.traitCollectionDidChange(old)
        shell.dark()
    }
}

/// Folders of other apps that were chosen. iOS only lets the app back in with a bookmark.
enum Folders {
    private static let key = "folders"

    private static var all: [String: Data] {
        get { UserDefaults.standard.dictionary(forKey: key) as? [String: Data] ?? [:] }
        set { UserDefaults.standard.set(newValue, forKey: key) }
    }

    static func keep(_ url: URL) {
        if let mark = try? url.bookmarkData() { all[real(url.path)] = mark }
    }

    /// Opens them again, and tells the app where they are now.
    static func open() {
        for (path, mark) in all {
            var old = false
            guard let url = try? URL(resolvingBookmarkData: mark, bookmarkDataIsStale: &old), url.startAccessingSecurityScopedResource() else { continue }
            let now = real(url.path)
            if now != path {
                ape_moved(path, now)
                all[path] = nil
            }
            if old || now != path { keep(url) }
        }
    }
}

/// The path without links in it, as the app has it.
func real(_ path: String) -> String {
    guard let found = realpath(path, nil) else { return path }
    defer { free(found) }
    return String(cString: found)
}

let shell = Shell()

@_cdecl("ape_hear")
func hear(_ what: UnsafePointer<CChar>, _ text: UnsafePointer<CChar>, _ a: Int32, _ b: Int32, _ c: Int32, _ d: Int32) {
    let (what, text) = (String(cString: what), String(cString: text))
    // After the frame that this comes from.
    DispatchQueue.main.async { shell.obey(what, text, Int(a), Int(b), Int(c), d) }
}

@_cdecl("ape_view")
func cover(_ view: UnsafeMutableRawPointer) {
    let view = Unmanaged<UIView>.fromOpaque(view).takeUnretainedValue()
    DispatchQueue.main.async { shell.cover(view) }
}

func folder(_ kind: FileManager.SearchPathDirectory) -> String {
    let url = FileManager.default.urls(for: kind, in: .userDomainMask)[0]
    try? FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
    return real(url.path)
}

let documents = folder(.documentDirectory)
ape_folders(folder(.applicationSupportDirectory), folder(.cachesDirectory))
// Every update of the app moves its folder.
if let old = UserDefaults.standard.string(forKey: "documents"), old != documents { ape_moved(old, documents) }
UserDefaults.standard.set(documents, forKey: "documents")
Folders.open()
shell.watch()
ape_start(documents)
