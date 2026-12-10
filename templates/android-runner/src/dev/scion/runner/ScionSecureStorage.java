package dev.scion.runner;

import android.content.Context;
import android.content.SharedPreferences;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;
import android.util.Base64;

import java.security.KeyStore;

import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;

/**
 * The Android backend of {@code scion_platform::SecureStorage}: values are AES-256-GCM encrypted
 * with a key that lives in the Android Keystore (never exported to the app's memory) and stored
 * in a private {@link SharedPreferences} file as Base64 {@code iv || ciphertext}. Called from
 * Rust on any thread.
 */
public final class ScionSecureStorage {
    private static final String KEYSTORE = "AndroidKeyStore";
    private static final String KEY_ALIAS = "scion.secure.v1";
    private static final String PREFS = "scion_secure";
    private static final String TRANSFORM = "AES/GCM/NoPadding";
    private static final int IV_BYTES = 12;
    private static final int TAG_BITS = 128;

    private ScionSecureStorage() {}

    private static SecretKey key() throws Exception {
        KeyStore store = KeyStore.getInstance(KEYSTORE);
        store.load(null);
        KeyStore.Entry entry = store.getEntry(KEY_ALIAS, null);
        if (entry instanceof KeyStore.SecretKeyEntry) {
            return ((KeyStore.SecretKeyEntry) entry).getSecretKey();
        }
        KeyGenerator generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE);
        generator.init(
                new KeyGenParameterSpec.Builder(
                                KEY_ALIAS,
                                KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
                        .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                        .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                        .setKeySize(256)
                        .build());
        return generator.generateKey();
    }

    private static SharedPreferences prefs(Context context) {
        return context.getApplicationContext().getSharedPreferences(PREFS, Context.MODE_PRIVATE);
    }

    /** Stores {@code value} encrypted under {@code key}; returns {@code null} or an error message. */
    public static String set(Context context, String key, byte[] value) {
        try {
            Cipher cipher = Cipher.getInstance(TRANSFORM);
            cipher.init(Cipher.ENCRYPT_MODE, key());
            byte[] iv = cipher.getIV();
            byte[] ciphertext = cipher.doFinal(value);
            byte[] record = new byte[iv.length + ciphertext.length];
            System.arraycopy(iv, 0, record, 0, iv.length);
            System.arraycopy(ciphertext, 0, record, iv.length, ciphertext.length);
            prefs(context).edit().putString(key, Base64.encodeToString(record, Base64.NO_WRAP)).apply();
            return null;
        } catch (Exception e) {
            return "Keystore set failed: " + e;
        }
    }

    /** The decrypted bytes under {@code key}, or {@code null} when absent. Throws on a corrupt record. */
    public static byte[] get(Context context, String key) throws Exception {
        String encoded = prefs(context).getString(key, null);
        if (encoded == null) {
            return null;
        }
        byte[] record = Base64.decode(encoded, Base64.NO_WRAP);
        if (record.length < IV_BYTES) {
            throw new IllegalStateException("corrupt secure record");
        }
        Cipher cipher = Cipher.getInstance(TRANSFORM);
        cipher.init(Cipher.DECRYPT_MODE, key(), new GCMParameterSpec(TAG_BITS, record, 0, IV_BYTES));
        return cipher.doFinal(record, IV_BYTES, record.length - IV_BYTES);
    }

    /** Removes {@code key}. */
    public static void delete(Context context, String key) {
        prefs(context).edit().remove(key).apply();
    }
}
