package dev.scion.runner;

import android.content.Context;
import android.content.SharedPreferences;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;
import android.util.Base64;

import java.nio.charset.StandardCharsets;
import java.security.Key;
import java.security.KeyStore;
import java.util.Enumeration;
import java.util.UUID;

import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;

/**
 * The Android backend of {@code scion_platform::SecureStorage}: values are AES-256-GCM encrypted
 * with a key that lives in the Android Keystore (never exported to the app's memory) and stored
 * in a private {@link SharedPreferences} file. Called from Rust on any thread.
 *
 * <p>A backup can bring that file to another phone, or back after the app was installed again, and the
 * key is never with it. So every record names the key it needs, and each installation makes a key with a
 * name of its own: {@code <key id>:<Base64 of iv || ciphertext>}. A record whose key is not here was left
 * behind. It is not deleted, because it is an answer: {@link #leftBehind} gives it until the app stores the
 * value again. Records without a key id are from before there were any.
 */
public final class ScionSecureStorage {
    private static final String KEYSTORE = "AndroidKeyStore";
    /** The key of the records without an id. It is never made again: they would seem readable. */
    private static final String FIRST_ALIAS = "scion.secure.v1";
    /** Followed by the id. */
    private static final String ALIAS = "scion.secure.v2.";
    private static final String PREFS = "scion_secure";
    private static final String TRANSFORM = "AES/GCM/NoPadding";
    private static final int IV_BYTES = 12;
    private static final int TAG_BITS = 128;

    private ScionSecureStorage() {}

    private static KeyStore keystore() throws Exception {
        KeyStore store = KeyStore.getInstance(KEYSTORE);
        store.load(null);
        return store;
    }

    /** The id of this installation's key, which is made the first time. */
    private static synchronized String keyId() throws Exception {
        Enumeration<String> aliases = keystore().aliases();
        while (aliases.hasMoreElements()) {
            String alias = aliases.nextElement();
            if (alias.startsWith(ALIAS)) return alias.substring(ALIAS.length());
        }
        String id = UUID.randomUUID().toString();
        KeyGenerator generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE);
        generator.init(
                new KeyGenParameterSpec.Builder(
                                ALIAS + id,
                                KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
                        .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                        .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                        .setKeySize(256)
                        .build());
        generator.generateKey();
        return id;
    }

    /**
     * The key {@code record} was encrypted with, or {@code null} when it is not in this Keystore.
     *
     * <p>{@code getKey} throws when the Keystore cannot say now. {@code containsAlias} answers no to that,
     * which would call a good value lost.
     */
    private static Key keyOf(String record) throws Exception {
        int colon = record.indexOf(':');
        return keystore().getKey(colon < 0 ? FIRST_ALIAS : ALIAS + record.substring(0, colon), null);
    }

    private static SharedPreferences prefs(Context context) {
        return context.getApplicationContext().getSharedPreferences(PREFS, Context.MODE_PRIVATE);
    }

    /** Stores {@code value} encrypted under {@code key}; returns {@code null} or an error message. */
    public static String set(Context context, String key, byte[] value) {
        try {
            String id = keyId();
            Cipher cipher = Cipher.getInstance(TRANSFORM);
            cipher.init(Cipher.ENCRYPT_MODE, keystore().getKey(ALIAS + id, null));
            // Its name is sealed with it, so nobody can swap two values in the file.
            cipher.updateAAD(key.getBytes(StandardCharsets.UTF_8));
            byte[] iv = cipher.getIV();
            byte[] ciphertext = cipher.doFinal(value);
            byte[] record = new byte[iv.length + ciphertext.length];
            System.arraycopy(iv, 0, record, 0, iv.length);
            System.arraycopy(ciphertext, 0, record, iv.length, ciphertext.length);
            if (!write(context, key, id + ':' + Base64.encodeToString(record, Base64.NO_WRAP))) {
                return "Keystore set failed: the value could not be written to the disk";
            }
            return null;
        } catch (Exception e) {
            return "Keystore set failed: " + e;
        }
    }

    /**
     * The decrypted bytes under {@code key}, or {@code null} when this installation has none. Throws on a
     * corrupt record.
     */
    public static byte[] get(Context context, String key) throws Exception {
        String record = prefs(context).getString(key, null);
        Key secret = record == null ? null : keyOf(record);
        if (secret == null) {
            return null;
        }
        byte[] bytes = Base64.decode(record.substring(record.indexOf(':') + 1), Base64.NO_WRAP);
        if (bytes.length < IV_BYTES) {
            throw new IllegalStateException("corrupt secure record");
        }
        Cipher cipher = Cipher.getInstance(TRANSFORM);
        cipher.init(Cipher.DECRYPT_MODE, secret, new GCMParameterSpec(TAG_BITS, bytes, 0, IV_BYTES));
        if (record.indexOf(':') >= 0) {
            cipher.updateAAD(key.getBytes(StandardCharsets.UTF_8));
        }
        return cipher.doFinal(bytes, IV_BYTES, bytes.length - IV_BYTES);
    }

    /** Whether there is a value under {@code key} whose key stayed on another phone or in an earlier installation. */
    public static boolean leftBehind(Context context, String key) throws Exception {
        String record = prefs(context).getString(key, null);
        return record != null && keyOf(record) == null;
    }

    /** Removes {@code key}, from the disk too before it returns; returns {@code null} or an error message. */
    public static String delete(Context context, String key) {
        return write(context, key, null) ? null : "Keystore delete failed: the value is still on the disk";
    }

    /** Puts {@code record} on the disk, or takes it off when {@code null}. */
    private static boolean write(Context context, String key, String record) {
        SharedPreferences prefs = prefs(context);
        String before = prefs.getString(key, null);
        // `apply` would answer before the disk has, and a crash in between loses the value.
        if (prefs.edit().putString(key, record).commit()) {
            return true;
        }
        // It is in memory all the same, where `get` would find it until the app is closed.
        prefs.edit().putString(key, before).apply();
        return false;
    }
}
