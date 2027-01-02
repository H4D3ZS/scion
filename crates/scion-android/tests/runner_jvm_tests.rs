//! Runs `ScionJobService.java`, `ScionTouchRoom.java` and `ScionPicks.java` on a desktop JVM, over stand-ins for the
//! Android classes they use. The stand-ins do what the platform's sources say, so this shows what the
//! runner asks of Android, and not that Android does it.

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

fn runner(class: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../templates/android-runner/src/dev/scion/runner/{class}.java"));
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// Compiles `files`, by path, and runs `dev.scion.runner.Harness`, which prints `OK` at its end.
fn run_harness(name: &str, files: &[(&str, &str)]) {
    let (Some(javac), Some(java)) = (find_jdk_bin("javac"), find_jdk_bin("java")) else {
        assert!(std::env::var_os("SCION_REQUIRE_JVM").is_none(), "SCION_REQUIRE_JVM is set and no JDK was found");
        eprintln!("skipping the JVM test {name}: no JDK found (SCION_REQUIRE_JVM=1 makes this a failure)");
        return;
    };
    let dir = std::env::temp_dir().join(format!("scion-{name}-jvm-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let mut sources = Vec::new();
    for (path, text) in files {
        let file = dir.join("src").join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, text).unwrap();
        sources.push(file);
    }
    let run = |command: &mut Command| {
        let out = command.current_dir(&dir).output().unwrap();
        let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success(), "{said}");
        said
    };
    let classes = dir.join("classes");
    run(Command::new(javac).arg("-d").arg(&classes).args(&sources));
    let said = run(Command::new(java).arg("-cp").arg(&classes).arg("dev.scion.runner.Harness"));
    assert!(said.lines().any(|line| line == "OK"), "{said}");
    let _ = fs::remove_dir_all(&dir);
}

const JOB_STUBS: [(&str, &str); 14] = [
    ("dev/scion/runner/ScionActivity.java", "package dev.scion.runner; public class ScionActivity {}"),
    (
        "android/content/Context.java",
        r#"
package android.content;
import android.app.job.JobScheduler;
public class Context {
    public static final String JOB_SCHEDULER_SERVICE = "jobscheduler";
    public static final JobScheduler SCHEDULER = new JobScheduler();
    public static boolean hearsOfARestart;
    public Context getApplicationContext() { return this; }
    public int checkSelfPermission(String permission) { return hearsOfARestart ? 0 : -1; }
    public Object getSystemService(String name) { return SCHEDULER; }
    public java.io.File getFilesDir() { return new java.io.File("/data/files"); }
    public android.content.pm.PackageManager getPackageManager() { return new android.content.pm.PackageManager(); }
}
"#,
    ),
    (
        "android/content/ComponentName.java",
        "package android.content; public class ComponentName { public ComponentName(Context c, Class<?> k) {} }",
    ),
    (
        "android/content/pm/PackageManager.java",
        r#"
package android.content.pm;
public class PackageManager {
    public static final int GET_META_DATA = 128, PERMISSION_GRANTED = 0;
    public static class NameNotFoundException extends Exception {}
    public static class ActivityInfo { public android.os.Bundle metaData; }
    /** A host app that loaded the library itself: there is no name, and nothing to load. */
    public ActivityInfo getActivityInfo(android.content.ComponentName name, int flags) throws NameNotFoundException {
        return new ActivityInfo();
    }
}
"#,
    ),
    ("android/os/Bundle.java", "package android.os; public class Bundle { public String getString(String k) { return null; } }"),
    (
        "android/os/PersistableBundle.java",
        r#"
package android.os;
public class PersistableBundle {
    private final java.util.HashMap<String, String> map = new java.util.HashMap<>();
    public void putString(String k, String v) { map.put(k, v); }
    public String getString(String k) { return map.get(k); }
    public String getString(String k, String missing) { return map.getOrDefault(k, missing); }
}
"#,
    ),
    ("android/system/ErrnoException.java", "package android.system; public class ErrnoException extends Exception {}"),
    (
        "android/system/Os.java",
        r#"
package android.system;
public class Os {
    public static final java.util.TreeMap<String, String> ENV = new java.util.TreeMap<>();
    public static void setenv(String k, String v, boolean over) throws ErrnoException { ENV.put(k, v); }
}
"#,
    ),
    (
        "android/util/Log.java",
        r#"
package android.util;
public class Log {
    public static int w(String t, String m) { return 0; }
    public static int e(String t, String m) { return 0; }
}
"#,
    ),
    (
        "android/app/job/JobInfo.java",
        r#"
package android.app.job;
public class JobInfo {
    public int id; public long latency = -1; public boolean idle, persisted; public android.os.PersistableBundle extras;
    public int getId() { return id; }
    public android.os.PersistableBundle getExtras() { return extras; }
    public static class Builder {
        private final JobInfo job = new JobInfo();
        public Builder(int id, android.content.ComponentName service) { job.id = id; }
        public Builder setMinimumLatency(long ms) { job.latency = ms; return this; }
        public Builder setRequiresDeviceIdle(boolean idle) { job.idle = idle; return this; }
        /** "Requires the RECEIVE_BOOT_COMPLETED permission": schedule() throws without it. */
        public Builder setPersisted(boolean on) {
            if (on && !android.content.Context.hearsOfARestart) throw new IllegalArgumentException("RECEIVE_BOOT_COMPLETED");
            job.persisted = on; return this;
        }
        public Builder setExtras(android.os.PersistableBundle extras) { job.extras = extras; return this; }
        public JobInfo build() {
            if (job.latency < 0 && !job.idle) throw new IllegalArgumentException("no constraints");
            return job;
        }
    }
}
"#,
    ),
    (
        "android/app/job/JobParameters.java",
        r#"
package android.app.job;
public class JobParameters {
    private final JobInfo job;
    public JobParameters(JobInfo job) { this.job = job; }
    public int getJobId() { return job.id; }
    public android.os.PersistableBundle getExtras() { return job.extras; }
}
"#,
    ),
    (
        "android/app/job/JobScheduler.java",
        r#"
package android.app.job;
import java.util.TreeMap;
/** "If a job with the given ID is currently running, it will be stopped." */
public class JobScheduler {
    public static final int RESULT_FAILURE = 0, RESULT_SUCCESS = 1;
    public final TreeMap<Integer, JobInfo> pending = new TreeMap<>();
    public JobParameters running;
    public JobService service;
    public boolean undeclared;
    public int schedule(JobInfo job) {
        if (undeclared) throw new IllegalArgumentException("No such service ComponentInfo{app/dev.scion.runner.ScionJobService}");
        stop(job.id);
        pending.put(job.id, job);
        return RESULT_SUCCESS;
    }
    public JobInfo getPendingJob(int id) { return pending.get(id); }
    public void cancel(int id) { pending.remove(id); stop(id); }
    public void stop(int id) {
        if (running != null && running.getJobId() == id) {
            JobParameters stopped = running;
            running = null;
            service.onStopJob(stopped);
        }
    }
    public void start(JobInfo job) { pending.remove(job.id); running = new JobParameters(job); service.onStartJob(running); }
}
"#,
    ),
    (
        "android/app/job/JobService.java",
        r#"
package android.app.job;
public abstract class JobService extends android.content.Context {
    public final java.util.concurrent.LinkedBlockingQueue<Integer> finished = new java.util.concurrent.LinkedBlockingQueue<>();
    public void onCreate() {}
    public abstract boolean onStartJob(JobParameters job);
    public abstract boolean onStopJob(JobParameters job);
    public final void jobFinished(JobParameters job, boolean again) {
        if (again) throw new AssertionError("a task is asked for again by the app alone");
        finished.add(job.getJobId());
    }
}
"#,
    ),
    (
        "dev/scion/runner/Harness.java",
        r#"
package dev.scion.runner;
import android.app.job.*;
import android.content.Context;
import java.util.concurrent.*;
public final class Harness {
    /** What stands for Rust: `background::run` and `Expiry::expire`. */
    interface Handler { void run(long run, String task); }
    static volatile Handler handler;
    static final LinkedBlockingQueue<Long> expired = new LinkedBlockingQueue<>();

    private static void check(String what, boolean holds) { if (!holds) throw new AssertionError(what); }
    private static int only(JobScheduler jobs) {
        check("one job waits, not " + jobs.pending.keySet(), jobs.pending.size() == 1);
        return jobs.pending.firstKey();
    }

    public static void main(String[] args) throws Exception {
        JobScheduler jobs = Context.SCHEDULER;
        check("too early", ScionJobService.schedule("sync", false, 0) != null);
        // A host that loads the library in `attachBaseContext` has no application yet, and what it has is enough.
        Context early = new Context() { @Override public Context getApplicationContext() { return null; } };
        ScionJobService.attach(early);
        check("what there is", ScionJobService.app() == early);

        ScionJobService service = new ScionJobService();
        service.onCreate();
        jobs.service = service;

        check("accepted", ScionJobService.schedule("sync", false, 3600) == null);
        int first = only(jobs);
        check("later", jobs.pending.get(first).latency == 3_600_000L && !jobs.pending.get(first).idle);
        check("a later request replaces it", ScionJobService.schedule("sync", true, 0) == null && only(jobs) == first);
        check("a long task waits for an idle phone", jobs.pending.get(first).idle);
        check("forgotten at a restart", !jobs.pending.get(first).persisted);
        Context.hearsOfARestart = true;
        check("kept over a restart", ScionJobService.schedule("sync", true, 0) == null && jobs.pending.get(first).persisted);
        check("no overflow", ScionJobService.schedule("sync", false, Integer.MAX_VALUE) == null
                && jobs.pending.get(first).latency == Integer.MAX_VALUE * 1000L);

        // As the documentation of `background` does it: the next run first, then the work.
        CountDownLatch asked = new CountDownLatch(1), go = new CountDownLatch(1);
        handler = (run, task) -> {
            check("storage has a place", "/data/files".equals(android.system.Os.ENV.get("SCION_APP_DATA_DIR")));
            check("the name comes back", task.equals("sync"));
            check("asked from inside", ScionJobService.schedule("sync", false, 60) == null);
            check("and once more", ScionJobService.schedule("sync", false, 90) == null);
            asked.countDown();
            try { go.await(); } catch (InterruptedException e) { throw new RuntimeException(e); }
            ScionJobService.finished(run, true);
            ScionJobService.finished(run, true);
        };
        jobs.start(jobs.pending.get(first));
        check("the handler ran", asked.await(60, TimeUnit.SECONDS));
        check("asking for the next run did not stop this one", jobs.running != null && expired.isEmpty());
        int second = only(jobs);
        check("the last request holds", second != first && jobs.pending.get(second).latency == 90_000L);
        go.countDown();
        check("reported", service.finished.poll(60, TimeUnit.SECONDS) == first);
        check("once", service.finished.poll(100, TimeUnit.MILLISECONDS) == null);
        jobs.running = null;
        // Asked from the screen now, the same task takes one place again.
        check("from the screen", ScionJobService.schedule("sync", false, 5) == null);
        check("one place", only(jobs) == first);

        // The system takes the time back.
        CountDownLatch started = new CountDownLatch(1);
        long[] seen = {0};
        handler = (run, task) -> { seen[0] = run; started.countDown(); };
        JobInfo job = jobs.pending.get(first);
        jobs.start(job);
        check("started", started.await(60, TimeUnit.SECONDS));
        jobs.stop(first);
        check("told", expired.poll(60, TimeUnit.SECONDS) == seen[0]);
        ScionJobService.finished(seen[0], false);
        check("a stopped job is not answered", service.finished.isEmpty());

        // A library without the natives, or a handler that threw into Java.
        handler = (run, task) -> { throw new UnsatisfiedLinkError("nativeRun"); };
        jobs.start(job);
        check("given up, not left to time out", service.finished.poll(60, TimeUnit.SECONDS) == first);

        jobs.pending.clear();
        // The two names have one hash.
        check("Aa", ScionJobService.schedule("Aa", false, 1) == null);
        String refused = ScionJobService.schedule("BB", false, 1);
        check("two tasks with one number: " + refused, refused != null && refused.contains("`Aa`"));
        jobs.undeclared = true;
        refused = ScionJobService.schedule("sync", false, 1);
        check("not in the manifest: " + refused, refused != null && refused.contains("background-tasks"));
        System.out.println("OK");
    }
}
"#,
    ),
];

#[test]
fn a_background_task_runs_ends_once_and_may_ask_for_its_next_run() {
    // The natives have no library here, so the harness is called in their place.
    let mut service = runner("ScionJobService");
    for (native, body) in [
        (
            "private static native void nativeRun(Context app, long run, String task);",
            "private static void nativeRun(Context app, long run, String task) { Harness.handler.run(run, task); }",
        ),
        (
            "private static native void nativeExpire(long run);",
            "private static void nativeExpire(long run) { Harness.expired.add(run); }",
        ),
    ] {
        assert_eq!(service.matches(native).count(), 1, "{native}");
        service = service.replace(native, body);
    }
    let start = runner("ScionStart");
    let mut files = JOB_STUBS.to_vec();
    files.push(("dev/scion/runner/ScionStart.java", &start));
    files.push(("dev/scion/runner/ScionJobService.java", &service));
    run_harness("job-service", &files);
}

const TOUCH_STUBS: [(&str, &str); 7] = [
    ("android/graphics/Rect.java", "package android.graphics; public class Rect {}"),
    (
        "android/graphics/Region.java",
        r#"
package android.graphics;
public class Region {
    public final int left, top, right, bottom;
    public Region(int l, int t, int r, int b) { left = l; top = t; right = r; bottom = b; }
}
"#,
    ),
    (
        "android/view/MotionEvent.java",
        r#"
package android.view;
public class MotionEvent {
    public static final int ACTION_DOWN = 0, ACTION_UP = 1, ACTION_MOVE = 2, ACTION_CANCEL = 3;
    public static final int ACTION_HOVER_MOVE = 7, ACTION_HOVER_ENTER = 9, ACTION_HOVER_EXIT = 10;
    private int action; private float x, y;
    public MotionEvent(int action, float x, float y) { this.action = action; this.x = x; this.y = y; }
    public int getActionMasked() { return action; }
    public void setAction(int action) { this.action = action; }
    public float getX() { return x; }
    public float getY() { return y; }
    public void setLocation(float x, float y) { this.x = x; this.y = y; }
}
"#,
    ),
    (
        "android/view/View.java",
        r#"
package android.view;
public class View {
    public static final int VISIBLE = 0, GONE = 8;
    public final String name; public int left, top, width, height, visibility; public float translationX, translationY;
    public final StringBuilder got = new StringBuilder();
    public View(String name, int left, int top, int width, int height) {
        this.name = name; this.left = left; this.top = top; this.width = width; this.height = height;
    }
    public int getWidth() { return width; }
    public int getHeight() { return height; }
    public float getX() { return left + translationX; }
    public float getY() { return top + translationY; }
    public int getVisibility() { return visibility; }
    public boolean dispatchTouchEvent(MotionEvent e) { return note("t", e); }
    public boolean dispatchGenericMotionEvent(MotionEvent e) { return note("h", e); }
    private boolean note(String kind, MotionEvent e) {
        got.append(kind).append(e.getActionMasked()).append('@').append((int) e.getX()).append(',').append((int) e.getY()).append(' ');
        return true;
    }
}
"#,
    ),
    (
        "android/view/ViewGroup.java",
        r#"
package android.view;
public class ViewGroup extends View {
    public final java.util.ArrayList<View> children = new java.util.ArrayList<>();
    private TouchDelegate delegate;
    public ViewGroup(int width, int height) { super("group", 0, 0, width, height); }
    public int getChildCount() { return children.size(); }
    public View getChildAt(int i) { return children.get(i); }
    public void setTouchDelegate(TouchDelegate d) { delegate = d; }
    public TouchDelegate getTouchDelegate() { return delegate; }
    public ViewGroup getResources() { return this; }
    public Metrics getDisplayMetrics() { return new Metrics(); }
    public static class Metrics { public float density = 2f; }
}
"#,
    ),
    (
        "android/view/TouchDelegate.java",
        r#"
package android.view;
import android.view.accessibility.AccessibilityNodeInfo.TouchDelegateInfo;
public class TouchDelegate {
    public TouchDelegate(android.graphics.Rect bounds, View view) {}
    public boolean onTouchEvent(MotionEvent e) { return false; }
    public boolean onTouchExplorationHoverEvent(MotionEvent e) { return false; }
    public TouchDelegateInfo getTouchDelegateInfo() { return null; }
}
"#,
    ),
    (
        "android/view/accessibility/AccessibilityNodeInfo.java",
        r#"
package android.view.accessibility;
import java.util.Map;
public class AccessibilityNodeInfo {
    public static final class TouchDelegateInfo {
        public final Map<android.graphics.Region, android.view.View> map;
        public TouchDelegateInfo(Map<android.graphics.Region, android.view.View> map) {
            if (map.isEmpty()) throw new IllegalArgumentException();
            this.map = map;
        }
    }
}
"#,
    ),
];

/// A row 200 px high at density 2, so that a finger is 96 px, with two switches 64 px high in it.
const TOUCH_HARNESS: &str = r#"
package dev.scion.runner;
import android.graphics.Region;
import android.view.*;
public final class Harness {
    private static void check(String what, boolean holds) { if (!holds) throw new AssertionError(what); }
    private static void got(String what, View view, String want) {
        String is = view.got.toString().trim();
        view.got.setLength(0);
        check(what + ": wanted `" + want + "`, got `" + is + "`", is.equals(want));
    }
    private static boolean send(ViewGroup row, int action, float x, float y) {
        MotionEvent e = new MotionEvent(action, x, y);
        boolean taken = row.getTouchDelegate().onTouchEvent(e);
        check("the event is given back as it came", e.getX() == x && e.getY() == y && e.getActionMasked() == action);
        return taken;
    }
    public static void main(String[] args) {
        ViewGroup row = new ViewGroup(400, 200);
        View text = new View("text", 0, 0, 100, 40);
        View wifi = new View("switch", 200, 50, 104, 64);
        View sync = new View("switch", 200, 130, 104, 64);
        row.children.add(text); row.children.add(wifi); row.children.add(sync);
        ScionTouchRoom.make(row, child -> child.name.equals("switch"));
        TouchDelegate made = row.getTouchDelegate();
        ScionTouchRoom.make(row, child -> false);
        check("one for the whole row", row.getTouchDelegate() == made);

        // 96 px need 16 more above and below 64. It is wide enough already.
        check("above", send(row, MotionEvent.ACTION_DOWN, 210, 35) && send(row, MotionEvent.ACTION_UP, 212, 36));
        got("at the nearest point inside", wifi, "t0@10,0 t1@12,0");
        check("too far above", !send(row, MotionEvent.ACTION_DOWN, 210, 33));
        check("beside it", !send(row, MotionEvent.ACTION_DOWN, 199, 60));
        check("text is no control", !send(row, MotionEvent.ACTION_DOWN, 50, 45));
        got("nothing", wifi, "");
        // Between the two, both reach: the one on top has it.
        check("between", send(row, MotionEvent.ACTION_DOWN, 210, 118));
        got("the upper", wifi, "");
        got("the lower", sync, "t0@10,0");
        // A finger that slides off lets go, as it does on the control itself.
        send(row, MotionEvent.ACTION_MOVE, 210, 400);
        send(row, MotionEvent.ACTION_UP, 210, 400);
        got("slid off", sync, "t2@10,270 t1@10,270");
        check("the finger is up", !send(row, MotionEvent.ACTION_MOVE, 210, 118));
        // An animation moves the room too.
        wifi.translationY = -30;
        check("moved", send(row, MotionEvent.ACTION_DOWN, 210, 5));
        got("moved with it", wifi, "t0@10,0");
        send(row, MotionEvent.ACTION_CANCEL, 210, 5);
        got("cancelled", wifi, "t3@10,0");
        wifi.translationY = 0;

        // What TalkBack is told, and a finger that explores.
        int rooms = 0;
        for (java.util.Map.Entry<Region, View> room : made.getTouchDelegateInfo().map.entrySet()) {
            Region r = room.getKey();
            check("a room of 48 dp", r.bottom - r.top == 96 && r.right - r.left == 104 && r.top == room.getValue().top - 16);
            rooms++;
        }
        check("two rooms", rooms == 2);
        made.onTouchExplorationHoverEvent(new MotionEvent(MotionEvent.ACTION_HOVER_ENTER, 210, 40));
        made.onTouchExplorationHoverEvent(new MotionEvent(MotionEvent.ACTION_HOVER_MOVE, 210, 190));
        made.onTouchExplorationHoverEvent(new MotionEvent(MotionEvent.ACTION_HOVER_EXIT, 210, 190));
        got("explored and left", wifi, "h9@10,0 h10@10,140");
        got("entered", sync, "h9@10,60 h10@10,60");

        wifi.visibility = sync.visibility = View.GONE;
        check("not for one that is hidden", !send(row, MotionEvent.ACTION_DOWN, 210, 80));
        check("nothing to tell, and no crash", made.getTouchDelegateInfo() == null);
        System.out.println("OK");
    }
}
"#;

#[test]
fn a_finger_beside_a_switch_hits_it_and_no_frame_changes() {
    let room = runner("ScionTouchRoom");
    let mut files = TOUCH_STUBS.to_vec();
    files.push(("dev/scion/runner/Harness.java", TOUCH_HARNESS));
    files.push(("dev/scion/runner/ScionTouchRoom.java", &room));
    run_harness("touch-room", &files);
}

const PICK_STUBS: [(&str, &str); 5] = [
    (
        "android/app/Activity.java",
        "package android.app; public class Activity { public static final int RESULT_OK = -1, RESULT_CANCELED = 0; }",
    ),
    ("android/net/Uri.java", "package android.net; public class Uri { public final String it; public Uri(String it) { this.it = it; } }"),
    (
        "android/content/ClipData.java",
        r#"
package android.content;
import android.net.Uri;
public class ClipData {
    private final Uri[] uris;
    public ClipData(Uri... uris) { this.uris = uris; }
    public int getItemCount() { return uris.length; }
    public Item getItemAt(int i) { return new Item(uris[i]); }
    public static class Item {
        private final Uri uri;
        Item(Uri uri) { this.uri = uri; }
        public Uri getUri() { return uri; }
    }
}
"#,
    ),
    (
        "android/content/Intent.java",
        r#"
package android.content;
import android.net.Uri;
public class Intent {
    private final Uri data; private final ClipData clip;
    public Intent(Uri data, ClipData clip) { this.data = data; this.clip = clip; }
    public Uri getData() { return data; }
    public ClipData getClipData() { return clip; }
}
"#,
    ),
    (
        "dev/scion/runner/Harness.java",
        r#"
package dev.scion.runner;
import android.app.Activity;
import android.content.ClipData;
import android.content.Intent;
import android.net.Uri;
public final class Harness {
    private static void expect(String what, int result, Intent data, String want) {
        String got = ScionPicks.records(result, data, (records, uri) -> {
            records.append(uri.it.length() > 4 ? "" : uri.it);
            if (uri.it.equals("gone!")) throw new java.io.IOException("no\tspace\nleft");
            if (uri.it.equals("theirs")) throw new SecurityException("not yours");
            records.append("\tmime\n");
        });
        if (!got.equals(want)) throw new AssertionError(what + ": wanted <" + want + ">, got <" + got + ">");
    }
    private static Intent one(String uri) { return new Intent(new Uri(uri), null); }
    /** What a copy came to, and whether a file is there after it. */
    private static String copied(java.io.InputStream from, java.io.File dest) {
        String came;
        try {
            came = ScionPicks.copy(from, dest) + " bytes";
        } catch (java.io.IOException e) {
            came = e.getMessage();
        }
        return came + ", " + (dest.exists() ? dest.length() : "nothing") + " there";
    }
    private static void expect(String want, String got) {
        if (!got.equals(want)) throw new AssertionError("wanted <" + want + ">, got <" + got + ">");
    }
    private static void copies() throws java.io.IOException {
        java.io.File dir = java.nio.file.Files.createTempDirectory("scion-picks").toFile();
        java.io.File dest = new java.io.File(dir, "a");
        expect("9000 bytes, 9000 there", copied(new java.io.ByteArrayInputStream(new byte[9000]), dest));
        dest.delete();
        // The other app stops halfway.
        java.io.InputStream halfway = new java.io.InputStream() {
            private int left = 9000;
            @Override public int read() throws java.io.IOException {
                if (left-- == 0) throw new java.io.IOException("gone");
                return 1;
            }
            @Override public int read(byte[] b, int off, int len) throws java.io.IOException {
                if (left <= 0) throw new java.io.IOException("gone");
                int n = Math.min(len, left);
                left -= n;
                return n;
            }
        };
        expect("gone, nothing there", copied(halfway, dest));
        expect("the app that has it gave no file, nothing there", copied(null, dest));
        String full = copied(new java.io.ByteArrayInputStream(new byte[1]), new java.io.File(dir, "no/such/dir"));
        if (!full.endsWith(", nothing there") || full.contains("bytes")) throw new AssertionError(full);
        dir.delete();
    }
    public static void main(String[] args) throws Exception {
        copies();
        Uri a = new Uri("a"), b = new Uri("b"), gone = new Uri("gone!");
        expect("a cancel", Activity.RESULT_CANCELED, null, "");
        expect("a cancel with data", Activity.RESULT_CANCELED, one("a"), "");
        expect("one", Activity.RESULT_OK, one("a"), "a\tmime\n");
        expect("two", Activity.RESULT_OK, new Intent(null, new ClipData(a, b)), "a\tmime\nb\tmime\n");
        // Something was chosen, or something went wrong. Neither is a cancel.
        expect("one that cannot be read", Activity.RESULT_OK, one("gone!"), "\tjava.io.IOException: no space left\n");
        expect("one of another user", Activity.RESULT_OK, one("theirs"), "\tjava.lang.SecurityException: not yours\n");
        expect("one of two", Activity.RESULT_OK, new Intent(null, new ClipData(a, gone)), "a\tmime\n\tjava.io.IOException: no space left\n");
        expect("an item with no address", Activity.RESULT_OK, new Intent(null, new ClipData((Uri) null)), "\tan item came without an address\n");
        expect("no data", Activity.RESULT_OK, null, "\tthe picker answered and named nothing\n");
        expect("empty data", Activity.RESULT_OK, new Intent(null, null), "\tthe picker answered and named nothing\n");
        expect("a result of its own", 7, one("a"), "\tthe picker ended with result 7\n");
        System.out.println("OK");
    }
}
"#,
    ),
];

#[test]
fn a_pick_that_failed_is_not_told_as_a_cancel() {
    let picks = runner("ScionPicks");
    let mut files = PICK_STUBS.to_vec();
    files.push(("dev/scion/runner/ScionPicks.java", &picks));
    run_harness("picks", &files);
}

/// A page that grows out of a card is worked out in Rust for iOS and in Java for Android. Both have to draw it the same way.
#[test]
fn a_page_is_drawn_in_java_as_it_is_in_rust() {
    use scion_layout::motion::page::{PageFlight, PagePose, PAGE_SPRING, hand_over};

    let numbers = |pose: PagePose| {
        let [left, top, width, height] = pose.seen;
        vec![pose.scale, pose.x, pose.y, left, top, width, height, pose.radius]
    };
    let list = |values: &[f32]| values.iter().map(|v| format!("{v:?}f")).collect::<Vec<_>>().join(", ");
    let size = (1170.0, 2532.0);
    let (picture, card) = ([0.0, -90.0, 1170.0, 1260.0], [72.0, 1500.0, 480.0, 660.0]);
    let open = PagePose::open(size);
    let on_card = PagePose::on_card(size, Some(picture), card, 60.0);
    let held = open.dragged(size, (30.0, 900.0), (200.0, 40.0));
    let flight = PageFlight::new(held, on_card, PAGE_SPRING, (900.0, 1200.0), true);
    let ([left, top, width, height], radius) = held.mask(size);
    let (seen, under) = hand_over(0.95);
    let size_and = |rest: &str| format!("{}, {rest}", list(&[size.0, size.1]));
    let array = |values: &[f32]| format!("new float[] {{{}}}", list(values));

    let cases = [
        ("open", format!("ScionPage.Pose.open({})", list(&[size.0, size.1])), numbers(open)),
        (
            "on the card",
            format!("ScionPage.Pose.onCard({})", size_and(&format!("{}, {}, 60f", array(&picture), array(&card)))),
            numbers(on_card),
        ),
        (
            "without a picture",
            format!("ScionPage.Pose.onCard({})", size_and(&format!("null, {}, 60f", array(&card)))),
            numbers(PagePose::on_card(size, None, card, 60.0)),
        ),
        ("held", format!("ScionPage.Pose.dragged({}, {}, 30f, 900f, 200f, 40f, 1f)", array(&numbers(open)), list(&[size.0, size.1])), numbers(held)),
        ("away", format!("ScionPage.Pose.away({}, {})", array(&numbers(held)), list(&[size.0, size.1])), numbers(held.away(size))),
        (
            "past the card",
            format!("ScionPage.Pose.toward({}, {}, 1.02f)", array(&numbers(held)), array(&numbers(on_card))),
            numbers(held.toward(on_card, 1.02)),
        ),
        (
            "mask",
            format!("ScionPage.Pose.mask({}, {})", array(&numbers(held)), list(&[size.0, size.1])),
            vec![left, top, left + width, top + height, radius],
        ),
        (
            "launch",
            format!("new float[] {{ScionPage.Pose.launch({}, {}, 900f, 1200f)}}", array(&numbers(held)), array(&numbers(on_card))),
            vec![flight.launch],
        ),
        ("hand over", "ScionPage.Pose.handOver(0.95f)".to_owned(), vec![seen, under]),
    ];
    let checks: String = cases
        .iter()
        .map(|(name, call, expected)| format!("        same(\"{name}\", {call}, {});\n", array(expected)))
        .collect();

    let source = runner("ScionPage");
    let (_, pose) = source.split_once("    static final class Pose {\n").expect("the arithmetic");
    let pose = pose.split_once("\n    }\n").expect("its end").0;
    let page = format!("package dev.scion.runner; final class ScionPage {{ static final class Pose {{\n{pose}\n}} }}");
    let harness = format!(
        r#"
package dev.scion.runner;
public class Harness {{
    static void same(String what, float[] is, float[] should) {{
        if (is.length != should.length) throw new AssertionError(what + ": " + is.length);
        for (int i = 0; i < is.length; i++) {{
            if (!(Math.abs(is[i] - should[i]) < 0.02f)) throw new AssertionError(what + " " + i + ": " + is[i] + ", not " + should[i]);
        }}
    }}
    public static void main(String[] args) {{
{checks}        System.out.println("OK");
    }}
}}
"#
    );
    run_harness("page", &[("dev/scion/runner/ScionPage.java", &page), ("dev/scion/runner/Harness.java", &harness)]);

    let mounter = runner("ScionViewMounter");
    for line in [
        format!("PAGE_RESPONSE = {:.2}f;", PAGE_SPRING.response),
        format!("PAGE_DAMPING = {:.2}f;", PAGE_SPRING.damping_ratio),
    ] {
        assert!(mounter.contains(&line), "{line}");
    }
}

/// What of Android's views a page or a picture that zooms touches. A view is laid out when the test says so.
const VIEW_STUBS: [(&str, &str); 14] = [
    ("android/content/Context.java", "package android.content; public class Context {}"),
    ("android/graphics/drawable/Drawable.java", "package android.graphics.drawable; public class Drawable { public int getIntrinsicWidth() { return 0; } public int getIntrinsicHeight() { return 0; } }"),
    ("android/graphics/Rect.java", r#"
package android.graphics;
public class Rect {
    public int left, top, right, bottom;
    public Rect(int l, int t, int r, int b) { left = l; top = t; right = r; bottom = b; }
    public int width() { return right - left; }
    public int height() { return bottom - top; }
}"#),
    ("android/graphics/Outline.java", r#"
package android.graphics;
public class Outline {
    public int left, top, right, bottom;
    public void setRoundRect(int l, int t, int r, int b, float radius) { left = l; top = t; right = r; bottom = b; }
}"#),
    ("android/graphics/Matrix.java", r#"
package android.graphics;
public class Matrix {
    public float scale, x, y;
    public Matrix(float scale, float x, float y) { this.scale = scale; this.x = x; this.y = y; }
    public void mapPoints(float[] at) { at[0] = at[0] * scale + x; at[1] = at[1] * scale + y; }
}"#),
    ("android/os/SystemClock.java", "package android.os; public class SystemClock { public static long now; public static long uptimeMillis() { return now; } }"),
    ("android/view/ViewParent.java", "package android.view; public interface ViewParent { ViewParent getParent(); void requestDisallowInterceptTouchEvent(boolean keep); }"),
    ("android/view/ViewOutlineProvider.java", "package android.view; public abstract class ViewOutlineProvider { public abstract void getOutline(View view, android.graphics.Outline outline); }"),
    ("android/view/ViewTreeObserver.java", r#"
package android.view;
public class ViewTreeObserver {
    public interface OnPreDrawListener { boolean onPreDraw(); }
    private final java.util.List<OnPreDrawListener> all = new java.util.ArrayList<>();
    public void addOnPreDrawListener(OnPreDrawListener one) { all.add(one); }
    public void removeOnPreDrawListener(OnPreDrawListener one) { all.remove(one); }
    public void draws() { for (OnPreDrawListener one : new java.util.ArrayList<>(all)) one.onPreDraw(); }
    public int waiting() { return all.size(); }
}"#),
    ("android/view/View.java", r#"
package android.view;
public class View {
    public interface OnTouchListener { boolean onTouch(View v, MotionEvent e); }
    public static final ViewTreeObserver TREE = new ViewTreeObserver();
    public ViewGroup parent;
    public int left, top, width, height, clicks;
    public boolean laidOut;
    public float scale = 1f, x, y, alpha = 1f;
    public boolean clips;
    public ViewOutlineProvider outline;
    /** As a layout pass of Android does, some time after the frame was applied. */
    public void layout(int l, int t, int w, int h) { left = l; top = t; width = w; height = h; laidOut = true; }
    public android.content.Context getContext() { return null; }
    public ViewParent getParent() { return parent; }
    public ViewTreeObserver getViewTreeObserver() { return TREE; }
    public boolean isLaidOut() { return laidOut; }
    public boolean isLayoutRequested() { return !laidOut; }
    public boolean isShown() { return true; }
    public int getWidth() { return width; }
    public int getHeight() { return height; }
    public int getLeft() { return left; }
    public int getTop() { return top; }
    public float getScaleX() { return scale; }
    public void setScaleX(float to) { scale = to; }
    public void setScaleY(float to) {}
    public void setTranslationX(float to) { x = to; }
    public void setTranslationY(float to) { y = to; }
    public float getAlpha() { return alpha; }
    public void setAlpha(float to) { alpha = to; }
    public boolean getClipToOutline() { return clips; }
    public void setClipToOutline(boolean to) { clips = to; }
    public ViewOutlineProvider getOutlineProvider() { return outline; }
    public void setOutlineProvider(ViewOutlineProvider to) { outline = to; }
    public void invalidateOutline() {}
    public void getLocationInWindow(int[] at) { at[0] = left; at[1] = top; }
    /** Drawn larger or smaller around its middle. */
    public android.graphics.Matrix getMatrix() {
        return new android.graphics.Matrix(scale, width / 2f * (1f - scale) + x, height / 2f * (1f - scale) + y);
    }
    public boolean hasOnClickListeners() { return true; }
    public boolean performClick() { clicks++; return true; }
    public boolean performLongClick() { return true; }
}"#),
    ("android/view/ViewGroup.java", r#"
package android.view;
public class ViewGroup extends View implements ViewParent {
    public void requestDisallowInterceptTouchEvent(boolean keep) {}
    public void offsetDescendantRectToMyCoords(View view, android.graphics.Rect rect) {
        for (View at = view; at != this; at = at.parent) {
            rect.left += at.left; rect.right += at.left; rect.top += at.top; rect.bottom += at.top;
        }
    }
}"#),
    ("android/view/MotionEvent.java", r#"
package android.view;
public class MotionEvent {
    public static final int ACTION_DOWN = 0, ACTION_UP = 1, ACTION_MOVE = 2, ACTION_CANCEL = 3, ACTION_POINTER_DOWN = 5, ACTION_POINTER_UP = 6;
    public int action; public long time; public float[] at;
    public MotionEvent(int action, long time, float x, float y) { this.action = action; this.time = time; at = new float[] {x, y}; }
    public static MotionEvent obtain(MotionEvent e) { return new MotionEvent(e.action, e.time, e.at[0], e.at[1]); }
    public void transform(android.graphics.Matrix by) { by.mapPoints(at); }
    public void recycle() {}
    public int getActionMasked() { return action; }
    public int getActionIndex() { return 0; }
    public int getPointerCount() { return 1; }
    public long getEventTime() { return time; }
    public float getX() { return at[0]; }
    public float getY() { return at[1]; }
    public float getX(int i) { return at[0]; }
    public float getY(int i) { return at[1]; }
}"#),
    ("android/view/ViewConfiguration.java", "package android.view; public class ViewConfiguration { public static ViewConfiguration get(android.content.Context c) { return new ViewConfiguration(); } public int getScaledTouchSlop() { return 24; } }"),
    ("android/widget/ImageView.java", r#"
package android.widget;
public class ImageView extends android.view.View {
    public enum ScaleType { FIT_CENTER }
    public ScaleType getScaleType() { return null; }
    public android.graphics.drawable.Drawable getDrawable() { return null; }
}"#),
];

/// Android lays a page out some time after the frame that mounted it was applied. One that set out before had no size, was cut
/// to nothing, and stayed so until its flight was over.
#[test]
fn a_page_waits_for_its_size_before_it_grows_out_of_its_card() {
    let page = runner("ScionPage");
    let mut files = VIEW_STUBS.to_vec();
    files.extend([
        ("android/animation/Animator.java", "package android.animation; public class Animator {}"),
        ("android/animation/AnimatorListenerAdapter.java", "package android.animation; public class AnimatorListenerAdapter { public void onAnimationEnd(Animator a) {} }"),
        ("android/animation/ValueAnimator.java", r#"
package android.animation;
public class ValueAnimator extends Animator {
    public interface AnimatorUpdateListener { void onAnimationUpdate(ValueAnimator a); }
    public static ValueAnimator last;
    private float end, at; private AnimatorUpdateListener told; private AnimatorListenerAdapter ended;
    public static ValueAnimator ofFloat(float from, float to) { last = new ValueAnimator(); last.end = to; return last; }
    public void setInterpolator(Object none) {}
    public void setDuration(long ms) {}
    public void addUpdateListener(AnimatorUpdateListener l) { told = l; }
    public void addListener(AnimatorListenerAdapter l) { ended = l; }
    public Object getAnimatedValue() { return at; }
    public void start() { go(0f); }
    public void cancel() { ended.onAnimationEnd(this); }
    /** A part of the way, and its end when that is all of it. */
    public void go(float part) { at = end * part; told.onAnimationUpdate(this); if (part >= 1f) ended.onAnimationEnd(this); }
}"#),
        ("dev/scion/runner/ScionViewMounter.java", r#"
package dev.scion.runner;
class ScionViewMounter {
    void pace(android.view.View v, long ms) {}
    /** Evenly from one end to the other in a second. */
    static class HeroFlight {
        static float settle(float response, float damping) { return 1f; }
        static float[] state(float response, float damping, float launch, float t) { return new float[] {1f - t, -1f}; }
    }
}"#),
        ("dev/scion/runner/ScionPage.java", &page),
        ("dev/scion/runner/Harness.java", r#"
package dev.scion.runner;
import android.animation.ValueAnimator;
import android.graphics.Outline;
import android.view.View;
import android.view.ViewGroup;
public class Harness {
    static ViewGroup host = new ViewGroup(), page; static View card, picture;
    static void check(boolean is, String what) { if (!is) throw new AssertionError(what); }
    static void near(float is, float should, String what) { check(Math.abs(is - should) < 1.5f, what + ": " + is + ", not " + should); }
    static View in(ViewGroup parent, View view) { view.parent = parent; return view; }
    /** What is seen of the page, in the lengths of the screen. */
    static float[] seen() {
        if (!page.clips) return new float[] {page.x, page.y, page.width, page.height};
        Outline cut = new Outline(); page.outline.getOutline(page, cut);
        float[] a = {cut.left, cut.top}, b = {cut.right, cut.bottom};
        page.getMatrix().mapPoints(a); page.getMatrix().mapPoints(b);
        return new float[] {a[0], a[1], b[0] - a[0], b[1] - a[1]};
    }
    static void sees(String what, float... should) {
        float[] is = seen();
        for (int i = 0; i < 4; i++) near(is[i], should[i], what + " " + i);
    }
    static ScionPage mounted() {
        host = new ViewGroup(); host.layout(0, 0, 1000, 2000);
        card = in(host, new View()); card.layout(500, 1200, 400, 400);
        page = (ViewGroup) in(host, new ViewGroup()); picture = in(page, new View());
        return new ScionPage(new ScionViewMounter(), page, card, picture, 0f, 1f);
    }
    static void laidOut() { page.layout(0, 0, 1000, 2000); picture.layout(0, 0, 1000, 1000); View.TREE.draws(); }
    public static void main(String[] args) {
        ScionPage it = mounted();
        it.openOut(0.4f, 0.9f);
        check(it.isFlying(), "it is on its way as soon as it was told to go");
        laidOut();
        sees("at first it is on its card", 500, 1200, 400, 400);
        ValueAnimator.last.go(0.5f);
        sees("half way", 250, 600, 700, 1200);
        near(page.alpha * 10f, 10f, "and it is seen");
        ValueAnimator.last.go(1f);
        check(!page.clips && page.scale == 1f && page.alpha == 1f && card.alpha == 1f && !it.isFlying(), "it is in its place");

        // The phone is turned, and then a finger takes the page: it is as large as it is now.
        page.layout(0, 0, 2000, 1000);
        it.take(0f, 500f);
        sees("after a turn", 0, 0, 2000, 1000);
        it.detach();

        // It is sent back before it was ever drawn: it does not set out afterwards.
        it = mounted();
        it.openOut(0.4f, 0.9f);
        it.finish();
        ValueAnimator before = ValueAnimator.last;
        laidOut();
        check(ValueAnimator.last == before && !it.isFlying() && View.TREE.waiting() == 0, "nothing waits any more");

        // A page that has its size sets out at once.
        it = mounted(); laidOut();
        it.openOut(0.4f, 0.9f);
        sees("at once", 500, 1200, 400, 400);
        System.out.println("OK");
    }
}"#),
    ]);
    run_harness("page-opens", &files);
}

/// A picture that is zoomed in moves with the finger, so in its own space the finger stays where it is. Android's detector,
/// which has that space, took a quick drag for a tap.
#[test]
fn a_drag_of_an_enlarged_picture_is_no_tap() {
    let zoom = runner("ScionZoom");
    let mut files = VIEW_STUBS.to_vec();
    files.extend([
        ("android/view/accessibility/AccessibilityNodeInfo.java", r#"
package android.view.accessibility;
public class AccessibilityNodeInfo {
    public static class AccessibilityAction { public AccessibilityAction(int id, String said) {} }
    public void addAction(AccessibilityAction action) {}
}"#),
        ("android/view/GestureDetector.java", r#"
package android.view;
/** As Android's: a finger that never left the slop was a tap, and a second one within 300 ms makes it a double tap. */
public class GestureDetector {
    public static class SimpleOnGestureListener {
        public boolean onDoubleTap(MotionEvent e) { return false; }
        public boolean onSingleTapConfirmed(MotionEvent e) { return false; }
        public boolean onSingleTapUp(MotionEvent e) { return false; }
        public void onLongPress(MotionEvent e) {}
    }
    private final SimpleOnGestureListener told; private MotionEvent down, lifted; private boolean near;
    public GestureDetector(android.content.Context c, SimpleOnGestureListener told) { this.told = told; }
    public void setOnDoubleTapListener(Object none) {}
    public boolean onTouchEvent(MotionEvent e) {
        if (e.action == MotionEvent.ACTION_DOWN) {
            if (lifted != null && e.time - lifted.time < 300) { lifted = null; near = false; told.onDoubleTap(e); return true; }
            down = MotionEvent.obtain(e); near = true;
        } else if (Math.hypot(e.getX() - down.getX(), e.getY() - down.getY()) > 24) {
            near = false;
        }
        if (e.action == MotionEvent.ACTION_UP && near) { lifted = MotionEvent.obtain(e); told.onSingleTapUp(e); }
        return true;
    }
    public void noSecondOneCame() { if (lifted != null) told.onSingleTapConfirmed(lifted); lifted = null; }
}"#),
        ("dev/scion/runner/ScionVelocity.java", "package dev.scion.runner; class ScionVelocity { void reset() {} void add(double t, float x, float y) {} float[] velocity() { return new float[2]; } }"),
        ("dev/scion/runner/ScionZoom.java", &zoom),
        ("dev/scion/runner/Harness.java", r#"
package dev.scion.runner;
import android.view.GestureDetector;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
public class Harness {
    static View picture = new View(); static ScionZoom zoom; static float doubleX, doubleY; static long now;
    static void check(boolean is, String what) { if (!is) throw new AssertionError(what); }
    /** A finger at a point of the parent, which the picture hears of in its own space. */
    static void finger(int action, float x, float y) {
        android.graphics.Matrix at = picture.getMatrix();
        zoom.onTouch(picture, new MotionEvent(action, now, (x - at.x) / at.scale, (y - at.y) / at.scale));
        now += 10;
    }
    static void drag(float dx) {
        finger(MotionEvent.ACTION_DOWN, 700, 500);
        for (int i = 1; i <= 20; i++) finger(MotionEvent.ACTION_MOVE, 700 + dx * i / 20f, 500);
        finger(MotionEvent.ACTION_UP, 700 + dx, 500);
    }
    static void tap() { finger(MotionEvent.ACTION_DOWN, 700, 500); finger(MotionEvent.ACTION_UP, 700, 500); }
    static void quiet() throws Exception {
        java.lang.reflect.Field taps = ScionZoom.class.getDeclaredField("taps"); taps.setAccessible(true);
        ((GestureDetector) taps.get(zoom)).noSecondOneCame(); now += 1000;
    }
    public static void main(String[] args) throws Exception {
        picture.parent = new ViewGroup(); picture.layout(0, 0, 1000, 1000);
        // What Rust does about it: the picture goes with the finger.
        zoom = new ScionZoom(picture, false, true, "", "", 1f, (phase, x, y, dx, dy, by, turn, vx, vy) -> {
            if (phase == 1) { picture.x += dx; picture.y += dy; }
            if (phase == 4) { doubleX = x; doubleY = y; }
        });
        tap(); quiet();
        check(picture.clicks == 1, "a tap at its own size");
        picture.scale = 3f;
        drag(-300f); quiet();
        // It sets out once the finger has left the slop.
        check(picture.x <= -250f, "it went with the finger: " + picture.x);
        check(picture.clicks == 1, "a drag was told as a tap");
        tap(); quiet();
        check(picture.clicks == 2, "a tap when it is large");
        tap(); tap(); quiet();
        check(picture.clicks == 2, "a double tap is no tap");
        check(Math.abs(doubleX - 200f) < 0.5f && Math.abs(doubleY) < 0.5f, "and is where the fingers were, from the middle: " + doubleX + ", " + doubleY);
        System.out.println("OK");
    }
}"#),
    ]);
    run_harness("zoom-taps", &files);
}

/// A card that goes with the finger hardly moves in its own space, and there a flick at 1,500 pixels a second was told as 14. And
/// when the first of two fingers lifted, the drag jumped to the other one.
#[test]
fn a_drag_has_the_speed_of_its_finger_and_ends_with_it() {
    let mounter = runner("ScionViewMounter");
    let (_, tracker) = mounter.split_once("    private final class MotionPanTracker ").expect("the tracker");
    let tracker = tracker.split_once("\n    }\n").expect("its end").0;
    let around = format!(
        r#"
package dev.scion.runner;
import android.view.*;
class Tracking {{
    static class Host {{
        void dispatchPanMotion(long id, int phase, float x, float y, float vx, float vy) {{ Harness.told.add(new float[] {{phase, x, y, vx, vy}}); if (phase == 1) Harness.card.y = y; }}
    }}
    final Host activity = new Host();
    final float density = 1f;
    void pace(View v, long ms) {{}}
    void raise(View v) {{}}
    final class MotionPanTracker {tracker}
    }}
}}"#
    )
    .replace("ViewConfiguration.get(activity)", "ViewConfiguration.get(null)");
    let velocity = runner("ScionVelocity");
    let mut files: Vec<(&str, &str)> = VIEW_STUBS.iter().copied().filter(|(path, _)| !path.ends_with("/MotionEvent.java") && !path.ends_with("/View.java")).collect();
    let view = VIEW_STUBS.iter().find(|(path, _)| path.ends_with("/View.java")).unwrap().1.replace(
        "public boolean performLongClick()",
        "public boolean onTouchEvent(MotionEvent e) { return true; }\n    public void postDelayed(Runnable r, long ms) {}\n    public void removeCallbacks(Runnable r) {}\n    public boolean performHapticFeedback(int kind) { return true; }\n    public boolean performLongClick()",
    );
    files.extend([
        ("android/view/View.java", view.as_str()),
        ("android/os/Build.java", "package android.os; public class Build { public static class VERSION { public static int SDK_INT = 30; } }"),
        ("android/view/HapticFeedbackConstants.java", "package android.view; public class HapticFeedbackConstants { public static final int LONG_PRESS = 0; }"),
        ("android/view/ViewConfiguration.java", "package android.view; public class ViewConfiguration { public static ViewConfiguration get(android.content.Context c) { return new ViewConfiguration(); } public int getScaledTouchSlop() { return 24; } public static int getLongPressTimeout() { return 400; } }"),
        ("android/view/MotionEvent.java", r#"
package android.view;
/** Fingers at places of the screen, over a view that is somewhere on it. As Android's, the raw place is that of the first one. */
public class MotionEvent {
    public static final int ACTION_DOWN = 0, ACTION_UP = 1, ACTION_MOVE = 2, ACTION_CANCEL = 3, ACTION_POINTER_DOWN = 5, ACTION_POINTER_UP = 6;
    final int action, lifted; final long time; final int[] ids; final float[] ys; final float view;
    public MotionEvent(int action, int lifted, long time, float view, int[] ids, float[] ys) { this.action = action; this.lifted = lifted; this.time = time; this.view = view; this.ids = ids; this.ys = ys; }
    public static MotionEvent obtain(long a, long b, int action, float x, float y, int meta) { return new MotionEvent(action, 0, a, 0, new int[] {0}, new float[] {0}); }
    public void recycle() {}
    public int getActionMasked() { return action; }
    public int getActionIndex() { return lifted; }
    public int getPointerId(int index) { return ids[index]; }
    public int findPointerIndex(int id) { for (int i = 0; i < ids.length; i++) if (ids[i] == id) return i; return -1; }
    public int getHistorySize() { return 0; }
    public float getHistoricalX(int f, int i) { return 0; }
    public float getHistoricalY(int f, int i) { return 0; }
    public long getHistoricalEventTime(int i) { return 0; }
    public long getHistoricalEventTimeNanos(int i) { return 0; }
    public long getEventTime() { return time; }
    public long getEventTimeNanos() { return time * 1000000; }
    public float getRawX() { return 0; }
    public float getRawY() { return ys[0]; }
    public float getX() { return 0; }
    public float getY() { return ys[0] - view; }
    public float getX(int i) { return 0; }
    public float getY(int i) { return ys[i] - view; }
}"#),
        ("dev/scion/runner/ScionVelocity.java", &velocity),
        ("dev/scion/runner/Tracking.java", &around),
        ("dev/scion/runner/Harness.java", r#"
package dev.scion.runner;
import android.view.MotionEvent;
import android.view.View;
public class Harness {
    static final java.util.List<float[]> told = new java.util.ArrayList<>();
    static View card = new View(); static long now;
    static void check(boolean is, String what) { if (!is) throw new AssertionError(what); }
    static void send(View.OnTouchListener to, int action, int lifted, int[] ids, float... ys) { to.onTouch(card, new MotionEvent(action, lifted, now, card.y, ids, ys)); now += 8; }
    static float[] last() { return told.get(told.size() - 1); }
    public static void main(String[] args) {
        Tracking all = new Tracking();
        int[] one = {0}, two = {0, 1}, other = {1};
        // 1,500 pixels a second: 12 every 8 ms.
        View.OnTouchListener drag = all.new MotionPanTracker(1, 1, false);
        send(drag, MotionEvent.ACTION_DOWN, 0, one, 500);
        for (int i = 1; i <= 20; i++) send(drag, MotionEvent.ACTION_MOVE, 0, one, 500 + 12 * i);
        now -= 8;
        send(drag, MotionEvent.ACTION_UP, 0, one, 740);
        check(last()[0] == 2 && Math.abs(last()[4] - 1500f) < 60f, "a flick of 1500 was told as " + last()[4]);

        // A second finger comes, 300 pixels further down, and the first one lifts.
        card.y = 0; told.clear();
        send(drag, MotionEvent.ACTION_DOWN, 0, one, 500);
        for (int i = 1; i <= 5; i++) send(drag, MotionEvent.ACTION_MOVE, 0, one, 500 + 12 * i);
        send(drag, MotionEvent.ACTION_POINTER_DOWN, 1, two, 560, 860);
        send(drag, MotionEvent.ACTION_MOVE, 0, two, 572, 860);
        send(drag, MotionEvent.ACTION_POINTER_UP, 0, two, 572, 860);
        check(last()[0] == 2 && Math.abs(last()[2] - 72f) < 0.5f, "it is let go of where it was: " + last()[0] + ", " + last()[2]);
        int heard = told.size();
        for (int i = 1; i <= 5; i++) send(drag, MotionEvent.ACTION_MOVE, 0, other, 860 + 20 * i);
        send(drag, MotionEvent.ACTION_UP, 0, other, 960);
        check(told.size() == heard, "the other finger moved it by " + last()[2]);

        // The other way round the drag goes on.
        card.y = 0; told.clear();
        send(drag, MotionEvent.ACTION_DOWN, 0, one, 500);
        for (int i = 1; i <= 5; i++) send(drag, MotionEvent.ACTION_MOVE, 0, one, 500 + 12 * i);
        send(drag, MotionEvent.ACTION_POINTER_DOWN, 1, two, 560, 860);
        send(drag, MotionEvent.ACTION_POINTER_UP, 1, two, 560, 860);
        send(drag, MotionEvent.ACTION_MOVE, 0, one, 590);
        check(last()[0] == 1 && Math.abs(last()[2] - 90f) < 0.5f, "the first finger still has it: " + last()[2]);
        System.out.println("OK");
    }
}"#),
    ]);
    run_harness("pan-finger", &files);
}

/// Somebody signs out. The pictures that were loaded for them are deleted, and one that is still on its way is shown to whoever
/// waits for it, and not kept.
#[test]
fn a_sign_out_deletes_the_pictures_and_keeps_none_that_is_on_its_way() {
    let mounter = runner("ScionViewMounter");
    let method = |start: &str| {
        let (_, rest) = mounter.split_once(start).unwrap_or_else(|| panic!("no `{start}`"));
        format!("{start}{}\n    }}\n", rest.split_once("\n    }\n").unwrap().0)
    };
    let people = mounter.lines().find(|line| line.contains("AtomicLong PEOPLE =")).expect("the count of sign-outs");
    let pictures = format!(
        "package dev.scion.runner;\nimport java.io.*;\nclass Pictures {{\n{people}\n{}{}{}{}}}\n",
        method("    static boolean forgetPictures("),
        method("    private static byte[] readImageSource(").replace("private ", ""),
        method("    private static byte[] readAll("),
        method("    private static long fnv("),
    );
    run_harness(
        "pictures",
        &[
            ("android/content/Context.java", "package android.content; public class Context { public java.io.File cache; public java.io.File getCacheDir() { return cache; } }"),
            ("dev/scion/runner/Pictures.java", &pictures),
            ("dev/scion/runner/Harness.java", r#"
package dev.scion.runner;
import com.sun.net.httpserver.HttpServer;
import java.io.File;
import java.net.InetSocketAddress;
import java.util.concurrent.CountDownLatch;
public class Harness {
    static void check(String what, boolean is) { if (!is) throw new AssertionError(what); }
    /** The server has threads of its own, which would keep a run that has failed alive for ever. */
    public static void main(String[] args) {
        try { run(); } catch (Throwable e) { e.printStackTrace(); System.exit(1); }
        System.exit(0);
    }
    static void run() throws Exception {
        final CountDownLatch asked = new CountDownLatch(1), signedOut = new CountDownLatch(1);
        HttpServer server = HttpServer.create(new InetSocketAddress("127.0.0.1", 0), 0);
        server.createContext("/", call -> {
            if (call.getRequestURI().getPath().equals("/slow")) {
                asked.countDown();
                try { signedOut.await(); } catch (InterruptedException e) { throw new java.io.IOException(e); }
            }
            call.sendResponseHeaders(200, 3);
            call.getResponseBody().write(new byte[] {1, 2, 3});
            call.close();
        });
        server.setExecutor(java.util.concurrent.Executors.newCachedThreadPool());
        server.start();
        final String at = "http://127.0.0.1:" + server.getAddress().getPort();
        android.content.Context context = new android.content.Context();
        context.cache = java.nio.file.Files.createTempDirectory("scion-pictures").toFile();
        final File kept = new File(context.cache, "scion-images");
        check("nothing was ever loaded", Pictures.forgetPictures(context));

        check("a picture comes", Pictures.readImageSource(at + "/face", kept).length == 3);
        check("and is kept", kept.list().length == 1);
        check("the sign-out says that it is gone", Pictures.forgetPictures(context));
        check("and it is", kept.list().length == 0);

        final byte[][] late = new byte[1][];
        Thread slow = new Thread(() -> late[0] = Pictures.readImageSource(at + "/slow", kept));
        slow.start();
        asked.await();
        check("a sign-out while one is on its way", Pictures.forgetPictures(context));
        signedOut.countDown();
        slow.join();
        check("whoever waits for it gets it", late[0] != null && late[0].length == 3);
        check("it was kept for the next person", kept.list().length == 0);

        check("the next person's comes", Pictures.readImageSource(at + "/face", kept).length == 3);
        check("and is kept", kept.list().length == 1);
        // One that cannot be deleted is said.
        File stays = new File(kept, "stays");
        check("a folder", stays.mkdir() && new File(stays, "in it").createNewFile());
        check("it is no silent success", !Pictures.forgetPictures(context));
        server.stop(0);
        System.out.println("OK");
    }
}
"#),
        ],
    );
    // A decoded one is found by its name, and the name has the count in it.
    assert!(method("    private static String pictureName(").contains(r#"return PEOPLE.get() + "|" + wanted.payload;"#));
}

/// A sheet that was dragged down left a dead box behind: a tap above it was taken for one on the sheet, because that had been laid
/// out there. And Back left the page beneath an open sheet.
#[test]
fn a_tap_beside_a_dragged_sheet_reaches_the_scrim_and_back_closes_what_is_open() {
    let overlays = runner("ScionOverlays");
    run_harness("overlays", &[
        ("android/graphics/Color.java", "package android.graphics; public class Color { public static int alpha(int color) { return color >>> 24; } }"),
        ("android/graphics/Matrix.java", r#"
package android.graphics;
/** Grown by `scale` about a point and then moved. */
public class Matrix {
    public float scale = 1, x, y;
    public boolean isIdentity() { return scale == 1 && x == 0 && y == 0; }
    public boolean invert(Matrix to) { if (scale == 0) return false; to.scale = 1 / scale; to.x = -x / scale; to.y = -y / scale; return true; }
    public void mapPoints(float[] at) { at[0] = at[0] * scale + x; at[1] = at[1] * scale + y; }
}"#),
        ("android/graphics/drawable/Drawable.java", "package android.graphics.drawable; public class Drawable {}"),
        ("android/graphics/drawable/ColorDrawable.java", "package android.graphics.drawable; public class ColorDrawable extends Drawable { final int color; public ColorDrawable(int color) { this.color = color; } public int getColor() { return color; } }"),
        ("android/view/ViewParent.java", "package android.view; public interface ViewParent { ViewParent getParent(); }"),
        ("android/view/View.java", r#"
package android.view;
public class View {
    public static final int VISIBLE = 0, GONE = 8;
    ViewGroup parent; final int left, top, width, height; public int visibility;
    public android.graphics.drawable.Drawable background; public final android.graphics.Matrix matrix = new android.graphics.Matrix();
    public View(int left, int top, int width, int height) { this.left = left; this.top = top; this.width = width; this.height = height; }
    public View painted() { background = new android.graphics.drawable.ColorDrawable(0xFFFFFFFF); return this; }
    public int getLeft() { return left; }
    public int getTop() { return top; }
    public int getWidth() { return width; }
    public int getHeight() { return height; }
    public int getScrollX() { return 0; }
    public int getScrollY() { return 0; }
    public int getVisibility() { return visibility; }
    public boolean isShown() { return visibility == VISIBLE && (parent == null || parent.isShown()); }
    public ViewParent getParent() { return parent; }
    public android.graphics.drawable.Drawable getBackground() { return background; }
    public android.graphics.Matrix getMatrix() { return matrix; }
}"#),
        ("android/view/ViewGroup.java", r#"
package android.view;
public class ViewGroup extends View implements ViewParent {
    private final java.util.ArrayList<View> children = new java.util.ArrayList<>(); public int scrolled;
    public ViewGroup(int left, int top, int width, int height) { super(left, top, width, height); }
    public <V extends View> V add(V child) { children.add(child); child.parent = this; return child; }
    public int getScrollY() { return scrolled; }
    public int getChildCount() { return children.size(); }
    public View getChildAt(int i) { return children.get(i); }
    public int indexOfChild(View child) { return children.indexOf(child); }
}"#),
        ("dev/scion/runner/ScionOverlays.java", &overlays),
        ("dev/scion/runner/Harness.java", r#"
package dev.scion.runner;
import android.view.View;
import android.view.ViewGroup;
public class Harness {
    static void check(boolean is, String what) { if (!is) throw new AssertionError(what); }
    static ViewGroup all(ViewGroup in) { return in.add(new ViewGroup(0, 0, 400, 800)); }
    public static void main(String[] args) {
        // A scrim over the window, what holds the sheet at its foot, and the sheet, 260 high.
        ViewGroup scrim = new ViewGroup(0, 0, 400, 800);
        View sheet = all(scrim).add(new ViewGroup(0, 540, 400, 260).painted());
        check(ScionOverlays.isBackdrop(scrim, 200, 500), "a tap above the sheet closes it");
        check(!ScionOverlays.isBackdrop(scrim, 200, 600), "one on it does not");
        sheet.matrix.y = 150;
        check(ScionOverlays.isBackdrop(scrim, 200, 600), "the sheet was dragged down, and a tap where it was is still taken for one on it");
        check(!ScionOverlays.isBackdrop(scrim, 200, 700), "where it is now, a tap is on it");
        sheet.matrix.y = 272;
        check(ScionOverlays.isBackdrop(scrim, 200, 700), "the sheet is out of sight, and the box it left takes every tap");
        sheet.matrix.y = -100;
        check(!ScionOverlays.isBackdrop(scrim, 200, 500), "it was pulled up, and a tap on it closes it");
        sheet.matrix.y = 0; sheet.matrix.scale = 0;
        check(ScionOverlays.isBackdrop(scrim, 200, 600), "what has no size is not touched");
        ViewGroup list = all(scrim); list.scrolled = 300; list.add(new View(0, 400, 400, 100).painted());
        check(!ScionOverlays.isBackdrop(scrim, 200, 150) && ScionOverlays.isBackdrop(scrim, 200, 450), "a list that was scrolled has its rows elsewhere");

        // A page over another, each with a sheet, and a layer of the app over both.
        ViewGroup root = new ViewGroup(0, 0, 400, 800), pages = all(root), beneath = all(pages), page = all(pages);
        ViewGroup old = all(beneath), own = all(page), app = all(root);
        ScionOverlays open = new ScionOverlays();
        open.present(1, old); open.present(2, own); open.present(3, app);
        check(open.front(page) == 3, "the foremost closes first");
        app.visibility = View.GONE;
        check(open.front(page) == 2, "then the sheet of the page");
        own.visibility = View.GONE;
        check(open.front(page) == null, "the sheet beneath the page is not seen, and Back is for the page");
        check(open.front(null) == 1, "without a page over it, it is");
        page.visibility = View.GONE;
        check(open.front(null) == 1, "nor when that page is gone");
        page.visibility = own.visibility = View.VISIBLE;
        check(open.front(page) == 2, "the sheet of the page again");
        open.forget(2); open.forget(1);
        check(open.front(page) == null, "what is gone is forgotten");
        System.out.println("OK");
    }
}"#),
    ]);
}

/// `MediaPlayer` as far as the sounds use it; `over` is the system saying that a sound has come to its end.
const PLAYER_STUB: &str = r#"package android.media;
public class MediaPlayer {
    public interface OnCompletionListener { void onCompletion(MediaPlayer player); }
    public static MediaPlayer last;
    public boolean playing, released, looping;
    public float volume;
    OnCompletionListener listener;
    String path;
    public MediaPlayer() { last = this; }
    public void setDataSource(String path) throws java.io.IOException { this.path = path; }
    public void setLooping(boolean on) { looping = on; }
    public boolean isLooping() { return looping; }
    public void setVolume(float left, float right) { volume = left; }
    public static Runnable meanwhile;
    public void prepare() throws java.io.IOException {
        if (path.equals("broken")) throw new java.io.IOException(path);
        if (meanwhile != null) { Runnable now = meanwhile; meanwhile = null; now.run(); }
    }
    public void start() { playing = true; if (path.equals("short")) over(); }
    public void pause() { playing = false; }
    public void stop() { playing = false; }
    public boolean stuck;
    public void release() { if (stuck) throw new RuntimeException("stuck"); playing = false; released = true; }
    public void setOnCompletionListener(OnCompletionListener to) { listener = to; }
    public void over() { listener.onCompletion(this); }
}
"#;

/// A sound that nothing can stop is what this is about: it ends with its activity, or the next one can still reach it.
#[test]
fn a_sound_ends_with_its_host_or_the_next_one_can_stop_it() {
    run_harness(
        "sounds",
        &[
            ("dev/scion/runner/ScionSounds.java", &runner("ScionSounds")),
            ("android/media/MediaPlayer.java", PLAYER_STUB),
            (
                "dev/scion/runner/Harness.java",
                r#"package dev.scion.runner;
import android.media.MediaPlayer;
public final class Harness {
    static void that(boolean so, String what) {
        if (!so) throw new AssertionError(what);
    }
    static MediaPlayer play(ScionSounds host, int id) {
        that(host.play(id, "song", true, 0.5f), "plays");
        return MediaPlayer.last;
    }
    public static void main(String[] args) {
        ScionSounds first = new ScionSounds(), beside = new ScionSounds();
        MediaPlayer mine = play(first, 1), other = play(beside, 2);
        first.release(false);
        that(mine.released, "a sound ends with its host");
        that(other.playing, "and not one of another host, such as a fragment beside it");

        MediaPlayer song = play(first, 3);
        first.release(true);
        that(song.playing, "an app that plays in the background goes on");
        ScionSounds next = new ScionSounds();
        next.setVolume(3, 0.1f);
        next.pause(3);
        that(!song.playing && song.volume == 0.1f, "the next host reaches it");
        next.resume(3);
        next.release(false);
        that(song.playing, "it is not the next one's to end by going");
        next.stop(3);
        that(song.released, "and it can be stopped");

        that(!next.play(4, "broken", false, 1f) && MediaPlayer.last.released, "a file that cannot be played keeps no player");
        that(next.play(5, "short", false, 1f) && MediaPlayer.last.released, "one that is over at once is let go");
        MediaPlayer once = play(next, 6);
        once.looping = false;
        once.over();
        that(once.released, "so is one that ends later");

        // A sign-out, with nobody's host at hand.
        MediaPlayer one = play(next, 7), two = play(beside, 8), kept = play(first, 9);
        first.release(true);
        one.stuck = true;
        that(!ScionSounds.endAll(), "one that cannot be ended is told");
        that(two.released && kept.released, "and keeps none of the others");
        one.stuck = false;
        that(ScionSounds.endAll() && one.released, "it can be tried again");
        that(ScionSounds.endAll(), "with no sound there is nothing left");
        boolean[] ended = new boolean[1];
        MediaPlayer.meanwhile = () -> {
            Thread signOut = new Thread(() -> ended[0] = ScionSounds.endAll());
            signOut.start();
            try { signOut.join(5000); } catch (InterruptedException e) { throw new AssertionError(e); }
        };
        that(!next.play(10, "song", true, 1f) && MediaPlayer.last.released, "one that was being prepared does not begin after it");
        that(ended[0], "and the sign-out did not wait for it");
        that(play(next, 11).playing, "the next person's sound plays");
        System.out.println("OK");
    }
}
"#,
            ),
        ],
    );
}

/// A page comes back to where it was scrolled. Rust says so in the frame that makes the page, and Android lays out its content only
/// afterwards: before that there is nothing to scroll, and the page stayed at its start.
#[test]
fn a_page_that_came_back_is_scrolled_once_it_is_laid_out() {
    let mounter = runner("ScionViewMounter");
    let start = "    static void scrollOnceLaidOut(";
    let (_, rest) = mounter.split_once(start).expect("the method");
    let scrolls = format!(
        "package dev.scion.runner;\nimport android.view.View;\nclass Scrolls {{\n{start}{}\n    }}\n}}\n",
        rest.split_once("\n    }\n").unwrap().0
    );
    run_harness("scrolled", &[
        ("android/view/View.java", r#"
package android.view;
/** A scroller: it goes no further than its content does, and that has a height once it was laid out. */
public class View {
    public int content, y;
    private boolean isLaidOut, isRequested = true;
    private final java.util.List<Runnable> later = new java.util.ArrayList<>();
    public boolean isLaidOut() { return isLaidOut; }
    public boolean isLayoutRequested() { return isRequested; }
    public boolean post(Runnable what) { later.add(what); return true; }
    public void scrollTo(int to) { y = Math.max(0, Math.min(to, content)); }
    public void requestLayout() { isRequested = true; }
    /** The next frame: the layout, and then what was posted. */
    public void frame(int height) { content = height; isLaidOut = true; isRequested = false; later.forEach(Runnable::run); later.clear(); }
}"#),
        ("dev/scion/runner/Scrolls.java", &scrolls),
        ("dev/scion/runner/Harness.java", r#"
package dev.scion.runner;
import android.view.View;
public class Harness {
    static void check(boolean is, String what) { if (!is) throw new AssertionError(what); }
    public static void main(String[] args) {
        View page = new View();
        Scrolls.scrollOnceLaidOut(page, () -> page.scrollTo(340));
        page.frame(900);
        check(page.y == 340, "a page that has just been made is at " + page.y);

        Scrolls.scrollOnceLaidOut(page, () -> page.scrollTo(500));
        check(page.y == 500, "one that is there is scrolled at once, and is at " + page.y);

        // More was loaded, and the page is to be scrolled to it.
        page.requestLayout();
        Scrolls.scrollOnceLaidOut(page, () -> page.scrollTo(1400));
        page.frame(2000);
        check(page.y == 1400, "one that has grown is at " + page.y);
        System.out.println("OK");
    }
}
"#),
    ]);
    // Both ways a page can be scrolled ask it.
    for (case, next) in [("case 19: {", "case 21: {"), ("case 21: {", "case 18: {")] {
        let body = mounter.split_once(case).and_then(|(_, rest)| rest.split_once(next)).expect("the case").0;
        assert!(body.contains("scrollOnceLaidOut(scroll, () -> scroll.scrollTo("), "{case} scrolls by itself");
    }
}
