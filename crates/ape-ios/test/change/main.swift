// Tests Change.swift: applies what it says to the old text, and compares that with the new one.
import Foundation

func check(_ old: String, _ from: Int, _ to: Int, _ now: String, _ start: Int, _ end: Int, _ want: String? = nil, line: Int = #line) {
    let (a, b) = (Array(old.utf16), Array(now.utf16))
    let c = Change.between(a, from, to, b, start, end)
    // As the app does it, in whole characters.
    let whole = Array(old.unicodeScalars)
    let place = { (units: [UInt16], at: Int) in String(decoding: units[..<at], as: UTF16.self).unicodeScalars.count }
    let (head, tail) = (place(a, from) + c.before, place(a, to) + c.after)
    var made = String.UnicodeScalarView()
    made.append(contentsOf: whole[..<head])
    made.append(contentsOf: c.text.unicodeScalars)
    let cursor = made.count
    made.append(contentsOf: whole[tail...])
    let fits = String(made) == now && cursor + c.start == place(b, start) && cursor + c.end == place(b, end)
    if !fits || want.map({ $0 != c.text }) == true {
        print("line \(line): \(old.debugDescription) to \(now.debugDescription) gave \(c), \(String(made).debugDescription)")
        exit(1)
    }
}

check("", 0, 0, "a", 1, 1, "a")
check("Hello", 5, 5, "Hello ", 6, 6, " ")
check("aaa", 1, 1, "aaaa", 2, 2, "a")
check("teh cat", 3, 3, "the cat", 3, 3, "he")
check("one two", 0, 7, "x", 1, 1, "x")
check("a😀b", 3, 3, "ab", 1, 1, "")
check("a😀b", 3, 3, "a😁b", 3, 3, "😁")
check("a😀", 3, 3, "a😀😀", 5, 5, "😀")
check("same", 4, 4, "same", 1, 3, "")
check("a😀b", 0, 0, "a😀b", 4, 4, "")
check("line", 4, 4, "line\n", 5, 5, "\n")
print("Change: fine")
