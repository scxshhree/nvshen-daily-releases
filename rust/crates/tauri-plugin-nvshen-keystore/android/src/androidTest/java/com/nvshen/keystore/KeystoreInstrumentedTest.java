package com.nvshen.keystore;

import androidx.test.ext.junit.runners.AndroidJUnit4;
import java.nio.charset.StandardCharsets;
import java.security.GeneralSecurityException;
import java.security.KeyStore;
import java.util.Arrays;
import java.util.UUID;
import org.junit.After;
import org.junit.Test;
import org.junit.runner.RunWith;
import static org.junit.Assert.*;

/** Requires an Android device/emulator. No fake Keystore or AES provider. */
@RunWith(AndroidJUnit4.class)
public class KeystoreInstrumentedTest {
    private final String alias = "com.nvshen.credentials.test." + UUID.randomUUID();
    private final String other = "com.nvshen.credentials.test." + UUID.randomUUID();
    private static byte[] aad() { return "nvshen.credentials/android-keystore-aesgcm-v1".getBytes(StandardCharsets.US_ASCII); }
    private static KeyStore store() throws Exception { KeyStore value = KeyStore.getInstance("AndroidKeyStore"); value.load(null); return value; }
    @After public void cleanup() throws Exception {
        // Only these random instrumentation keys are removed.
        KeyStore value = store(); value.deleteEntry(alias); value.deleteEntry(other);
    }
    private interface Checked { void run() throws Exception; }
    private static void rejected(Checked action) throws Exception {
        try { action.run(); fail("Expected original Keystore authentication failure"); }
        catch (GeneralSecurityException expected) { assertEquals("Android credential authentication failed", expected.getMessage()); }
    }
    @Test public void realKeyRoundTripReopenRandomNonceAndNonexportability() throws Exception {
        byte[] raw = "fixture account/settings/caretaker 中文\0".getBytes(StandardCharsets.UTF_8);
        KeystoreCipher first = new KeystoreCipher(alias);
        byte[] input = raw.clone(), context = aad();
        byte[] one = first.encrypt(input, context);
        assertArrayEquals(new byte[input.length], input); assertArrayEquals(new byte[context.length], context);
        byte[] two = new KeystoreCipher(alias).encrypt(raw.clone(), aad());
        assertEquals(raw.length + 29, one.length); assertEquals(1, one[0]);
        assertFalse(Arrays.equals(Arrays.copyOfRange(one, 1, 13), Arrays.copyOfRange(two, 1, 13)));
        assertArrayEquals(raw, new KeystoreCipher(alias).decrypt(one.clone(), aad()));
        assertArrayEquals(raw, new KeystoreCipher(alias).decrypt(two.clone(), aad()));
        assertNull(store().getKey(alias, null).getEncoded());
    }
    @Test public void realTagNonceHeaderCiphertextAndAadTamperAllRefuseWithoutKeyReplacement() throws Exception {
        KeystoreCipher cipher = new KeystoreCipher(alias);
        byte[] sealed = cipher.encrypt("fixture".getBytes(StandardCharsets.UTF_8), aad());
        for (int position : new int[] {0, 1, 13, sealed.length - 1}) {
            byte[] changed = sealed.clone(); changed[position] ^= 1;
            rejected(() -> cipher.decrypt(changed, aad()));
        }
        byte[] wrongContext = aad(); wrongContext[0] ^= 1;
        rejected(() -> cipher.decrypt(sealed.clone(), wrongContext));
        assertArrayEquals("fixture".getBytes(StandardCharsets.UTF_8), new KeystoreCipher(alias).decrypt(sealed.clone(), aad()));
    }
    @Test public void missingOrDifferentDeviceKeyNeverGetsRecreatedByDecrypt() throws Exception {
        byte[] sealed = new KeystoreCipher(alias).encrypt(new byte[] {7, 42}, aad());
        assertFalse(store().containsAlias(other));
        rejected(() -> new KeystoreCipher(other).decrypt(sealed.clone(), aad()));
        assertFalse(store().containsAlias(other));
        new KeystoreCipher(other).encrypt(new byte[] {1}, aad());
        rejected(() -> new KeystoreCipher(other).decrypt(sealed.clone(), aad()));
        store().deleteEntry(alias);
        rejected(() -> new KeystoreCipher(alias).decrypt(sealed.clone(), aad()));
        assertFalse(store().containsAlias(alias));
    }
    @Test public void emptyAndMaximumPayloadRoundTripAndOversizeFailsBeforeKeyCreation() throws Exception {
        KeystoreCipher cipher = new KeystoreCipher(alias);
        rejected(() -> cipher.encrypt(new byte[4 * 1024 * 1024 + 1], aad()));
        assertFalse(store().containsAlias(alias));
        for (int length : new int[] {0, 4 * 1024 * 1024}) {
            byte[] raw = new byte[length]; Arrays.fill(raw, (byte) 23);
            byte[] sealed = cipher.encrypt(raw.clone(), aad());
            assertArrayEquals(raw, new KeystoreCipher(alias).decrypt(sealed, aad()));
        }
    }
}
