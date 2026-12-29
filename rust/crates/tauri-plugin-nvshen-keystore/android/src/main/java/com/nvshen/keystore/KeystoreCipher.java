package com.nvshen.keystore;

import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;
import java.nio.charset.StandardCharsets;
import java.security.GeneralSecurityException;
import java.security.Key;
import java.security.KeyStore;
import java.util.Arrays;
import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;

/** Application-scoped AndroidKeyStore owner; no Activity, password strings or
 * exported key bytes are retained. The original Rust API owns file publication. */
public final class KeystoreCipher {
    private static final String PROVIDER = "AndroidKeyStore";
    private static final String TRANSFORM = "AES/GCM/NoPadding";
    private static final String ALIAS = "com.nvshen.credentials.aesgcm.v1";
    private static final Object KEY_LOCK = new Object();
    private static final int MAX = 4 * 1024 * 1024;
    private static final int IV = 12;
    private static final int TAG = 16;
    private static final int OVERHEAD = 1 + IV + TAG;
    private static final byte[] AAD = "nvshen.credentials/android-keystore-aesgcm-v1".getBytes(StandardCharsets.US_ASCII);
    private final String alias;

    public KeystoreCipher() { alias = ALIAS; }
    // Package-scoped instrumentation fixture uses its own random alias only.
    KeystoreCipher(String testAlias) {
        if (testAlias == null || !testAlias.startsWith("com.nvshen.credentials.test.") || testAlias.length() > 180) {
            throw new IllegalArgumentException("Invalid instrumentation alias");
        }
        alias = testAlias;
    }
    private static GeneralSecurityException failure() {
        return new GeneralSecurityException("Android credential authentication failed");
    }
    private SecretKey key(boolean create) throws GeneralSecurityException {
        synchronized (KEY_LOCK) {
            try {
                KeyStore store = KeyStore.getInstance(PROVIDER);
                store.load(null);
                if (!store.containsAlias(alias)) {
                    if (!create) throw failure();
                    KeyGenerator generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, PROVIDER);
                    generator.init(new KeyGenParameterSpec.Builder(alias,
                        KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
                        .setKeySize(256)
                        .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                        .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                        .setRandomizedEncryptionRequired(true)
                        .setUserAuthenticationRequired(false)
                        .build());
                    generator.generateKey();
                }
                Key value = store.getKey(alias, null);
                if (!(value instanceof SecretKey) || !KeyProperties.KEY_ALGORITHM_AES.equals(value.getAlgorithm())) throw failure();
                byte[] exported = value.getEncoded();
                if (exported != null) { Arrays.fill(exported, (byte) 0); throw failure(); }
                return (SecretKey) value;
            } catch (GeneralSecurityException error) {
                throw failure();
            } catch (java.io.IOException error) {
                throw failure();
            }
        }
    }
    private static void context(byte[] aad) throws GeneralSecurityException {
        if (aad == null || !Arrays.equals(aad, AAD)) throw failure();
    }
    /** Input buffers are dedicated JNI copies and are wiped before return. */
    public byte[] encrypt(byte[] plaintext, byte[] aad) throws GeneralSecurityException {
        byte[] encrypted = null;
        byte[] nonce = null;
        try {
            if (plaintext == null || plaintext.length > MAX) throw failure();
            context(aad);
            Cipher cipher = Cipher.getInstance(TRANSFORM);
            // AndroidKeyStore generates an unpredictable IV and rejects caller
            // chosen encryption IVs for this randomized-encryption key.
            cipher.init(Cipher.ENCRYPT_MODE, key(true));
            nonce = cipher.getIV();
            if (nonce == null || nonce.length != IV || cipher.getParameters().getParameterSpec(GCMParameterSpec.class).getTLen() != TAG * 8) throw failure();
            cipher.updateAAD(aad);
            encrypted = cipher.doFinal(plaintext);
            if (encrypted.length != plaintext.length + TAG) throw failure();
            byte[] sealed = new byte[plaintext.length + OVERHEAD];
            sealed[0] = 1;
            System.arraycopy(nonce, 0, sealed, 1, IV);
            System.arraycopy(encrypted, 0, sealed, 1 + IV, encrypted.length);
            return sealed;
        } catch (GeneralSecurityException | RuntimeException error) {
            throw failure();
        } finally {
            if (plaintext != null) Arrays.fill(plaintext, (byte) 0);
            if (aad != null) Arrays.fill(aad, (byte) 0);
            if (encrypted != null) Arrays.fill(encrypted, (byte) 0);
            if (nonce != null) Arrays.fill(nonce, (byte) 0);
        }
    }
    /** Decrypt never creates, deletes or replaces a key, including on AEAD
     * failure, restore to another device, app reinstall or missing alias. */
    public byte[] decrypt(byte[] sealed, byte[] aad) throws GeneralSecurityException {
        byte[] nonce = null;
        try {
            if (sealed == null || sealed.length < OVERHEAD || sealed.length > MAX + OVERHEAD || sealed[0] != 1) throw failure();
            context(aad);
            nonce = Arrays.copyOfRange(sealed, 1, 1 + IV);
            Cipher cipher = Cipher.getInstance(TRANSFORM);
            cipher.init(Cipher.DECRYPT_MODE, key(false), new GCMParameterSpec(TAG * 8, nonce));
            cipher.updateAAD(aad);
            byte[] plaintext = cipher.doFinal(sealed, 1 + IV, sealed.length - 1 - IV);
            if (plaintext.length > MAX || plaintext.length + OVERHEAD != sealed.length) {
                Arrays.fill(plaintext, (byte) 0);
                throw failure();
            }
            return plaintext;
        } catch (GeneralSecurityException | RuntimeException error) {
            throw failure();
        } finally {
            if (sealed != null) Arrays.fill(sealed, (byte) 0);
            if (aad != null) Arrays.fill(aad, (byte) 0);
            if (nonce != null) Arrays.fill(nonce, (byte) 0);
        }
    }
}
