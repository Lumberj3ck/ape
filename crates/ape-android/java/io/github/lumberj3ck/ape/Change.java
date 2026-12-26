package io.github.lumberj3ck.ape;

/**
 * What a keyboard did to a text, as the app wants to know it: which characters around the old
 * selection were replaced with what, and the new selection as seen from the end of that.
 */
record Change(String text, int before, int after, int start, int end) {
    /** Characters rather than units of UTF-16, and less than nothing if they are before. */
    private static int count(String text, int a, int b) {
        return a <= b ? text.codePointCount(a, b) : -text.codePointCount(b, a);
    }

    static Change between(String old, int from, int to, String now, int start, int end) {
        if (now.equals(old)) {
            return new Change("", count(old, from, start), count(old, to, start), 0, count(now, start, end));
        }
        int most = Math.min(now.length(), old.length());
        // The same letter could have been added at several places, and it was the one at the cursor.
        int limit = Math.min(most, Math.min(from, start));
        int head = 0;
        while (head < limit && now.charAt(head) == old.charAt(head)) {
            head++;
        }
        int tail = 0;
        while (tail < most - head && now.charAt(now.length() - 1 - tail) == old.charAt(old.length() - 1 - tail)) {
            tail++;
        }
        // Not between the halves of one character.
        if (head > 0 && Character.isHighSurrogate(now.charAt(head - 1))) {
            head--;
        }
        if (tail > 0 && Character.isLowSurrogate(now.charAt(now.length() - tail))) {
            tail--;
        }
        int oldEnd = old.length() - tail;
        int newEnd = now.length() - tail;
        return new Change(now.substring(head, newEnd), count(old, from, head), count(old, to, oldEnd), count(now, newEnd, start), count(now, newEnd, end));
    }
}
