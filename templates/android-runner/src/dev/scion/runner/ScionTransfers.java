package dev.scion.runner;

import android.app.job.JobInfo;
import android.app.job.JobParameters;
import android.app.job.JobScheduler;
import android.app.job.JobService;
import android.content.ComponentName;
import android.content.Context;
import android.content.pm.PackageManager;
import android.os.PersistableBundle;
import android.util.Log;
import java.io.DataInputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.util.HashMap;
import java.util.Map;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/**
 * The transfers of {@code scion_platform::sdk::transfers}: downloads and uploads that go on when the user has left the app,
 * each a job of the system's that wants a network. A job has some minutes, and the system may stop it at any moment, so a
 * download goes on from where it was, and an upload begins again.
 *
 * <p>What is to be moved is in a file of its own until it is over. Only the manifest of an app with the {@code transfers}
 * module declares this service.
 */
public final class ScionTransfers extends JobService {
    private static final String TAG = "Scion";
    private static final String NAME = "scion.transfer";
    /** Others have jobs, too: the app's own tasks count from {@code 0x5C000000}. */
    private static final int NUMBERS = 0x5D000000;
    /** As long as iOS goes on trying. */
    private static final long PATIENCE_MS = 7 * 24 * 3600_000L;
    /**
     * How often bytes may move for nothing: an upload that a job is too short for, or a download that the server cannot
     * go on with, begins again each time, and the user pays for it.
     */
    private static final int MOST_WASTED = 5;
    private static final int WAIT_MS = 30_000;
    /** How long a job waits for the run before it. Nothing can end one that still looks for its server. */
    static long letGoMs = 30_000;

    /** How a transfer is, in the codes that Rust reads. */
    static final int MOVING = 0;
    static final int DONE = 1;
    static final int FAILED = 2;
    static final int UNKNOWN = 3;

    /** The runs of this process, by the name of their file. */
    private static final Map<String, Run> RUNS = new HashMap<>();

    /**
     * Which run has the files of a transfer, until its thread has ended. The system can begin a job again before that, and two
     * must not write one file.
     */
    private static final Map<String, Run> ALIVE = new HashMap<>();

    private static final class Run {
        volatile boolean stopped;
        /** Whether a byte of an upload may have gone out. */
        boolean hasSent;
        volatile HttpURLConnection connection;

        void stop() {
            stopped = true;
            HttpURLConnection open = connection;
            if (open != null) {
                // Ends the read or the write that it waits in, and may wait itself.
                ScionStart.apart("scion-transfer-stop", open::disconnect);
            }
        }

        /** {@code disconnect} does nothing before there is a connection, so a stop that came first is seen here. */
        void connect(HttpURLConnection to) throws IOException {
            to.connect();
            if (stopped) {
                throw new IOException("stopped");
            }
        }
    }

    /**
     * Tells {@code transfers::on_event}, and returns when the app has dealt with it. {@code a} and {@code b} are the bytes so
     * far and all of them, or the status; {@code text} is the file that was fetched, or why there is none.
     */
    private static native void nativeEvent(Context app, String label, int how, long a, long b, String text);

    // --- What Rust calls, on any thread ---

    private static File folder(Context context) {
        return new File(context.getNoBackupFilesDir(), "scion_transfers");
    }

    /**
     * Hands a transfer to the system: a JSON object with {@code name}, a number that no other has, {@code label},
     * {@code url}, {@code headers}, {@code wifi}, and for an upload {@code from} and {@code method}. Returns why it was
     * refused, or {@code null}.
     */
    static String start(String json) {
        Context context = ScionJobService.app();
        if (context == null) {
            return "blocked:the app has not started yet";
        }
        String name = null;
        boolean isTaken = false;
        try {
            JSONObject asked = new JSONObject(json);
            asked.put("began", System.currentTimeMillis());
            name = asked.getString("name");
            if (!folder(context).isDirectory() && !folder(context).mkdirs()) {
                return "failed:there is no room for it";
            }
            JobScheduler scheduler = (JobScheduler) context.getSystemService(Context.JOB_SCHEDULER_SERVICE);
            int number = NUMBERS | name.hashCode() & 0xFFFFFF;
            while (scheduler.getPendingJob(number) != null) {
                number = NUMBERS | (number + 1) & 0xFFFFFF;
            }
            asked.put("job", number);
            writeNew(context, name, asked);
            PersistableBundle extras = new PersistableBundle();
            extras.putString(NAME, name);
            JobInfo job = new JobInfo.Builder(number, new ComponentName(context, ScionTransfers.class))
                    .setRequiredNetworkType(
                            asked.optBoolean("wifi") ? JobInfo.NETWORK_TYPE_UNMETERED : JobInfo.NETWORK_TYPE_ANY)
                    .setBackoffCriteria(30_000, JobInfo.BACKOFF_POLICY_EXPONENTIAL)
                    .setPersisted(context.checkSelfPermission("android.permission.RECEIVE_BOOT_COMPLETED")
                            == PackageManager.PERMISSION_GRANTED)
                    .setExtras(extras)
                    .build();
            isTaken = scheduler.schedule(job) == JobScheduler.RESULT_SUCCESS;
            return isTaken ? null : "failed:the job scheduler refused it";
        } catch (IllegalArgumentException | SecurityException e) {
            return "blocked:the manifest lacks what the `transfers` module declares: " + e.getMessage();
        } catch (IOException | JSONException | RuntimeException e) {
            return "failed:" + e;
        } finally {
            // It has the headers, and no job would ever come for it.
            if (!isTaken && name != null) {
                forget(context, name);
            }
        }
    }

    /** The labels of all that is not over, as a JSON array of texts. */
    static String labels() {
        JSONArray labels = new JSONArray();
        Context context = ScionJobService.app();
        String[] names = context == null ? null : folder(context).list();
        for (String name : names == null ? new String[0] : names) {
            JSONObject asked = name.endsWith(".json") ? read(context, name.substring(0, name.length() - 5)) : null;
            if (asked != null) {
                labels.put(asked.optString("label"));
            }
        }
        return labels.toString();
    }

    /** Stops the transfer whose file is called {@code name}, and deletes what it has fetched. Rust tells the app. */
    static String drop(String name) {
        Context context = ScionJobService.app();
        if (context == null) {
            return "blocked:the app has not started yet";
        }
        JSONObject asked = read(context, name);
        forget(context, name);
        Run run;
        synchronized (RUNS) {
            run = RUNS.remove(name);
        }
        if (run != null) {
            run.stop();
        }
        if (asked != null) {
            JobScheduler scheduler = (JobScheduler) context.getSystemService(Context.JOB_SCHEDULER_SERVICE);
            scheduler.cancel(asked.optInt("job"));
        }
        return null;
    }

    // --- The job ---

    @Override
    public void onCreate() {
        super.onCreate();
        ScionJobService.attach(this);
    }

    @Override
    public boolean onStartJob(JobParameters job) {
        String name = job.getExtras().getString(NAME, "");
        Run run = new Run();
        synchronized (RUNS) {
            RUNS.put(name, run);
        }
        ScionStart.apart("scion-transfer", () -> {
            boolean again = true;
            try {
                if (takes(name, run)) {
                    again = move(getApplicationContext(), name, run);
                }
            } catch (InterruptedException | RuntimeException | LinkageError e) {
                Log.e(TAG, "a transfer did not reach the app: " + e);
            } finally {
                synchronized (RUNS) {
                    // Only its own: one that waited in vain must not take away the name of the one that lives.
                    ALIVE.remove(name, run);
                    RUNS.remove(name, run);
                    RUNS.notifyAll();
                }
            }
            if (!run.stopped) {
                jobFinished(job, again);
            }
        });
        return true;
    }

    /** Waits for the files of {@code name}. {@code false} when another run still has them, or when this one was stopped meanwhile. */
    private static boolean takes(String name, Run run) throws InterruptedException {
        long end = System.nanoTime() + letGoMs * 1_000_000L;
        synchronized (RUNS) {
            while (ALIVE.containsKey(name)) {
                long left = (end - System.nanoTime()) / 1_000_000L;
                if (left <= 0) {
                    Log.w(TAG, "a transfer waits for another job: the one before has not let go");
                    return false;
                }
                RUNS.wait(left);
            }
            if (run.stopped) {
                return false;
            }
            ALIVE.put(name, run);
            return true;
        }
    }

    /** The time is up, or the network is gone. What was fetched stays, and the system begins again later. */
    @Override
    public boolean onStopJob(JobParameters job) {
        String name = job.getExtras().getString(NAME, "");
        Run run;
        synchronized (RUNS) {
            run = RUNS.remove(name);
        }
        if (run != null) {
            run.stop();
        }
        return read(this, name) != null;
    }

    /** Moves it, or what is left of it. {@code true} when it has to be tried again. */
    static boolean move(Context context, String name, Run run) {
        JSONObject asked = read(context, name);
        if (asked == null) {
            return false;
        }
        String label = asked.optString("label");
        boolean isUpload = asked.has("from");
        File part = new File(folder(context), name + ".part");
        if (asked.has("done")) {
            // The process ended after the last byte, and before the app had taken it.
            int told = asked.optInt("told");
            put(asked, "told", told + 1);
            try {
                write(context, name, asked);
            } catch (IOException e) {
                Log.w(TAG, "a transfer: " + e);
            }
            if (told >= MOST_WASTED) {
                Log.e(TAG, "the app never took the end of a transfer: " + label);
                forget(context, name);
                return false;
            }
            end(context, name, label, DONE, asked.optInt("done"), isUpload ? null : part.getPath());
            return false;
        }
        if (asked.optBoolean("sending")) {
            // Every byte may have arrived, and the server may have acted on it. Only the app can ask it.
            end(context, name, label, UNKNOWN, 0, "it was interrupted while it was sent");
            return false;
        }
        // What came to stay is no waste. Further than ever, and not than the last time: a server that always begins again can
        // break off at another place each time.
        if (part.length() > asked.optLong("had") && !asked.optString("same").isEmpty()) {
            put(asked, "wasted", 0);
            put(asked, "had", part.length());
        }
        int wasted = asked.optInt("wasted");
        boolean isOld = System.currentTimeMillis() - asked.optLong("began") >= PATIENCE_MS;
        if (isOld || wasted >= MOST_WASTED) {
            end(context, name, label, isUpload && wasted > 0 ? UNKNOWN : FAILED, 0, isOld
                    ? "it did not come to an end in seven days"
                    : "it was interrupted " + wasted + " times, and has to begin again each time");
            return false;
        }
        try {
            int status = isUpload ? send(context, name, asked, run, label) : fetch(context, name, asked, run, label, part);
            boolean has = !isUpload && status / 100 == 2;
            // Before the app hears of it: whatever its handler does, this is not moved again.
            put(asked, "done", status);
            write(context, name, asked);
            end(context, name, label, DONE, status, has ? part.getPath() : null);
            return false;
        } catch (IOException e) {
            if (asked.optBoolean("sending")) {
                end(context, name, label, UNKNOWN, 0, e.toString());
                return false;
            }
            Log.w(TAG, "a transfer is tried again: " + e);
            return true;
        } catch (RuntimeException e) {
            if (asked.has("done")) {
                // It has arrived, and the app has not heard it.
                throw e;
            }
            // Something in it that no try will change: a header that is none, a file that this app may not read.
            end(context, name, label, FAILED, 0, e.toString());
            return false;
        }
    }

    /**
     * Tells the app how it ended, and forgets it. Rust takes it out of its book before the app's handler runs, so that a handler
     * which ends the process is not given the same end again.
     */
    private static void end(Context context, String name, String label, int how, long status, String text) {
        tell(context, label, how, status, 0, text);
        forget(context, name);
    }

    private static void put(JSONObject asked, String key, Object value) {
        try {
            asked.put(key, value);
        } catch (JSONException e) {
            throw new IllegalStateException(e);
        }
    }

    /** The first byte moves. What that means if this ends in the middle is on disk before. */
    private static void begins(Context context, String name, JSONObject asked, boolean mayTwice) throws IOException {
        put(asked, "wasted", asked.optInt("wasted") + 1);
        if (!mayTwice) {
            put(asked, "sending", true);
        }
        write(context, name, asked);
    }

    /** Not a byte went out: it may go again, and has cost nothing. */
    private static void hasNotBegun(Context context, String name, JSONObject asked) throws IOException {
        put(asked, "wasted", asked.optInt("wasted") - 1);
        put(asked, "sending", false);
        write(context, name, asked);
    }

    private static HttpURLConnection open(JSONObject asked, Run run) throws IOException {
        HttpURLConnection connection = (HttpURLConnection) new URL(asked.optString("url")).openConnection();
        run.connection = connection;
        connection.setConnectTimeout(WAIT_MS);
        connection.setReadTimeout(WAIT_MS);
        connection.setUseCaches(false);
        JSONArray headers = asked.optJSONArray("headers");
        for (int i = 0; headers != null && i < headers.length(); i++) {
            JSONArray header = headers.optJSONArray(i);
            connection.setRequestProperty(header.optString(0), header.optString(1));
        }
        return connection;
    }

    private static int fetch(Context context, String name, JSONObject asked, Run run, String label, File part)
            throws IOException {
        HttpURLConnection connection = open(asked, run);
        // Only from there on, and only if it is still the same file.
        String same = asked.optString("same");
        long had = same.isEmpty() ? 0 : part.length();
        if (had > 0) {
            connection.setRequestProperty("Range", "bytes=" + had + "-");
            connection.setRequestProperty("If-Range", same);
        }
        // Or the system unpacks it, and the lengths are those of something else.
        connection.setRequestProperty("Accept-Encoding", "identity");
        try {
            run.connect(connection);
            int status = connection.getResponseCode();
            if (status == 416) {
                // The server has less than this phone: it is another file.
                forgetPart(context, name, asked, part);
                throw new IOException("the file has changed on the server");
            }
            if (status / 100 != 2) {
                return status;
            }
            boolean goesOn = status == HttpURLConnection.HTTP_PARTIAL && had > 0;
            if (!goesOn) {
                had = 0;
                String tag = connection.getHeaderField("ETag");
                // A weak one says that two are as good as each other, and not that every byte is the same.
                asked.put("same", tag != null && !tag.startsWith("W/") ? tag : "");
                write(context, name, asked);
            }
            if (!goesOn) {
                // One that goes on costs nobody anything again, also when nothing comes. The seven days are its end.
                begins(context, name, asked, true);
            }
            long length = connection.getContentLengthLong();
            long all = length < 0 ? -1 : had + length;
            try (InputStream in = connection.getInputStream(); FileOutputStream out = new FileOutputStream(part, goesOn)) {
                copy(context, in, out, run, label, had, all);
                out.getFD().sync();
            }
            if (all >= 0 && part.length() != all) {
                throw new IOException("it broke off after " + part.length() + " of " + all + " bytes");
            }
            return status;
        } catch (JSONException e) {
            throw new IOException(e);
        } finally {
            connection.disconnect();
        }
    }

    private static int send(Context context, String name, JSONObject asked, Run run, String label) throws IOException {
        File from = new File(asked.optString("from"));
        if (!from.canRead()) {
            throw new IllegalArgumentException("the file is gone, or this app may not read it");
        }
        HttpURLConnection connection = open(asked, run);
        try {
            connection.setRequestMethod(asked.optString("method"));
            connection.setDoOutput(true);
            long all = from.length();
            connection.setFixedLengthStreamingMode(all);
            run.connect(connection);
            // From here on the server may have all of it at any moment, also if this process ends.
            begins(context, name, asked, !"POST".equals(asked.optString("method")));
            try (InputStream in = new FileInputStream(from); OutputStream out = connection.getOutputStream()) {
                copy(context, in, out, run, label, 0, all);
            } catch (IOException e) {
                // At most the headers went, and they promise a body that did not come. Without a body they are all there is.
                if (!run.hasSent && all > 0) {
                    hasNotBegun(context, name, asked);
                }
                throw e;
            }
            return connection.getResponseCode();
        } finally {
            connection.disconnect();
        }
    }

    private static void copy(
            Context context, InputStream in, OutputStream out, Run run, String label, long done, long all)
            throws IOException {
        byte[] buffer = new byte[64 * 1024];
        long told = 0;
        for (int read; (read = in.read(buffer)) >= 0; ) {
            if (run.stopped) {
                throw new IOException("stopped");
            }
            run.hasSent = true;
            out.write(buffer, 0, read);
            done += read;
            long now = System.nanoTime();
            if (told == 0 || now - told > 500_000_000L) {
                told = now;
                tell(context, label, MOVING, done, all, null);
            }
        }
    }

    private static void tell(Context context, String label, int how, long a, long b, String text) {
        Context app = context.getApplicationContext();
        ScionStart.load(app, ScionJobService.library(app));
        nativeEvent(app, label, how, a, b, text);
    }

    // --- The files ---

    private static synchronized void forget(Context context, String name) {
        for (String kind : new String[] {".json", ".part", ".new"}) {
            File file = new File(folder(context), name + kind);
            if (file.exists() && !file.delete()) {
                Log.w(TAG, file.getName() + " stays");
            }
        }
    }

    private static void forgetPart(Context context, String name, JSONObject asked, File part) throws IOException {
        try {
            asked.put("same", "");
        } catch (JSONException e) {
            throw new IOException(e);
        }
        write(context, name, asked);
        if (!part.delete()) {
            throw new IOException(part.getName() + " stays");
        }
    }

    private static JSONObject read(Context context, String name) {
        File file = new File(folder(context), name + ".json");
        if (!file.isFile()) {
            return null;
        }
        try (DataInputStream in = new DataInputStream(new FileInputStream(file))) {
            byte[] text = new byte[(int) file.length()];
            in.readFully(text);
            return new JSONObject(new String(text, StandardCharsets.UTF_8));
        } catch (IOException | JSONException e) {
            Log.e(TAG, "a transfer is lost: " + e);
            return null;
        }
    }

    /** Not for one that was given up in the meantime: it would be there again. */
    private static synchronized void write(Context context, String name, JSONObject asked) throws IOException {
        if (!new File(folder(context), name + ".json").isFile()) {
            throw new IOException("it was given up");
        }
        writeNew(context, name, asked);
    }

    private static void writeNew(Context context, String name, JSONObject asked) throws IOException {
        File fresh = new File(folder(context), name + ".new");
        try (FileOutputStream out = new FileOutputStream(fresh)) {
            out.write(asked.toString().getBytes(StandardCharsets.UTF_8));
            out.getFD().sync();
        }
        if (!fresh.renameTo(new File(folder(context), name + ".json"))) {
            throw new IOException("no room for " + name);
        }
    }
}
