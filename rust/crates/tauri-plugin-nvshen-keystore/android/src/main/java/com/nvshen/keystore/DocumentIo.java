package com.nvshen.keystore;

import android.content.ContentResolver;
import android.content.Context;
import android.database.Cursor;
import android.net.Uri;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;
import android.system.Os;
import android.system.OsConstants;
import android.system.StructStat;
import java.io.IOException;

/** Native-only document descriptors. Package bytes and passwords stay in Rust. */
public final class DocumentIo {
    private final ContentResolver resolver;
    public DocumentIo(Context context) {
        Context application = context.getApplicationContext();
        resolver = (application == null ? context : application).getContentResolver();
    }

    private static IOException failure() {
        // Provider messages may contain local names/URIs. Never retain the
        // exception cause, log it, or send its text through JNI.
        return new IOException("Migration document operation failed");
    }

    private static Uri content(String value) throws IOException {
        if (value == null || value.length() > 8192 || value.indexOf('#') >= 0) throw failure();
        for (int at = 0; at < value.length(); at++) if (Character.isISOControl(value.charAt(at))) throw failure();
        Uri uri = Uri.parse(value);
        String authority = uri.getAuthority();
        if (!"content".equals(uri.getScheme()) || authority == null || authority.isEmpty()) throw failure();
        for (int at = 0; at < authority.length(); at++) {
            char current = authority.charAt(at);
            if (!(current >= 'a' && current <= 'z') && !(current >= 'A' && current <= 'Z') &&
                !(current >= '0' && current <= '9') && current != '.' && current != '_' && current != '-') throw failure();
        }
        return uri;
    }

    public int openReadContent(String uri) throws IOException {
        Uri selected = content(uri);
        try (ParcelFileDescriptor descriptor = resolver.openFileDescriptor(selected, "r")) {
            if (descriptor == null) throw failure();
            return descriptor.detachFd();
        } catch (Exception ignored) { throw failure(); }
    }

    public String displayName(String uri) throws IOException {
        Uri selected = content(uri);
        String column = OpenableColumns.DISPLAY_NAME;
        try (Cursor cursor = resolver.query(selected, new String[] { column }, null, null, null)) {
            if (cursor == null || !cursor.moveToFirst()) throw failure();
            int index = cursor.getColumnIndex(column);
            if (index < 0) throw failure();
            String name = cursor.getString(index);
            if (name == null || name.isEmpty() || name.length() > 255 ||
                name.indexOf('/') >= 0 || name.indexOf('\\') >= 0 || cursor.moveToNext()) throw failure();
            for (int at = 0; at < name.length(); at++) if (Character.isISOControl(name.charAt(at))) throw failure();
            return name;
        } catch (Exception ignored) { throw failure(); }
    }

    public ParcelFileDescriptor openNewContent(String uri) throws IOException {
        Uri selected = content(uri);
        // "rw" does not request truncation. "w"/"wt" could erase an existing
        // provider document before its size has been inspected.
        ParcelFileDescriptor descriptor = null;
        try {
            descriptor = resolver.openFileDescriptor(selected, "rw");
            if (descriptor == null) throw failure();
            StructStat metadata = Os.fstat(descriptor.getFileDescriptor());
            if (!OsConstants.S_ISREG(metadata.st_mode) || metadata.st_size != 0) throw failure();
            return descriptor;
        } catch (Exception ignored) {
            if (descriptor != null) {
                try { descriptor.close(); } catch (Exception closeIgnored) {}
            }
            throw failure();
        }
    }
}
