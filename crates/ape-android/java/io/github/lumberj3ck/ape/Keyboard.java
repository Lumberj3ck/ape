package io.github.lumberj3ck.ape;

import android.content.Context;
import android.text.Editable;
import android.text.InputType;
import android.text.Selection;
import android.text.SpannableStringBuilder;
import android.view.KeyEvent;
import android.view.View;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;

/**
 * An invisible field that keyboards write into.
 *
 * It holds the text around the cursor, as the app last told it. What a keyboard changes is
 * compared with what was there before, and passed on as one edit.
 */
final class Keyboard extends View {
    boolean wanted;
    private final Editable text = new SpannableStringBuilder();
    private boolean secret;
    private boolean lines;
    /** How the text was when the app last heard of it. */
    private String known = "";
    private int from;
    private int to;
    /** How many edits were sent. */
    private int edits;
    private int batch;

    Keyboard(Context context) {
        super(context);
        setFocusable(true);
        setFocusableInTouchMode(true);
        setDefaultFocusHighlightEnabled(false);
        Selection.setSelection(text, 0);
    }

    private InputMethodManager manager() {
        return getContext().getSystemService(InputMethodManager.class);
    }

    /** What is in the field of the app now. */
    void set(String now, int start, int end, boolean secret, boolean lines, int applied) {
        // More edits are on their way, and then the app will say more.
        if (applied != edits) {
            return;
        }
        boolean other = secret != this.secret || lines != this.lines;
        boolean same = now.contentEquals(text);
        if (!same) {
            BaseInputConnection.removeComposingSpans(text);
            text.replace(0, text.length(), now);
        }
        this.secret = secret;
        this.lines = lines;
        if (Selection.getSelectionStart(text) != start || Selection.getSelectionEnd(text) != end) {
            Selection.setSelection(text, Math.min(start, text.length()), Math.min(end, text.length()));
        }
        remember();
        if (!same || other) {
            manager().restartInput(this);
        }
        tell();
    }

    private void remember() {
        known = text.toString();
        from = Math.max(0, Math.min(Selection.getSelectionStart(text), Selection.getSelectionEnd(text)));
        to = Math.max(0, Math.max(Selection.getSelectionStart(text), Selection.getSelectionEnd(text)));
    }

    /** Lets the keyboard know where the cursor is. */
    private void tell() {
        manager().updateSelection(this, Selection.getSelectionStart(text), Selection.getSelectionEnd(text), BaseInputConnection.getComposingSpanStart(text), BaseInputConnection.getComposingSpanEnd(text));
    }

    /** Passes on what is different since the last time. */
    private void pass() {
        if (batch > 0) {
            return;
        }
        String now = text.toString();
        int start = Math.max(0, Math.min(Selection.getSelectionStart(text), Selection.getSelectionEnd(text)));
        int end = Math.max(0, Math.max(Selection.getSelectionStart(text), Selection.getSelectionEnd(text)));
        if (now.equals(known) && start == from && end == to) {
            return;
        }
        edits++;
        Change c = Change.between(known, from, to, now, start, end);
        Main.say("edit", c.text(), c.before(), c.after(), c.start(), c.end(), 0);
        remember();
        tell();
    }

    private void type(String what) {
        int start = Math.max(0, Selection.getSelectionStart(text));
        int end = Math.max(0, Selection.getSelectionEnd(text));
        BaseInputConnection.removeComposingSpans(text);
        text.replace(Math.min(start, end), Math.max(start, end), what);
        pass();
    }

    /** A key, of a keyboard that is attached or on the screen. */
    boolean key(KeyEvent e) {
        int code = e.getKeyCode();
        if (e.getAction() == KeyEvent.ACTION_MULTIPLE) {
            return false;
        }
        String name = switch (code) {
            case KeyEvent.KEYCODE_DEL -> "Backspace";
            case KeyEvent.KEYCODE_FORWARD_DEL -> "Delete";
            case KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> "Enter";
            case KeyEvent.KEYCODE_TAB -> "Tab";
            case KeyEvent.KEYCODE_ESCAPE -> "Escape";
            case KeyEvent.KEYCODE_DPAD_LEFT -> "ArrowLeft";
            case KeyEvent.KEYCODE_DPAD_RIGHT -> "ArrowRight";
            case KeyEvent.KEYCODE_DPAD_UP -> "ArrowUp";
            case KeyEvent.KEYCODE_DPAD_DOWN -> "ArrowDown";
            case KeyEvent.KEYCODE_MOVE_HOME -> "Home";
            case KeyEvent.KEYCODE_MOVE_END -> "End";
            case KeyEvent.KEYCODE_PAGE_UP -> "PageUp";
            case KeyEvent.KEYCODE_PAGE_DOWN -> "PageDown";
            default -> null;
        };
        int letter = e.getUnicodeChar();
        boolean control = e.isCtrlPressed() || e.isMetaPressed();
        if (name == null && !control && letter > 0) {
            if (e.getAction() == KeyEvent.ACTION_DOWN) {
                type(new String(Character.toChars(letter)));
            }
            return true;
        }
        if (name == null && (control || e.isAltPressed()) && e.getUnicodeChar(0) > 0) {
            name = new String(Character.toChars(e.getUnicodeChar(0))).toUpperCase();
        }
        if (name == null) {
            return false;
        }
        if (e.getAction() == KeyEvent.ACTION_DOWN) {
            BaseInputConnection.removeComposingSpans(text);
            Main.say("key", name, (e.isShiftPressed() ? 1 : 0) | (control ? 2 : 0) | (e.isAltPressed() ? 4 : 0), 0, 0, 0, 0);
        }
        return true;
    }

    @Override
    public boolean onCheckIsTextEditor() {
        return wanted;
    }

    @Override
    public InputConnection onCreateInputConnection(EditorInfo info) {
        if (!wanted) {
            return null;
        }
        int type = InputType.TYPE_CLASS_TEXT;
        if (secret) {
            type |= InputType.TYPE_TEXT_VARIATION_PASSWORD;
        } else if (lines) {
            type |= InputType.TYPE_TEXT_FLAG_MULTI_LINE | InputType.TYPE_TEXT_FLAG_CAP_SENTENCES | InputType.TYPE_TEXT_FLAG_AUTO_CORRECT;
        }
        info.inputType = type;
        info.imeOptions = EditorInfo.IME_FLAG_NO_FULLSCREEN | EditorInfo.IME_FLAG_NO_EXTRACT_UI | (lines ? EditorInfo.IME_ACTION_NONE : EditorInfo.IME_ACTION_DONE);
        info.initialSelStart = Selection.getSelectionStart(text);
        info.initialSelEnd = Selection.getSelectionEnd(text);
        info.initialCapsMode = 0;
        info.setInitialSurroundingText(text);
        batch = 0;
        Connection connection = new Connection();
        info.initialCapsMode = connection.getCursorCapsMode(type);
        return connection;
    }

    private final class Connection extends BaseInputConnection {
        Connection() {
            super(Keyboard.this, true);
        }

        @Override
        public Editable getEditable() {
            return text;
        }

        @Override
        public boolean beginBatchEdit() {
            batch++;
            return true;
        }

        @Override
        public boolean endBatchEdit() {
            if (batch > 0) {
                batch--;
                pass();
            }
            return batch > 0;
        }

        private boolean done(boolean result) {
            pass();
            return result;
        }

        @Override
        public boolean commitText(CharSequence what, int cursor) {
            return done(super.commitText(what, cursor));
        }

        @Override
        public boolean setComposingText(CharSequence what, int cursor) {
            return done(super.setComposingText(what, cursor));
        }

        @Override
        public boolean deleteSurroundingText(int before, int after) {
            return done(super.deleteSurroundingText(before, after));
        }

        @Override
        public boolean setSelection(int start, int end) {
            return done(super.setSelection(start, end));
        }

        @Override
        public boolean sendKeyEvent(KeyEvent e) {
            return key(e) || super.sendKeyEvent(e);
        }

        @Override
        public boolean performEditorAction(int action) {
            Main.say("key", "Enter", 0, 0, 0, 0, 0);
            return true;
        }

        @Override
        public boolean performContextMenuAction(int id) {
            int key = id == android.R.id.copy ? 'C' : id == android.R.id.cut ? 'X' : id == android.R.id.selectAll ? 'A' : 0;
            if (id == android.R.id.paste) {
                ((Main) getContext()).hear("paste", "", 0, 0, 0, 0);
            } else if (key == 'A') {
                Main.say("key", "A", 2, 0, 0, 0, 0);
            } else if (key != 0) {
                Main.say(key == 'C' ? "copy" : "cut", "");
            }
            return true;
        }
    }
}
