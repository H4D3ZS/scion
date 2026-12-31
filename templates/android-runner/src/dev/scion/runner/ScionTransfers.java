package dev.scion.runner;

import android.app.job.JobInfo;
import android.app.job.JobParameters;
import android.app.job.JobScheduler;
import android.app.job.JobService;
import android.content.ComponentName;
import android.content.Context;
import android.content.pm.PackageManager;
import android.os.PersistableBundle;
import android.system.ErrnoException;
import android.system.Os;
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
    private static final int WAIT_MS = 30_000;

    /** How a transfer is, in the codes that Rust reads. */
    static final int MOVING = 0;
    static final int DONE = 1;
    static final int FAILED = 2;
    static final int UNKNOWN = 3;

    /** The runs of this process, by the name of their file. */
    private static final Map<String, Run> RUNS = new HashMap<>();

    private static final class Run {
        volatile boolean stopped;
        volatile HttpURLConnection connection;

        void stop() {
            stopped = true;
            HttpURLConnection open = connection;
            if (open != null) {
                // Ends the read or the write that it waits in, and may wait itself.
                new Thread(open::disconnect, "scion-transfer-stop").start();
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
        try {
            JSONObject asked = new JSONObject(json);
            asked.put("began", System.currentTimeMillis());
            String name = asked.getString("name");
            if (!folder(context).isDirectory() && !folder(context).mkdirs()) {
                return "failed:there is no room for it";
            }
            JobScheduler scheduler = (JobScheduler) context.getSystemService(Context.JOB_SCHEDULER_SERVICE);
            int number = NUMBERS | name.hashCode() & 0xFFFFFF;
            while (scheduler.getPendingJob(number) != null) {
                number = NUMBERS | (number + 1) & 0xFFFFFF;
            }
            asked.put("job", number);
            write(context, name, asked);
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
            if (scheduler.schedule(job) != JobScheduler.RESULT_SUCCESS) {
                forget(context, name);
                return "failed:the job scheduler refused it";
            }
            return null;
        } catch (IllegalArgumentException | SecurityException e) {
            return "blocked:the manifest lacks what the `transfers` module declares: " + e.getMessage();
        } catch (IOException | JSONException | RuntimeException e) {
            return "failed:" + e;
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
        try {
            Os.setenv("SCION_APP_DATA_DIR", getFilesDir().getPath(), true);
        } catch (ErrnoException ignored) {
            // Storage calls will report the missing directory.
        }
    }

    @Override
    public boolean onStartJob(JobParameters job) {
        String name = job.getExtras().getString(NAME, "");
        Run run = new Run();
        synchronized (RUNS) {
            RUNS.put(name, run);
        }
        new Thread(() -> {
            boolean again = false;
            try {
                again = move(getApplicationContext(), name, run);
            } catch (RuntimeException | UnsatisfiedLinkError e) {
                Log.e(TAG, "a transfer did not reach the app: " + e);
                again = true;
            }
            synchronized (RUNS) {
                RUNS.remove(name, run);
            }
            if (!run.stopped) {
                jobFinished(job, again);
            }
        }, "scion-transfer").start();
        return true;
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
        long[] sent = {0};
        try {
            int status = isUpload ? send(context, asked, run, label, sent) : fetch(context, name, asked, run, label, part);
            if (run.stopped) {
                return true;
            }
            boolean has = !isUpload && status / 100 == 2;
            tell(context, label, DONE, status, 0, has ? part.getPath() : null);
        } catch (IOException e) {
            if (run.stopped) {
                return true;
            }
            boolean mayTwice = !"POST".equals(asked.optString("method"));
            if ((sent[0] == 0 || mayTwice) && System.currentTimeMillis() - asked.optLong("began") < PATIENCE_MS) {
                return true;
            }
            // Of an upload that broke off nobody knows whether it arrived.
            tell(context, label, sent[0] > 0 ? UNKNOWN : FAILED, 0, 0, e.toString());
        }
        forget(context, name);
        return false;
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
            long length = connection.getContentLengthLong();
            long all = length < 0 ? -1 : had + length;
            try (InputStream in = connection.getInputStream(); FileOutputStream out = new FileOutputStream(part, goesOn)) {
                copy(context, in, out, run, label, had, all, new long[1]);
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

    private static int send(Context context, JSONObject asked, Run run, String label, long[] sent) throws IOException {
        File from = new File(asked.optString("from"));
        HttpURLConnection connection = open(asked, run);
        try {
            connection.setRequestMethod(asked.optString("method"));
            connection.setDoOutput(true);
            connection.setFixedLengthStreamingMode(from.length());
            try (InputStream in = new FileInputStream(from); OutputStream out = connection.getOutputStream()) {
                copy(context, in, out, run, label, 0, from.length(), sent);
            }
            return connection.getResponseCode();
        } finally {
            connection.disconnect();
        }
    }

    private static void copy(
            Context context, InputStream in, OutputStream out, Run run, String label, long done, long all, long[] moved)
            throws IOException {
        byte[] buffer = new byte[64 * 1024];
        long told = 0;
        for (int read; (read = in.read(buffer)) >= 0; ) {
            if (run.stopped) {
                throw new IOException("stopped");
            }
            out.write(buffer, 0, read);
            done += read;
            moved[0] += read;
            long now = System.nanoTime();
            if (told == 0 || now - told > 500_000_000L) {
                told = now;
                tell(context, label, MOVING, done, all, null);
            }
        }
    }

    private static void tell(Context context, String label, int how, long a, long b, String text) {
        Context app = context.getApplicationContext();
        String library = ScionJobService.library(app);
        // A second load does nothing.
        if (library != null) {
            System.loadLibrary(library);
        }
        nativeEvent(app, label, how, a, b, text);
    }

    // --- The files ---

    private static void forget(Context context, String name) {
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

    private static void write(Context context, String name, JSONObject asked) throws IOException {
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
