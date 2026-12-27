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

    func testWriting() throws {
        app.launch()
        picture("1-start", after: 6)
        // “Create a vault”
        at(85, 487).tap()
        picture("2-vault", after: 4)
        app.open(URL(string: "ape://new")!)
        picture("3-new", after: 3)
        at(200, 300).tap()
        picture("4-keyboard", after: 3)
        let keyboard = app.keyboards.firstMatch
        XCTAssertTrue(keyboard.waitForExistence(timeout: 5), "no keyboard")
        app.typeText("Hello ape\nSecond linex")
        app.typeText(XCUIKeyboardKey.delete.rawValue)
        picture("5-typed")
        XCUIDevice.shared.press(.home)
        Thread.sleep(forTimeInterval: 3)
        app.activate()
        picture("6-back", after: 3)
        XCUIDevice.shared.orientation = .landscapeLeft
        picture("7-landscape", after: 3)
        XCUIDevice.shared.orientation = .portrait
        picture("8-portrait", after: 3)
    }
}
