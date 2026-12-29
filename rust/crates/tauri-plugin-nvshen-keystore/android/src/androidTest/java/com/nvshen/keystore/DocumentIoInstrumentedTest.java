package com.nvshen.keystore;

import android.content.ContentResolver;
import android.content.Context;
import android.database.Cursor;
import android.net.Uri;
import android.os.ParcelFileDescriptor;
import android.os.SystemClock;
import androidx.test.ext.junit.runners.AndroidJUnit4;
import androidx.test.platform.app.InstrumentationRegistry;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.util.ArrayList;
import java.util.List;
import java.util.UUID;
import org.junit.After;
import org.junit.Test;
import org.junit.runner.RunWith;
import static org.junit.Assert.*;

/** Android ContentResolver/PFD/Os checks, never a file:// substitution. */
@RunWith(AndroidJUnit4.class)
public final class DocumentIoInstrumentedTest {
    private final Context context = InstrumentationRegistry.getInstrumentation().getContext();
    private final ContentResolver resolver = context.getContentResolver();
    private final DocumentIo documents = new DocumentIo(context);
    private final List<Uri> created = new ArrayList<>();
    private Uri fresh() {
        Uri uri = Uri.parse("content://" + MigrationDocumentProvider.AUTHORITY + "/" + UUID.randomUUID() + ".bin");
        created.add(uri);
        return uri;
    }
    @After public void cleanup() { for (Uri uri : created) resolver.delete(uri, null, null); }
    private interface Checked { void run() throws Exception; }
    private static void rejected(Checked action) throws Exception {
        try { action.run(); fail("Expected document operation rejection"); }
        catch (IOException expected) { assertEquals("Migration document operation failed", expected.getMessage()); }
    }
    private byte[] read(Uri uri) throws Exception {
        try (InputStream input = new ParcelFileDescriptor.AutoCloseInputStream(ParcelFileDescriptor.adoptFd(documents.openReadContent(uri.toString())))) {
            ByteArrayOutputStream output = new ByteArrayOutputStream();
            byte[] bytes = new byte[16]; int count;
            while ((count = input.read(bytes)) >= 0) output.write(bytes, 0, count);
            return output.toByteArray();
        }
    }

    private String closeStatus(Uri uri) {
        Uri selected = uri.buildUpon().appendQueryParameter("status", "true").build();
        try (Cursor cursor = resolver.query(selected, null, null, null, null)) {
            assertNotNull(cursor);
            assertTrue(cursor.moveToFirst());
            return cursor.getString(0);
        }
    }

    private void awaitCloseStatus(Uri uri, String expected) {
        long deadline = SystemClock.elapsedRealtime() + 2000;
        String status;
        while ("pending".equals(status = closeStatus(uri)) && SystemClock.elapsedRealtime() < deadline) {
            SystemClock.sleep(10);
        }
        assertEquals(expected, status);
    }

    @Test public void nativeContentResolverDescriptorRoundTripAndExistingBytesPreserved() throws Exception {
        Uri uri = fresh();
        byte[] sealed = new byte[] {78, 86, 84, 82, 0, 1, (byte) 255, 42};
        try (ParcelFileDescriptor.AutoCloseOutputStream output = new ParcelFileDescriptor.AutoCloseOutputStream(documents.openNewContent(uri.toString()))) {
            output.write(sealed); output.flush(); output.getFD().sync();
        }
        assertArrayEquals(sealed, read(uri));
        rejected(() -> documents.openNewContent(uri.toString()));
        assertArrayEquals(sealed, read(uri));
    }

    @Test public void emptyReadRemainsEmptyAndDescriptorsCloseIndependently() throws Exception {
        Uri uri = fresh();
        try (ParcelFileDescriptor selected = documents.openNewContent(uri.toString())) { assertNotNull(selected); }
        assertArrayEquals(new byte[0], read(uri));
        try (ParcelFileDescriptor first = ParcelFileDescriptor.adoptFd(documents.openReadContent(uri.toString()));
             ParcelFileDescriptor second = ParcelFileDescriptor.adoptFd(documents.openReadContent(uri.toString()))) {
            assertTrue(first.getFd() >= 0); assertTrue(second.getFd() >= 0); assertNotEquals(first.getFd(), second.getFd());
        }
    }

    @Test public void providerIsNotNotifiedBeforeDuplicateFinishesWriting() throws Exception {
        Uri uri = fresh().buildUpon().appendQueryParameter("reliable", "true").build();
        byte[] payload = new byte[] {1, 2, 3};
        try (ParcelFileDescriptor selected = documents.openNewContent(uri.toString())) {
            assertTrue(selected.canDetectErrors());
            try (ParcelFileDescriptor.AutoCloseOutputStream output = new ParcelFileDescriptor.AutoCloseOutputStream(
                ParcelFileDescriptor.dup(selected.getFileDescriptor())
            )) {
                output.write(payload);
                output.flush();
                output.getFD().sync();
            }
            assertEquals("pending", closeStatus(uri));
            selected.checkError();
        }
        awaitCloseStatus(uri, "complete");
        assertArrayEquals(payload, read(uri));
    }

    @Test public void providerCanDistinguishFailedWriteFromSuccessfulClose() throws Exception {
        Uri uri = fresh().buildUpon().appendQueryParameter("reliable", "true").build();
        try (ParcelFileDescriptor selected = documents.openNewContent(uri.toString())) {
            assertTrue(selected.canDetectErrors());
            selected.closeWithError("Migration document write failed");
        }
        awaitCloseStatus(uri, "error");
    }

    @Test public void filesystemUrisAndTraversalAuthoritiesRefuseBeforeOpening() throws Exception {
        for (String uri : new String[] {"file:///data/private.bin", "/data/private.bin", "C:\\private.bin", "content:///file", "content://provider@other/file", "content://provider/file#fragment"}) {
            rejected(() -> documents.openReadContent(uri));
            rejected(() -> documents.openNewContent(uri));
            rejected(() -> documents.displayName(uri));
        }
    }

    @Test public void selectedAccountNameComesFromOneValidProviderRow() throws Exception {
        Uri uri = fresh();
        assertEquals("account_list.json", documents.displayName(uri + "?display=valid"));
        rejected(() -> documents.displayName(uri.toString()));
        rejected(() -> documents.displayName(uri + "?display=path"));
        rejected(() -> documents.displayName(uri + "?display=multiple"));
    }

    @Test public void unresolvableProviderProducesFixedErrorWithoutDisclosingUri() throws Exception {
        rejected(() -> documents.openReadContent("content://com.nvshen.missing.document.provider/secret-name"));
        rejected(() -> documents.openNewContent("content://com.nvshen.missing.document.provider/secret-name"));
    }
}
