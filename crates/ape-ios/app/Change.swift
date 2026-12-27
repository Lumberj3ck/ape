import Foundation

/// What a keyboard did to a text, as the app wants to know it: which characters around the old
/// selection were replaced with what, and the new selection as seen from the end of that. The same
/// as `Change.java` for Android.
struct Change: Equatable {
    var text = ""
    var before = 0
    var after = 0
    var start = 0
    var end = 0

    /// Characters as Rust counts them rather than units of UTF-16, and less than nothing if they
    /// are before.
    private static func count(_ text: [UInt16], _ a: Int, _ b: Int) -> Int {
        let part = text[min(a, b)..<max(a, b)]
        let count = part.count - zip(part, part.dropFirst()).filter { UTF16.isLeadSurrogate($0) && UTF16.isTrailSurrogate($1) }.count
        return a <= b ? count : -count
    }

    static func between(_ old: [UInt16], _ from: Int, _ to: Int, _ now: [UInt16], _ start: Int, _ end: Int) -> Change {
        if now == old {
            return Change(before: count(old, from, start), after: count(old, to, start), end: count(now, start, end))
        }
        let most = min(now.count, old.count)
        // The same letter could have been added at several places, and it was the one at the cursor.
        let limit = min(most, from, start)
        var head = 0
        while head < limit && now[head] == old[head] { head += 1 }
        var tail = 0
        while tail < most - head && now[now.count - 1 - tail] == old[old.count - 1 - tail] { tail += 1 }
        // Not between the halves of one character.
        if head > 0 && UTF16.isLeadSurrogate(now[head - 1]) { head -= 1 }
        if tail > 0 && UTF16.isTrailSurrogate(now[now.count - tail]) { tail -= 1 }
        let oldEnd = old.count - tail
        let newEnd = now.count - tail
        return Change(
            text: String(decoding: now[head..<newEnd], as: UTF16.self),
            before: count(old, from, head), after: count(old, to, oldEnd),
            start: count(now, newEnd, start), end: count(now, newEnd, end))
    }
}
