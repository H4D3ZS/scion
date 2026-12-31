//! Runs `ScionLaunch.java` and `ScionInsets.java` on a desktop JVM, over stand-ins for the few Android
//! classes they read. It says what the runner makes of an intent, not which intents Android sends.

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

const FILES: [(&str, &str); 9] = [
    (
        "android/content/Intent.java",
        r#"
package android.content;
public class Intent {
    public static final String ACTION_MAIN = "android.intent.action.MAIN", ACTION_VIEW = "android.intent.action.VIEW";
    public static final int FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY = 0x00100000;
    public String action = ACTION_MAIN;
    public String data;
    public int flags;
    public android.os.Bundle extras;
    public String getAction() { return action; }
    public Object getData() { return data; }
    public int getFlags() { return flags; }
    public android.os.Bundle getExtras() { return extras; }
}
"#,
    ),
    (
        "android/os/Bundle.java",
        r#"
package android.os;
import java.util.TreeMap;
public class Bundle {
    public final TreeMap<String, Object> map = new TreeMap<>();
    /** Another app's object, of a class that is not here. */
    public boolean hostile;
    public Object get(String key) {
        if (hostile) throw new IllegalStateException("ClassNotFoundException when unmarshalling");
        return map.get(key);
    }
    public long getLong(String key) { Object v = map.get(key); return v instanceof Long ? (Long) v : 0; }
    public CharSequence getCharSequence(String key) { return (CharSequence) map.get(key); }
}
"#,
    ),
    (
        "android/util/Log.java",
        "package android.util; public class Log { public static int w(String t, String m) { return 0; } }",
    ),
    ("org/json/JSONException.java", "package org.json; public class JSONException extends Exception {}"),
    (
        "org/json/JSONObject.java",
        r#"
package org.json;
/** One text under one name, which is all that is written here; escaping is Android's own. */
public class JSONObject {
    private String text = "";
    public JSONObject put(String key, Object value) throws JSONException { text = "\"" + key + "\":\"" + value + "\""; return this; }
    public String toString() { return "{" + text + "}"; }
}
"#,
    ),
    ("android/content/Context.java", "package android.content; public class Context {}"),
    (
        "android/app/RemoteInput.java",
        "package android.app; public class RemoteInput { public static android.os.Bundle getResultsFromIntent(android.content.Intent i) { return null; } }",
    ),
    (
        "dev/scion/runner/ScionNotifications.java",
        "package dev.scion.runner; class ScionNotifications { static boolean isOurs(android.content.Context c, String said) { return said.equals(\"secret\"); } }",
    ),
    (
        "dev/scion/runner/LaunchJvmHarness.java",
        r#"
package dev.scion.runner;
import android.content.Intent;
import android.os.Bundle;
import java.util.Arrays;
public final class LaunchJvmHarness {
    private static final android.content.Context APP = new android.content.Context();
    private static void expect(String what, ScionLaunch got, int kind, String claim, String id, String link, String payload) {
        String want = kind + "|" + claim + "|" + id + "|" + link + "|" + payload;
        String is = got.kind + "|" + got.claim + "|" + got.id + "|" + got.link + "|" + got.payload;
        if (!want.equals(is)) throw new AssertionError(what + ": wanted " + want + ", got " + is);
    }
    private static Intent intent(String action, String data, Object... extras) {
        Intent intent = new Intent();
        intent.action = action;
        intent.data = data;
        if (extras.length > 0) {
            intent.extras = new Bundle();
            for (int i = 0; i < extras.length; i += 2) intent.extras.map.put((String) extras[i], extras[i + 1]);
        }
        return intent;
    }
    private static void insets(String what, int system, int stable, int... want) {
        int[] got = ScionInsets.bottom(system, stable);
        if (!Arrays.equals(got, want)) throw new AssertionError(what + ": " + Arrays.toString(got));
    }
    public static void main(String[] args) {
        String main = Intent.ACTION_MAIN, view = Intent.ACTION_VIEW;
        expect("the icon", ScionLaunch.of(APP, intent(main, null)), 0, "", "", "", "{}");
        expect("no intent", ScionLaunch.of(APP, null), 0, "", "", "", "{}");
        expect("a deep link", ScionLaunch.of(APP, intent(view, "scion://order/1")), 1, "", "", "scion://order/1", "{}");
        // These two tapped notifications opened the app with nothing, before.
        Intent own = intent(main, null, "scion.notification_id", "7", "scion.notification_posted", 1700L, "link", "scion://order/7",
                "scion.payload", "{\"order\":7}", "scion.secret", "secret");
        expect("a notification of ours", ScionLaunch.of(APP, own), 2, "7@1700/", "7", "scion://order/7", "{\"order\":7}");
        expect("one that leads nowhere",
                ScionLaunch.of(APP, intent(main, null, "scion.notification_id", "7", "scion.notification_posted", 1800L, "link", "", "scion.secret", "secret")),
                2, "7@1800/", "7", "", "{}");
        // Google's own code makes this one, and any other app can make the same: it is a link and no notification.
        expect("a Firebase message",
                ScionLaunch.of(APP, intent(main, null, "google.message_id", "0:17%ab", "link", "scion://chat/2", "count", 3, "raw", new byte[2], "ratio", Double.NaN)),
                1, "", "", "scion://chat/2", "{}");
        expect("whom a Firebase message is for",
                ScionLaunch.of(APP, intent(main, null, "google.message_id", "0:18", "link", "scion://chat/2", "scion_for", "mia")),
                1, "", "", "scion://chat/2", "{\"scion_for\":\"mia\"}");
        expect("another app says that it is ours",
                ScionLaunch.of(APP, intent(main, null, "scion.notification_id", "7", "scion.button", "pay", "link", "scion://order/7", "scion.secret", "guess")),
                1, "", "", "scion://order/7", "{}");
        expect("a link in the extras alone", ScionLaunch.of(APP, intent(main, null, "link", "scion://a")), 1, "", "", "scion://a", "{}");
        // The recents open the app with the intent of the first time.
        own.flags = Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY;
        expect("the recents", ScionLaunch.of(APP, own), 0, "", "", "", "{}");
        // The activity is exported: whatever another app puts in must not take it down.
        Intent hostile = intent(view, "scion://order/9", "x", "y");
        hostile.extras.hostile = true;
        expect("a bundle that cannot be read", ScionLaunch.of(APP, hostile), 1, "", "", "scion://order/9", "{}");
        expect("an id that is not text", ScionLaunch.of(APP, intent(main, null, "scion.notification_id", 7)), 0, "", "", "", "{}");

        insets("the navigation bar", 132, 132, 132, 0);
        insets("the keyboard over it", 912, 132, 132, 912);
        insets("the keyboard and no bar", 780, 0, 0, 780);
        insets("a hidden bar", 0, 132, 0, 0);
        System.out.println("LAUNCH_OK");
    }
}
"#,
    ),
];

#[test]
fn the_runner_says_why_an_intent_opened_the_app() {
    let (Some(javac), Some(java)) = (find_jdk_bin("javac"), find_jdk_bin("java")) else {
        assert!(std::env::var_os("SCION_REQUIRE_JVM").is_none(), "SCION_REQUIRE_JVM is set and no JDK was found");
        eprintln!("skipping JVM launch test: no JDK found (SCION_REQUIRE_JVM=1 makes this a failure)");
        return;
    };
    let dir = std::env::temp_dir().join(format!("scion-launch-jvm-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let runner = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../templates/android-runner/src/dev/scion/runner");
    let mut sources = vec![runner.join("ScionLaunch.java"), runner.join("ScionInsets.java")];
    for (path, text) in FILES {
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
    let said = run(Command::new(java).current_dir(&dir).arg("-cp").arg(&classes).arg("dev.scion.runner.LaunchJvmHarness"));
    assert!(said.contains("LAUNCH_OK"), "{said}");
    let _ = fs::remove_dir_all(&dir);
}
