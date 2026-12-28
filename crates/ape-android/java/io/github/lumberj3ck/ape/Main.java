package io.github.lumberj3ck.ape;

import android.app.Activity;
import android.app.NativeActivity;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.content.res.Configuration;
import android.graphics.Insets;
import android.net.Uri;
import android.os.Bundle;
import android.os.Environment;
import android.os.Process;
import android.provider.OpenableColumns;
import android.provider.Settings;
import android.view.HapticFeedbackConstants;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.inputmethod.InputMethodManager;
import android.webkit.MimeTypeMap;
import android.widget.Toast;
import java.io.File;
import java.io.InputStream;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;

/** The window. The app draws everything in it, and this passes on what Android has to say. */
public final class Main extends NativeActivity {
    static {
        System.loadLibrary("ape");
    }

    static native void say(String what, String text, int a, int b, int c, int d, int e);

    static void say(String what, String text) {
        say(what, text, 0, 0, 0, 0, 0);
    }

    private Keyboard keyboard;
    private boolean asking;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        // Touches and keys come through this class, which knows more about them.
        getWindow().takeInputQueue(null);
        getWindow().setDecorFitsSystemWindows(false);
        keyboard = new Keyboard(this);
        addContentView(keyboard, new android.view.ViewGroup.LayoutParams(1, 1));
        keyboard.requestFocus();
        View all = getWindow().getDecorView();
        all.setOnApplyWindowInsetsListener((view, insets) -> {
            Insets i = insets.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout() | WindowInsets.Type.ime());
            say("edges", "", i.left, i.top, i.right, i.bottom, insets.isVisible(WindowInsets.Type.ime()) ? 1 : 0);
            return insets;
        });
        dark(getResources().getConfiguration());
        if (state == null) {
            hearIntent(getIntent());
        }
    }

    private static void dark(Configuration c) {
        say("dark", "", (c.uiMode & Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES ? 1 : 0, 0, 0, 0, 0);
    }

    @Override
    public void onConfigurationChanged(Configuration c) {
        super.onConfigurationChanged(c);
        dark(c);
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        hearIntent(intent);
    }

    @Override
    protected void onPause() {
        // Comes back once everything is saved.
        say("pause", "");
        super.onPause();
    }

    @Override
    protected void onResume() {
        super.onResume();
        say("resume", "");
        if (asking) {
            asking = false;
            say("access", "", Environment.isExternalStorageManager() ? 1 : 0, 0, 0, 0, 0);
        }
    }

    /**
     * Ends the process along with the window. The part of the app that draws cannot start a second time in
     * the same process, nor does it end by itself. Android would wait for it, and show nothing but the logo.
     */
    @Override
    protected void onDestroy() {
        Process.killProcess(Process.myPid());
        super.onDestroy();
    }

    /** Links, and what other apps share. */
    @SuppressWarnings("deprecation") // What replaces it is only there since Android 13.
    private void hearIntent(Intent intent) {
        if (intent == null) {
            return;
        }
        if (Intent.ACTION_VIEW.equals(intent.getAction()) && intent.getData() != null) {
            say("link", intent.getDataString());
        } else if (Intent.ACTION_SEND.equals(intent.getAction())) {
            Uri file = intent.getParcelableExtra(Intent.EXTRA_STREAM);
            String text = intent.getStringExtra(Intent.EXTRA_TEXT);
            if (file != null) {
                new Thread(() -> take(file)).start();
            } else if (text != null) {
                say("share", text);
            }
        }
    }

    /** Copies a shared file to where the app can read it. */
    private void take(Uri uri) {
        // Files of this app itself are not for sharing with it.
        if (!"content".equals(uri.getScheme())) {
            return;
        }
        String name = null;
        try (var row = getContentResolver().query(uri, new String[] {OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (row != null && row.moveToFirst()) {
                name = row.getString(0);
            }
        } catch (RuntimeException e) {
            // The name is not that important.
        }
        name = name == null ? "Shared" : new File(name).getName().replaceAll("[\\\\:*?\"<>|\\[\\]#^]", " ").trim();
        if (name.isEmpty() || name.startsWith(".")) {
            name = "Shared " + name;
        }
        File to = new File(new File(getCacheDir(), "shared"), name);
        to.getParentFile().mkdirs();
        try (InputStream in = getContentResolver().openInputStream(uri)) {
            Files.copy(in, to.toPath(), StandardCopyOption.REPLACE_EXISTING);
            say("file", to.getPath());
        } catch (Exception e) {
            runOnUiThread(() -> Toast.makeText(this, "Could not read what was shared", Toast.LENGTH_LONG).show());
        }
    }

    @Override
    public boolean dispatchTouchEvent(MotionEvent e) {
        int action = e.getActionMasked();
        if (action == MotionEvent.ACTION_MOVE || action == MotionEvent.ACTION_CANCEL) {
            for (int i = 0; i < e.getPointerCount(); i++) {
                touch(e, i, action == MotionEvent.ACTION_MOVE ? 1 : 3);
            }
        } else if (action == MotionEvent.ACTION_DOWN || action == MotionEvent.ACTION_POINTER_DOWN) {
            touch(e, e.getActionIndex(), 0);
        } else if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_POINTER_UP) {
            touch(e, e.getActionIndex(), 2);
        }
        return true;
    }

    private static void touch(MotionEvent e, int i, int phase) {
        say("touch", "", e.getPointerId(i), phase, Math.round(e.getX(i)), Math.round(e.getY(i)), 0);
    }

    @Override
    public boolean dispatchKeyEvent(KeyEvent e) {
        int code = e.getKeyCode();
        if (code == KeyEvent.KEYCODE_BACK) {
            if (e.getAction() == KeyEvent.ACTION_UP && !e.isCanceled()) {
                say("back", "");
            }
            return true;
        }
        if (e.isSystem() || code == KeyEvent.KEYCODE_VOLUME_UP || code == KeyEvent.KEYCODE_VOLUME_DOWN) {
            return super.dispatchKeyEvent(e);
        }
        return keyboard.key(e) || super.dispatchKeyEvent(e);
    }

    /** What the app asks for. It comes from a thread of its own. */
    @SuppressWarnings("unused")
    void hear(String what, String text, int a, int b, int c, int d) {
        runOnUiThread(() -> {
            try {
                obey(what, text, a, b, c, d);
            } catch (RuntimeException e) {
                Toast.makeText(this, "That did not work: " + e.getMessage(), Toast.LENGTH_LONG).show();
            }
        });
    }

    private void obey(String what, String text, int a, int b, int c, int d) {
        ClipboardManager clipboard = getSystemService(ClipboardManager.class);
        switch (what) {
            case "field" -> keyboard.set(text, a, b, (c & 1) != 0, (c & 2) != 0, d);
            case "keyboard" -> {
                InputMethodManager manager = getSystemService(InputMethodManager.class);
                keyboard.wanted = a != 0;
                if (a != 0) {
                    keyboard.requestFocus();
                    manager.restartInput(keyboard);
                    manager.showSoftInput(keyboard, 0);
                } else {
                    manager.hideSoftInputFromWindow(keyboard.getWindowToken(), 0);
                }
            }
            case "copy" -> clipboard.setPrimaryClip(ClipData.newPlainText("Ape", text));
            case "paste" -> {
                ClipData clip = clipboard.getPrimaryClip();
                if (clip != null && clip.getItemCount() > 0) {
                    say("paste", clip.getItemAt(0).coerceToText(this).toString());
                }
            }
            case "open" -> startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse(text)));
            case "file" -> {
                Uri uri = SharedFiles.uri(this, new File(text));
                String end = MimeTypeMap.getFileExtensionFromUrl(uri.toString());
                String type = MimeTypeMap.getSingleton().getMimeTypeFromExtension(end == null ? "" : end.toLowerCase());
                Intent intent = new Intent(Intent.ACTION_VIEW).setDataAndType(uri, type == null ? "application/octet-stream" : type);
                startActivity(Intent.createChooser(intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION), null));
            }
            case "dark" -> {
                int light = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
                getWindow().getInsetsController().setSystemBarsAppearance(a != 0 ? 0 : light, light);
            }
            case "leave" -> moveTaskToBack(true);
            case "held" -> getWindow().getDecorView().performHapticFeedback(HapticFeedbackConstants.LONG_PRESS);
            case "access" -> {
                if (Environment.isExternalStorageManager()) {
                    say("access", "", 1, 0, 0, 0, 0);
                } else {
                    asking = true;
                    startActivity(new Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, Uri.parse("package:" + getPackageName())));
                }
            }
            default -> { }
        }
    }
}
