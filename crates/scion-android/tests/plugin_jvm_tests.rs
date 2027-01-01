//! The plugin side of the Android runner on a desktop JVM: `ScionPlugin.java` and `ScionPlugins.java` with a
//! plugin written in Java, over stand-ins for the few Android classes they use. It says what the runner
//! makes of a plugin. Whether Android loads the class, shows the question and answers it needs a device.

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

const FILES: [(&str, &str); 16] = [
    (
        "android/content/Context.java",
        r#"
package android.content;
import android.content.pm.PackageManager;
import java.util.HashSet;
import java.util.Set;
public class Context {
    public static final int MODE_PRIVATE = 0;
    public static final Set<String> GRANTED = new HashSet<>();
    public static final SharedPreferences PREFERENCES = new SharedPreferences();
    public Context getApplicationContext() { return new Context(); }
    public String getPackageName() { return "app"; }
    public PackageManager getPackageManager() { return new PackageManager(); }
    public int checkSelfPermission(String name) { return GRANTED.contains(name) ? 0 : -1; }
    public SharedPreferences getSharedPreferences(String name, int mode) {
        if (!name.equals("scion_permissions")) throw new AssertionError("the store of ScionHost is another one");
        return PREFERENCES;
    }
}
"#,
    ),
    (
        "android/content/ContextWrapper.java",
        r#"
package android.content;
public class ContextWrapper extends Context {
    private final Context base;
    public ContextWrapper(Context base) { this.base = base; }
    public Context getBaseContext() { return base; }
}
"#,
    ),
    (
        "android/content/SharedPreferences.java",
        r#"
package android.content;
import java.util.HashMap;
public class SharedPreferences {
    private final HashMap<String, Boolean> map = new HashMap<>();
    public boolean getBoolean(String key, boolean other) { return map.getOrDefault(key, other); }
    public SharedPreferences edit() { return this; }
    public SharedPreferences putBoolean(String key, boolean value) { map.put(key, value); return this; }
    public void apply() {}
}
"#,
    ),
    (
        "android/content/pm/PackageManager.java",
        r#"
package android.content.pm;
import java.util.Arrays;
public class PackageManager {
    public static final int PERMISSION_GRANTED = 0, GET_PERMISSIONS = 4096;
    public static class NameNotFoundException extends Exception {}
    public static String[] declared = {"android.permission.CAMERA", "android.permission.FINE", "android.permission.COARSE"};
    public PackageInfo getPackageInfo(String name, int flags) throws NameNotFoundException {
        PackageInfo info = new PackageInfo();
        info.requestedPermissions = declared;
        return info;
    }
    public Object getPermissionInfo(String name, int flags) throws NameNotFoundException {
        if (name.endsWith(".FUTURE")) throw new NameNotFoundException();
        return name;
    }
}
"#,
    ),
    ("android/content/pm/PackageInfo.java", "package android.content.pm; public class PackageInfo { public String[] requestedPermissions; }"),
    (
        "android/app/Activity.java",
        r#"
package android.app;
public class Activity extends android.content.ContextWrapper {
    public final FragmentManager manager = new FragmentManager(this);
    public Activity() { super(new android.content.Context()); }
    public boolean isFinishing() { return false; }
    public FragmentManager getFragmentManager() { return manager; }
}
"#,
    ),
    (
        "android/app/Fragment.java",
        r#"
package android.app;
import android.os.Bundle;
public class Fragment {
    FragmentManager manager;
    public static String[] asked;
    public void onCreate(Bundle saved) {}
    public void onDestroy() {}
    public void onRequestPermissionsResult(int code, String[] names, int[] results) {}
    public FragmentManager getFragmentManager() { return manager; }
    public final void requestPermissions(String[] names, int code) { asked = names; }
}
"#,
    ),
    (
        "android/app/FragmentManager.java",
        r#"
package android.app;
public class FragmentManager {
    public Fragment last;
    public int here;
    public FragmentManager(Activity activity) {}
    public FragmentTransaction beginTransaction() { return new FragmentTransaction(this); }
}
"#,
    ),
    (
        "android/app/FragmentTransaction.java",
        r#"
package android.app;
public class FragmentTransaction {
    private final FragmentManager manager;
    private Fragment added;
    FragmentTransaction(FragmentManager manager) { this.manager = manager; }
    public FragmentTransaction add(Fragment fragment, String tag) {
        fragment.manager = manager; manager.last = fragment; manager.here++; added = fragment; return this;
    }
    public FragmentTransaction remove(Fragment fragment) { manager.here--; return this; }
    public int commitAllowingStateLoss() { if (added != null) added.onCreate(null); return 0; }
}
"#,
    ),
    ("android/os/Bundle.java", "package android.os; public class Bundle {}"),
    ("android/os/Looper.java", "package android.os; public class Looper { public static Looper getMainLooper() { return null; } }"),
    (
        "android/os/Handler.java",
        r#"
package android.os;
public class Handler {
    public static int posted;
    /** Set, the main thread is busy: what is posted waits here. */
    public static java.util.List<Runnable> waiting;
    public Handler(Looper looper) {}
    public boolean post(Runnable work) {
        posted++;
        if (waiting == null) work.run(); else waiting.add(work);
        return true;
    }
}
"#,
    ),
    ("android/view/View.java", "package android.view; public class View { public String shows; public View() {} public View(android.content.Context c) {} }"),
    ("android/util/Log.java", "package android.util; public class Log { public static int e(String t, String m, Throwable e) { return 0; } }"),
    (
        "dev/scion/plugin/test_lamp/TestLampPlugin.java",
        r#"
package dev.scion.plugin.test_lamp;
import android.content.Context;
import android.view.View;
import dev.scion.runner.ScionPlugin;
public final class TestLampPlugin extends ScionPlugin {
    public static String heard = "";
    public static String stopped = "";
    public TestLampPlugin() {
        super("test-lamp");
        method("level call -> level:float", call -> call.pass("{\"level\":0.5}"));
        method("switch call on:bool -> nothing", call -> { call.pass(); call.pass("1"); call.fail("late", "x"); });
        method("burn call -> nothing", call -> { throw new IllegalStateException("too \"hot\"\n"); });
        method("watch stream -> level:float", call -> {
            call.event("1");
            call.onStop(() -> stopped += "watch");
        });
        method("undo call -> nothing", call -> call.onStop(() -> call.notExecuted("in_time", "nothing was sent")));
        method("delete call -> nothing", call -> { stopped += "deleted"; call.pass(); });
        method("jam call -> nothing", call -> call.onStop(() -> { throw new IllegalStateException("an adapter's mistake"); }));
        missing("dim call by:float -> nothing", "needs Android 15");
        permission("camera", "android.permission.CAMERA");
        permission("place", "android.permission.FINE", "android.permission.COARSE");
        permission("mic", "android.permission.RECORD_AUDIO");
        permission("later", "android.permission.FUTURE");
        hook("background", payload -> heard += payload);
        hook("launch", payload -> { throw new RuntimeException("an adapter's mistake"); });
        view("bulb", new ViewMaker() {
            @Override public View make(Context context, String params) { View view = new View(); view.shows = params; return view; }
            @Override public void update(View view, String params) { view.shows = params; }
        });
        view("cracked", new ViewMaker() {
            @Override public View make(Context context, String params) { throw new IllegalStateException("no glass"); }
        });
        view("loose", new ViewMaker() {
            @Override public View make(Context context, String params) { return new View(); }
            @Override public void update(View view, String params) { throw new IllegalStateException("fell"); }
            @Override public void remove(View view) { throw new IllegalStateException("fell"); }
        });
        missingView("map", "not written yet");
    }
}
"#,
    ),
    (
        "dev/scion/runner/PluginJvmHarness.java",
        r#"
package dev.scion.runner;
import android.app.Activity;
import android.app.Fragment;
import android.content.Context;
import android.content.ContextWrapper;
import android.os.Handler;
import android.view.View;
import dev.scion.plugin.test_lamp.TestLampPlugin;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.TimeUnit;
public final class PluginJvmHarness {
    private static final LinkedBlockingQueue<String> SAID = new LinkedBlockingQueue<>();
    private static long next = 1;
    private static void same(String what, Object got, Object want) {
        if (!String.valueOf(want).equals(String.valueOf(got))) throw new AssertionError(what + ": wanted " + want + ", got " + got);
    }
    private static long call(String method, String args, boolean main) throws Exception {
        ScionPlugins.invoke(next, "test-lamp", method, args, main);
        return next++;
    }
    private static void hears(String what, long id, String want) throws Exception {
        same(what, SAID.poll(60, TimeUnit.SECONDS), id + " " + want);
    }
    private static void silent(String what) {
        same(what, SAID.size(), 0);
    }
    private static void permission(String what, String method, String name, String want) throws Exception {
        hears(what, call("permission." + method, "{\"permission\":\"" + name + "\"}", true), want);
    }
    public static void main(String[] args) throws Exception {
        ScionPlugins.sink = (id, json) -> SAID.add(id + " " + json);
        Activity activity = new Activity();
        // What Rust has is the host, which wraps the activity.
        ScionPlugins.attach(new ContextWrapper(activity));
        same("the activity under the host", ScionPlugins.activity() == activity, true);

        same("the name", ScionPlugins.className("device-power"), "dev.scion.plugin.device_power.DevicePowerPlugin");
        same("no adapter", ScionPlugins.describe("absent"), null);
        same("the description", ScionPlugins.describe("test-lamp"),
                "{\"contract\":1,\"plugin\":\"test-lamp\",\"methods\":[\"level call -> level:float\",\"switch call on:bool -> nothing\","
                + "\"burn call -> nothing\",\"watch stream -> level:float\",\"undo call -> nothing\",\"delete call -> nothing\",\"jam call -> nothing\"],"
                + "\"permissions\":[\"camera\",\"place\",\"mic\",\"later\"],\"hooks\":[\"background\",\"launch\"],\"views\":[\"bulb\",\"cracked\",\"loose\"],"
                + "\"missing\":{\"method dim\":\"needs Android 15\",\"view map\":\"not written yet\"}}");

        hears("an answer", call("level", "{}", false), "{\"passed\":{\"level\":0.5}}");
        same("off the main thread", Handler.posted, 0);
        hears("the first end counts", call("switch", "{\"on\":true}", true), "{\"passed\":null}");
        silent("and no other is sent");
        same("on the main thread", Handler.posted, 1);
        hears("an exception", call("burn", "{}", true),
                "{\"inconclusive\":{\"code\":\"exception\",\"message\":\"java.lang.IllegalStateException: too \\\"hot\\\"\\u000a\"}}");
        hears("a missing one", call("dim", "{}", true), "{\"unsupported\":{\"code\":\"not_implemented\",\"message\":\"needs Android 15\"}}");
        hears("an unknown one", call("explode", "{}", true), "{\"unsupported\":{\"code\":\"method_missing\",\"message\":\"the adapter has no explode\"}}");
        try {
            ScionPlugins.invoke(99, "absent", "x", "{}", true);
            throw new AssertionError("a call to nobody was taken");
        } catch (IllegalStateException expected) {
            silent("nothing was sent, so nothing is said");
        }

        long watch = call("watch", "{}", true);
        hears("an event", watch, "{\"event\":1}");
        ScionPlugins.cancel(watch);
        same("the adapter stops", TestLampPlugin.stopped, "watch");
        hears("a stop always ends the call", watch, "{\"inconclusive\":{\"code\":\"stopped\",\"message\":\"stopped while it ran\"}}");
        ScionPlugins.cancel(watch);
        silent("once");
        // A screen that opens and closes before the main thread comes to its call.
        TestLampPlugin.stopped = "";
        Handler.waiting = new java.util.ArrayList<>();
        for (String method : new String[] {"watch", "delete"}) {
            long early = call(method, "{}", true);
            ScionPlugins.cancel(early);
            hears("it ended before it began", early, "{\"not_executed\":{\"code\":\"stopped\",\"message\":\"stopped before it began\"}}");
        }
        for (Runnable work : Handler.waiting) work.run();
        Handler.waiting = null;
        same("the adapter never hears of it", TestLampPlugin.stopped, "");
        silent("and nobody hears of it");
        long undo = call("undo", "{}", true);
        ScionPlugins.cancel(undo);
        hears("an adapter that knows says so", undo, "{\"not_executed\":{\"code\":\"in_time\",\"message\":\"nothing was sent\"}}");

        long jam = call("jam", "{}", true);
        ScionPlugins.cancel(jam);
        hears("a stop that throws ends the call", jam, "{\"inconclusive\":{\"code\":\"stopped\",\"message\":\"stopped while it ran\"}}");

        permission("before anybody asked", "status", "camera", "{\"passed\":{\"status\":\"not_asked\"}}");
        long ask = call("permission.request", "{\"permission\":\"camera\"}", true);
        silent("it waits for the user");
        same("what is asked", Fragment.asked[0], "android.permission.CAMERA");
        activity.manager.last.onRequestPermissionsResult(9720, new String[] {"android.permission.CAMERA"}, new int[] {-1});
        hears("the user answered", ask, "{\"passed\":null}");
        same("the question is gone", activity.manager.here, 0);
        permission("and the status says what", "status", "camera", "{\"passed\":{\"status\":\"denied\"}}");
        Context.GRANTED.add("android.permission.CAMERA");
        permission("granted in the settings", "status", "camera", "{\"passed\":{\"status\":\"granted\"}}");
        Fragment.asked = null;
        permission("nothing to ask", "request", "camera", "{\"passed\":null}");
        same("nobody is asked twice", Fragment.asked, null);
        Context.GRANTED.add("android.permission.COARSE");
        permission("a rough location", "status", "place", "{\"passed\":{\"status\":\"limited\"}}");
        // Android says "denied" to both of these, as if the user had.
        permission("not in the manifest", "request", "mic", "{\"blocked\":{\"code\":\"not_declared\",\"message\":\"android.permission.RECORD_AUDIO is not in the manifest\"}}");
        permission("not on this Android", "status", "later", "{\"unsupported\":{\"code\":\"os_version\",\"message\":\"this Android version has no such permission\"}}");
        ask = call("permission.request", "{\"permission\":\"place\"}", true);
        activity.manager.last.onDestroy();
        hears("the activity went before the answer", ask, "{\"passed\":null}");

        ScionPlugins.hear("test-lamp", "background", "{}");
        ScionPlugins.hear("test-lamp", "foreground", "{}");
        ScionPlugins.hear("test-lamp", "launch", "{}");
        same("the hooks it asked for", TestLampPlugin.heard, "{}");

        View view = ScionPlugins.makeView(activity, "test-lamp", "bulb", "{\"w\":1}");
        same("a view", view.shows, "{\"w\":1}");
        ScionPlugins.updateView(view, "test-lamp", "bulb", "{\"w\":2}");
        same("an update", view.shows, "{\"w\":2}");
        ScionPlugins.removeView(view, "test-lamp", "bulb");
        // An exception here would leave the rest of the frame unmounted.
        View cracked = ScionPlugins.makeView(activity, "test-lamp", "cracked", "{}");
        same("an empty view for one that failed", cracked instanceof ScionPlugins.Failed, true);
        ScionPlugins.updateView(cracked, "test-lamp", "cracked", "{}");
        ScionPlugins.removeView(cracked, "test-lamp", "cracked");
        View loose = ScionPlugins.makeView(activity, "test-lamp", "loose", "{}");
        ScionPlugins.updateView(loose, "test-lamp", "loose", "{}");
        ScionPlugins.removeView(loose, "test-lamp", "loose");
        same("no maker", ScionPlugins.makeView(activity, "test-lamp", "map", ""), null);

        same("a pair of surrogates", ScionPlugin.quote("a\ud83d\ude00"), "\"a\\ud83d\\ude00\"");
        System.out.println("PLUGINS_OK");
    }
}
"#,
    ),
];

#[test]
fn a_plugin_written_in_java_answers_every_way_there_is() {
    let (Some(javac), Some(java)) = (find_jdk_bin("javac"), find_jdk_bin("java")) else {
        assert!(std::env::var_os("SCION_REQUIRE_JVM").is_none(), "SCION_REQUIRE_JVM is set and no JDK was found");
        eprintln!("skipping JVM plugin test: no JDK found (SCION_REQUIRE_JVM=1 makes this a failure)");
        return;
    };
    let dir = std::env::temp_dir().join(format!("scion-plugin-jvm-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let runner = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../templates/android-runner/src/dev/scion/runner");
    let mut sources = vec![runner.join("ScionPlugin.java"), runner.join("ScionPlugins.java")];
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
    let said = run(Command::new(java).current_dir(&dir).arg("-cp").arg(&classes).arg("dev.scion.runner.PluginJvmHarness"));
    assert!(said.contains("PLUGINS_OK"), "{said}");
    let _ = fs::remove_dir_all(&dir);
}

/// `ScionPlugins` has every method `plugins.rs` calls, with the signature it calls it with. A wrong one
/// would be found on a phone, as a plugin that is "blocked".
#[test]
fn the_runner_has_what_the_bridge_calls() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let flat = |path: &str| fs::read_to_string(root.join(path)).unwrap().split_whitespace().collect::<Vec<_>>().join(" ");
    let rust = flat("src/plugins.rs");
    let java = flat("../../templates/android-runner/src/dev/scion/runner/ScionPlugins.java");
    let calls = [
        ("attach", "(Landroid/content/Context;)V", "static void attach(Context host)"),
        ("describe", "(Ljava/lang/String;)Ljava/lang/String;", "static String describe(String slug)"),
        ("invoke", "(JLjava/lang/String;Ljava/lang/String;Ljava/lang/String;Z)V",
            "static void invoke(long id, String slug, String method, String args, boolean main)"),
        ("cancel", "(J)V", "static void cancel(long id)"),
        ("hear", "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V", "static void hear(String slug, String hook, String payload)"),
        ("makeView", "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Landroid/view/View;",
            "static View makeView(Context context, String slug, String view, String params)"),
        ("updateView", "(Landroid/view/View;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V",
            "static void updateView(View mounted, String slug, String view, String params)"),
        ("removeView", "(Landroid/view/View;Ljava/lang/String;Ljava/lang/String;)V",
            "static void removeView(View mounted, String slug, String view)"),
    ];
    for (name, signature, declaration) in calls {
        let call = format!("jni_str!(\"{name}\"), jni_sig!(\"{signature}\")");
        assert!(rust.contains(&call), "{call}");
        assert!(java.contains(declaration), "{declaration}");
    }
    // What goes to the system and not to the runner is in `p6_runner_calls.rs`.
    let of_android = rust.matches("call_static_method(jni_str!(\"android/").count();
    assert_eq!(rust.matches("call_static_method(").count() - of_android, calls.len(), "a call is not listed here");
    assert!(java.contains("private static native boolean nativeOnPluginMessage(long id, String json);"));
    assert!(rust.contains("Java_dev_scion_runner_ScionPlugins_nativeOnPluginMessage"));
}
