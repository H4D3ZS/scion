//! Runs `ScionSecureStorage.java` on a desktop JVM, over a preferences file that can lose power and
//! run out of space, and over phones that restore each other's backup. The Keystore is a stand-in, so this
//! says nothing of a real one.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn find_jdk_bin(tool: &str) -> Option<PathBuf> {
    if let Ok(home) = std::env::var("JAVA_HOME") {
        let p = Path::new(&home).join("bin").join(tool);
        if p.is_file() {
            return Some(p);
        }
    }
    let output = Command::new("which").arg(tool).output().ok()?;
    let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (output.status.success() && !path.is_empty()).then(|| PathBuf::from(path))
}

/// The parts of Android that the store uses, by path.
const STUBS: [(&str, &str); 5] = [
    (
        "android/content/Context.java",
        r#"
package android.content;
public class Context {
    public static final int MODE_PRIVATE = 0;
    public final SharedPreferences prefs;
    public Context(SharedPreferences prefs) { this.prefs = prefs; }
    public Context getApplicationContext() { return this; }
    public SharedPreferences getSharedPreferences(String name, int mode) { return prefs; }
}
"#,
    ),
    (
        "android/content/SharedPreferences.java",
        r#"
package android.content;
import java.util.HashMap;
import java.util.Map;
/** As Android has it: an edit is in memory at once, whether or not the disk takes it. */
public class SharedPreferences {
    private Map<String, String> memory = new HashMap<>();
    private Map<String, String> disk = new HashMap<>();
    public boolean full;
    /** What a backup brings to another phone, or to this one when the app is installed again. */
    public SharedPreferences restored() {
        SharedPreferences copy = new SharedPreferences();
        copy.disk = new HashMap<>(disk);
        copy.crash();
        return copy;
    }
    /** The process is gone, and everything `apply` had yet to write with it. */
    public void crash() { memory = new HashMap<>(disk); }
    public String getString(String key, String missing) { return memory.getOrDefault(key, missing); }
    public Editor edit() { return new Editor(); }
    public class Editor {
        private String key, value;
        public Editor putString(String key, String value) { this.key = key; this.value = value; return this; }
        public Editor remove(String key) { return putString(key, null); }
        public void apply() { if (value == null) memory.remove(key); else memory.put(key, value); }
        public boolean commit() {
            apply();
            if (!full) disk = new HashMap<>(memory);
            return !full;
        }
    }
}
"#,
    ),
    (
        "android/security/keystore/KeyProperties.java",
        r#"
package android.security.keystore;
public class KeyProperties {
    public static final int PURPOSE_ENCRYPT = 1, PURPOSE_DECRYPT = 2;
    public static final String BLOCK_MODE_GCM = "GCM", ENCRYPTION_PADDING_NONE = "NoPadding", KEY_ALGORITHM_AES = "AES";
}
"#,
    ),
    (
        "android/security/keystore/KeyGenParameterSpec.java",
        r#"
package android.security.keystore;
public class KeyGenParameterSpec implements java.security.spec.AlgorithmParameterSpec {
    public String alias;
    public static class Builder {
        private final KeyGenParameterSpec spec = new KeyGenParameterSpec();
        public Builder(String alias, int purposes) { spec.alias = alias; }
        public Builder setBlockModes(String... modes) { return this; }
        public Builder setEncryptionPaddings(String... paddings) { return this; }
        public Builder setKeySize(int bits) { return this; }
        public KeyGenParameterSpec build() { return spec; }
    }
}
"#,
    ),
    (
        "android/util/Base64.java",
        r#"
package android.util;
public class Base64 {
    public static final int NO_WRAP = 2;
    public static String encodeToString(byte[] data, int flags) { return java.util.Base64.getEncoder().encodeToString(data); }
    public static byte[] decode(String text, int flags) { return java.util.Base64.getDecoder().decode(text); }
}
"#,
    ),
];

const HARNESS: &str = r#"
package dev.scion.runner;

import android.content.Context;
import android.content.SharedPreferences;
import android.security.keystore.KeyGenParameterSpec;
import java.io.InputStream;
import java.io.OutputStream;
import java.security.*;
import java.security.cert.Certificate;
import java.security.spec.AlgorithmParameterSpec;
import java.util.*;
import javax.crypto.*;
import javax.crypto.spec.GCMParameterSpec;
import javax.crypto.spec.SecretKeySpec;

public final class SecureJvmHarness {
    /** The keys of the phone in hand. No backup has them. */
    static Map<String, Key> keys = new HashMap<>();
    /** The Keystore cannot say anything now, as Android has it: `getKey` throws, the others answer no. */
    static boolean busy;

    public static final class Store extends KeyStoreSpi {
        @Override public Key engineGetKey(String a, char[] p) throws UnrecoverableKeyException {
            if (busy) throw new UnrecoverableKeyException("the Keystore is busy");
            return keys.get(a);
        }
        @Override public Certificate[] engineGetCertificateChain(String a) { return null; }
        @Override public Certificate engineGetCertificate(String a) { return null; }
        @Override public Date engineGetCreationDate(String a) { return null; }
        @Override public void engineSetKeyEntry(String a, Key k, char[] p, Certificate[] c) {}
        @Override public void engineSetKeyEntry(String a, byte[] k, Certificate[] c) {}
        @Override public void engineSetCertificateEntry(String a, Certificate c) {}
        @Override public void engineDeleteEntry(String a) {}
        @Override public Enumeration<String> engineAliases() {
            return busy ? Collections.emptyEnumeration() : Collections.enumeration(new ArrayList<>(keys.keySet()));
        }
        @Override public boolean engineContainsAlias(String a) { return !busy && keys.containsKey(a); }
        @Override public int engineSize() { return keys.size(); }
        @Override public boolean engineIsKeyEntry(String a) { return keys.containsKey(a); }
        @Override public boolean engineIsCertificateEntry(String a) { return false; }
        @Override public String engineGetCertificateAlias(Certificate c) { return null; }
        @Override public void engineStore(OutputStream o, char[] p) {}
        @Override public void engineLoad(InputStream i, char[] p) {}
    }

    public static final class Generator extends KeyGeneratorSpi {
        private String alias;
        @Override protected void engineInit(AlgorithmParameterSpec s, SecureRandom r) { alias = ((KeyGenParameterSpec) s).alias; }
        @Override protected void engineInit(SecureRandom r) {}
        @Override protected void engineInit(int size, SecureRandom r) {}
        @Override protected SecretKey engineGenerateKey() {
            keys.put(alias, freshKey());
            return (SecretKey) keys.get(alias);
        }
    }

    static SecretKey freshKey() {
        byte[] bytes = new byte[32];
        new SecureRandom().nextBytes(bytes);
        return new SecretKeySpec(bytes, "AES");
    }

    public static final class Keys extends Provider {
        public Keys() {
            super("AndroidKeyStore", "1", "a stand-in");
            put("KeyStore.AndroidKeyStore", Store.class.getName());
            put("KeyGenerator.AES", Generator.class.getName());
        }
    }

    static void holds(Context context, String want, String when) throws Exception {
        byte[] held = ScionSecureStorage.get(context, "pin");
        String got = held == null ? null : new String(held);
        if (!Objects.equals(got, want)) throw new AssertionError(when + ": expected " + want + ", got " + got);
    }

    static void set(Context context, String value, boolean kept) {
        String error = ScionSecureStorage.set(context, "pin", value.getBytes());
        if ((error == null) != kept) throw new AssertionError("set " + value + " answered " + error);
    }

    static void leftBehind(Context context, String key, boolean want, String when) throws Exception {
        if (ScionSecureStorage.leftBehind(context, key) != want) {
            throw new AssertionError(when + ": left behind is " + !want);
        }
    }

    interface Asking { void ask() throws Exception; }

    static void refuses(Asking asking, String what) {
        try {
            asking.ask();
        } catch (Exception expected) {
            return;
        }
        throw new AssertionError(what + " answered while the Keystore could not");
    }

    /** `value` as versions before the key ids stored it. */
    static String recordOfTheFirstVersion(Key key, String value) throws Exception {
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        cipher.init(Cipher.ENCRYPT_MODE, key);
        byte[] sealed = cipher.doFinal(value.getBytes());
        byte[] record = Arrays.copyOf(cipher.getIV(), 12 + sealed.length);
        System.arraycopy(sealed, 0, record, 12, sealed.length);
        return Base64.getEncoder().encodeToString(record);
    }

    /** A backup without the rules that exclude the file, which is what an app that embeds Scion has. */
    static void anotherPhone() throws Exception {
        keys = new HashMap<>();
        Context old = new Context(new SharedPreferences());
        set(old, "1234", true);
        if (ScionSecureStorage.set(old, "token", "t".getBytes()) != null) throw new AssertionError("token");
        keys.put("scion.secure.v1", freshKey());
        old.prefs.edit().putString("early", recordOfTheFirstVersion(keys.get("scion.secure.v1"), "e")).commit();
        if (!"e".equals(new String(ScionSecureStorage.get(old, "early")))) throw new AssertionError("an update of the app lost a value");
        leftBehind(old, "pin", false, "on the phone it was stored on");

        Map<String, Key> oldKeys = keys;
        keys = new HashMap<>();
        Context fresh = new Context(old.prefs.restored());
        holds(fresh, null, "a value from another phone");
        for (String key : new String[] {"pin", "token", "early"}) leftBehind(fresh, key, true, key + " on a new phone");
        leftBehind(fresh, "never", false, "a value nobody stored");

        // Storing one makes a key. The others were not encrypted with it, and must not read as damaged.
        set(fresh, "5678", true);
        holds(fresh, "5678", "a value that was stored again");
        leftBehind(fresh, "pin", false, "a value that was stored again");
        if (ScionSecureStorage.get(fresh, "token") != null) throw new AssertionError("token");
        for (String key : new String[] {"token", "early"}) leftBehind(fresh, key, true, key + " after the first new value");

        // The first phone is untouched, and a Keystore that cannot answer has lost nothing.
        keys = oldKeys;
        busy = true;
        refuses(() -> ScionSecureStorage.get(old, "pin"), "get");
        refuses(() -> ScionSecureStorage.leftBehind(old, "pin"), "leftBehind");
        busy = false;
        holds(old, "1234", "once the Keystore answers again");
    }

    /** Two values that change places in the file. */
    static void swapped() throws Exception {
        keys = new HashMap<>();
        Context context = new Context(new SharedPreferences());
        set(context, "1234", true);
        ScionSecureStorage.set(context, "limit", "9999".getBytes());
        context.prefs.edit().putString("pin", context.prefs.getString("limit", null)).commit();
        refuses(() -> ScionSecureStorage.get(context, "pin"), "a value under another name");
    }

    public static void main(String[] args) throws Exception {
        Security.addProvider(new Keys());
        Context context = new Context(new SharedPreferences());
        set(context, "1234", true);
        context.prefs.crash();
        holds(context, "1234", "a value that was kept, after a crash");

        context.prefs.full = true;
        set(context, "5678", false);
        holds(context, "1234", "a value that was not kept, at once");
        context.prefs.crash();
        holds(context, "1234", "a value that was not kept, after a crash");
        context.prefs.full = false;

        context.prefs.full = true;
        if (ScionSecureStorage.delete(context, "pin") == null) throw new AssertionError("a delete that failed was not reported");
        holds(context, "1234", "a value that could not be deleted");
        context.prefs.full = false;
        if (ScionSecureStorage.delete(context, "pin") != null) throw new AssertionError("delete");
        context.prefs.crash();
        holds(context, null, "a value that was deleted, after a crash");

        context.prefs.full = true;
        set(context, "1234", false);
        holds(context, null, "a first value that was not kept");
        anotherPhone();
        swapped();
        System.out.println("SECURE_OK");
    }
}
"#;

#[test]
fn a_secret_is_kept_or_the_store_says_why_not() {
    let (Some(javac), Some(java)) = (find_jdk_bin("javac"), find_jdk_bin("java")) else {
        assert!(std::env::var_os("SCION_REQUIRE_JVM").is_none(), "SCION_REQUIRE_JVM is set and no JDK was found");
        eprintln!("skipping JVM secure storage test: no JDK found (SCION_REQUIRE_JVM=1 makes this a failure)");
        return;
    };
    let dir = std::env::temp_dir().join(format!("scion-p5-secure-jvm-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let store = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../templates/android-runner/src/dev/scion/runner/ScionSecureStorage.java");
    let mut sources = vec![store];
    for (path, text) in STUBS.iter().chain([&("dev/scion/runner/SecureJvmHarness.java", HARNESS)]) {
        let file = dir.join("src").join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, text).unwrap();
        sources.push(file);
    }
    let classes = dir.join("classes");
    let run = |command: &mut Command| {
        let out = command.output().unwrap();
        let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success(), "{said}");
        said
    };
    run(Command::new(javac).arg("-d").arg(&classes).args(&sources));
    let said = run(Command::new(java).current_dir(&dir).arg("-cp").arg(&classes).arg("dev.scion.runner.SecureJvmHarness"));
    assert!(said.contains("SECURE_OK"), "{said}");
    let _ = fs::remove_dir_all(&dir);
}
