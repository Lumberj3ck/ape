import XCTest

/// Uses the app as a finger does, and takes pictures. What it wrote is checked by `try-iphone.sh`.
final class ApeTest: XCTestCase {
    private let app = XCUIApplication(bundleIdentifier: "io.github.lumberj3ck.ape")

    private func picture(_ name: String, after seconds: Double = 2) {
        Thread.sleep(forTimeInterval: seconds)
        let picture = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        picture.name = name
        picture.lifetime = .keepAlways
        add(picture)
        XCTAssertEqual(app.state, .runningForeground, name)
    }

    /// In points from the top left. The app draws everything itself, so there are no names to look for.
    private func at(_ x: Double, _ y: Double) -> XCUICoordinate {
        app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: x, dy: y))
    }

    /// Taps the keys on the screen. It takes less than a second for each of them, but the keyboard of a
    /// virtual phone can stop for a minute. What was typed then comes long after the test went on.
    private func press(_ text: String) {
        let keyboard = app.keyboards.firstMatch
        for letter in text {
            let start = Date()
            defer {
                let seconds = Date().timeIntervalSince(start)
                if seconds > 6 { XCTFail("the keyboard was too slow: \(Int(seconds)) seconds for a letter") }
            }
            switch letter {
            case " ": keyboard.keys["space"].tap()
            case "\n":
                // It is called after what it does, which for a name is to finish it.
                let more = keyboard.buttons["Return"]
                (more.exists ? more : keyboard.buttons["Done"]).tap()
                // The keys change to large letters now, and must not do that between looking and tapping.
                Thread.sleep(forTimeInterval: 1)
            default:
                let small = keyboard.keys[String(letter)]
                (small.exists ? small : keyboard.keys[letter.uppercased()]).tap()
            }
        }
    }

    func testWriting() throws {
        app.activate()
        picture("1-start")
        // “Choose a folder”
        at(85, 605).tap()
        picture("1-folders", after: 5)
        // A menu like this is pulled down to close it.
        at(200, 90).press(forDuration: 0.1, thenDragTo: at(200, 800))
        picture("1-closed", after: 3)
        // “Create a vault”
        at(85, 487).tap()
        picture("2-vault", after: 4)
        XCUIDevice.shared.system.open(URL(string: "ape://new")!)
        let ask = XCUIApplication(bundleIdentifier: "com.apple.springboard").buttons["Open"]
        if ask.waitForExistence(timeout: 3) { ask.tap() }
        picture("3-new", after: 3)
        at(200, 300).tap()
        picture("4-keyboard", after: 3)
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5), "no keyboard")
        // A new keyboard first explains itself.
        if app.buttons["Continue"].exists { app.buttons["Continue"].tap() }
        // The large letters come from the keyboard, which knows where a sentence starts.
        press("hello ape\nsecond linex")
        app.keyboards.keys["delete"].tap()
        picture("5-typed")
        XCUIDevice.shared.press(.home)
        // On a slow computer it takes a while to leave, and what opens the app before that is lost.
        let left = NSPredicate { [app] _, _ in app.state != .runningForeground }
        wait(for: [expectation(for: left, evaluatedWith: nil)], timeout: 60)
        Thread.sleep(forTimeInterval: 3)
        for _ in 1...3 {
            app.activate()
            Thread.sleep(forTimeInterval: 5)
            if app.state == .runningForeground { break }
        }
        XCTAssertTrue(app.wait(for: .runningForeground, timeout: 60))
        picture("6-back", after: 3)
        XCUIDevice.shared.orientation = .landscapeLeft
        picture("7-landscape", after: 3)
        XCUIDevice.shared.orientation = .portrait
        picture("8-portrait", after: 3)
        at(25, 87).tap()
        picture("8-side", after: 1)
        at(380, 500).tap()
        // The button for a new note, which starts in its name. Return goes on to the text, whose first
        // letter is a large one.
        at(201, 812).tap()
        Thread.sleep(forTimeInterval: 3)
        press("garden\nthird")
        picture("9-new")
        at(25, 87).tap()
        picture("9-side-first", after: 0.2)
        picture("9-side")
    }
}
