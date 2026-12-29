package com.nvshen.keystore;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.Handler;
import android.os.Looper;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;
import java.io.File;
import java.io.FileNotFoundException;
import java.io.IOException;
import java.util.concurrent.ConcurrentHashMap;

/** Instrumentation-only real ContentResolver provider; no application data. */
public final class MigrationDocumentProvider extends ContentProvider {
    static final String AUTHORITY = "com.nvshen.keystore.migration.test.documents";
    private final ConcurrentHashMap<String, String> closeStatuses = new ConcurrentHashMap<>();
    @Override public boolean onCreate() { return true; }
    private File file(Uri uri) throws FileNotFoundException {
        String name = uri.getLastPathSegment();
        if (name == null || !name.matches("[a-f0-9-]{36}\\.bin")) throw new FileNotFoundException("Test document name invalid");
        File directory = new File(getContext().getCacheDir(), "migration-document-tests");
        if (!directory.isDirectory() && !directory.mkdir()) throw new FileNotFoundException("Test document directory unavailable");
        return new File(directory, name);
    }
    @Override public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        int flags;
        if ("r".equals(mode)) flags = ParcelFileDescriptor.MODE_READ_ONLY;
        else if ("rw".equals(mode)) flags = ParcelFileDescriptor.MODE_READ_WRITE | ParcelFileDescriptor.MODE_CREATE;
        else throw new FileNotFoundException("Only nontruncating test mode permitted");
        if ("rw".equals(mode) && "true".equals(uri.getQueryParameter("reliable"))) {
            String key = uri.getLastPathSegment();
            try {
                return ParcelFileDescriptor.open(file(uri), flags, new Handler(Looper.getMainLooper()),
                    error -> closeStatuses.put(key, error == null ? "complete" : "error"));
            } catch (IOException failed) {
                throw new FileNotFoundException("Reliable test document unavailable");
            }
        }
        return ParcelFileDescriptor.open(file(uri), flags);
    }
    @Override public String getType(Uri uri) { return "application/octet-stream"; }
    @Override public Cursor query(Uri uri, String[] projection, String selection, String[] args, String order) {
        if ("true".equals(uri.getQueryParameter("status"))) {
            MatrixCursor result = new MatrixCursor(new String[] { "close_status" });
            result.addRow(new Object[] { closeStatuses.getOrDefault(uri.getLastPathSegment(), "pending") });
            return result;
        }
        String fixture = uri.getQueryParameter("display");
        if (fixture == null) return null;
        MatrixCursor result = new MatrixCursor(new String[] { OpenableColumns.DISPLAY_NAME });
        switch (fixture) {
            case "valid": result.addRow(new Object[] { "account_list.json" }); break;
            case "path": result.addRow(new Object[] { "../account_list.json" }); break;
            case "multiple":
                result.addRow(new Object[] { "account_list.json" });
                result.addRow(new Object[] { "another.json" });
                break;
            default: break;
        }
        return result;
    }
    @Override public Uri insert(Uri uri, ContentValues values) { throw new UnsupportedOperationException(); }
    @Override public int update(Uri uri, ContentValues values, String selection, String[] args) { throw new UnsupportedOperationException(); }
    @Override public int delete(Uri uri, String selection, String[] args) {
        try {
            closeStatuses.remove(uri.getLastPathSegment());
            return file(uri).delete() ? 1 : 0;
        }
        catch (FileNotFoundException invalid) { return 0; }
    }
}
