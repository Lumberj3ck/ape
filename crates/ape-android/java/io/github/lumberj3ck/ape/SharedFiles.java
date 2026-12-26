package io.github.lumberj3ck.ape;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.Context;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;
import java.io.File;
import java.io.FileNotFoundException;
import java.security.SecureRandom;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;

/** Lets another app read a file that the user opens with it, and no other one. */
public final class SharedFiles extends ContentProvider {
    /** The files that were opened since the start, under names nobody can guess. */
    private static final Map<String, File> OPEN = new ConcurrentHashMap<>();

    static Uri uri(Context context, File file) {
        String key = Long.toHexString(new SecureRandom().nextLong()) + Long.toHexString(new SecureRandom().nextLong());
        OPEN.put(key, file);
        return new Uri.Builder().scheme("content").authority(context.getPackageName() + ".files").appendPath(key).appendPath(file.getName()).build();
    }

    private static File file(Uri uri) {
        return uri.getPathSegments().isEmpty() ? null : OPEN.get(uri.getPathSegments().get(0));
    }

    @Override
    public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        File file = file(uri);
        if (file == null || !"r".equals(mode)) {
            throw new FileNotFoundException();
        }
        return ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY);
    }

    @Override
    public Cursor query(Uri uri, String[] columns, String where, String[] values, String order) {
        File file = file(uri);
        MatrixCursor rows = new MatrixCursor(new String[] {OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE});
        if (file != null) {
            rows.addRow(new Object[] {file.getName(), file.length()});
        }
        return rows;
    }

    @Override
    public boolean onCreate() {
        return true;
    }

    @Override
    public String getType(Uri uri) {
        return null;
    }

    @Override
    public Uri insert(Uri uri, ContentValues values) {
        return null;
    }

    @Override
    public int delete(Uri uri, String where, String[] values) {
        return 0;
    }

    @Override
    public int update(Uri uri, ContentValues values, String where, String[] more) {
        return 0;
    }
}
