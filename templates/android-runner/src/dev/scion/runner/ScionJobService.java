package dev.scion.runner;

import android.app.job.JobInfo;
import android.app.job.JobParameters;
import android.app.job.JobScheduler;
import android.app.job.JobService;
import android.content.ComponentName;
import android.content.Context;
import android.content.pm.PackageManager;
import android.os.Bundle;
import android.os.PersistableBundle;
import android.system.ErrnoException;
import android.system.Os;
import android.util.Log;
import java.util.HashMap;
import java.util.Iterator;
import java.util.Map;

/**
 * Runs the tasks an app registered with {@code scion_core::background}, through the platform's
 * {@link JobScheduler}. The system may start the process for one with no activity in it: the library
 * is loaded here then, and its {@code JNI_OnLoad} registers the tasks again.
 *
 * <p>Only the manifest of an app that has such tasks declares it, so that no other app has a service.
 */
public final class ScionJobService extends JobService {
    private static final String TAG = "Scion";
    private static final String TASK = "scion.task";
    /** Jobs are numbered per app, and the host app or a library may have some of its own. */
    private static final int NUMBERS = 0x5C000000;

    /** What Rust has not finished yet, by a number that is never used twice. */
    private static final Map<Long, Run> RUNS = new HashMap<>();
    private static long lastRun;
    /** The application, which lives as long as the process. */
    private static volatile Context app;

    private static final class Run {
        final ScionJobService service;
        final JobParameters job;
        /** Whether Rust knows it, and can be told that the time is up. */
        boolean started;

        Run(ScionJobService service, JobParameters job) {
            this.service = service;
            this.job = job;
        }
    }

    private static native void nativeRun(Context app, long run, String task);

    private static native void nativeExpire(long run);

    /** Gives {@link #schedule} the application it schedules for. */
    static void attach(Context context) {
        app = context.getApplicationContext();
    }

    /** The application, once something of the app has started. */
    static Context app() {
        return app;
    }

    /**
     * Asks the system to run {@code task} once, no sooner than {@code afterSecs} from now, in place of
     * an earlier request for it. Returns why it was refused, or {@code null}. Called by Rust on any
     * thread.
     *
     * <p>A restart of the phone forgets the request unless the app has the permission to hear of one, which the
     * {@code background-tasks} module asks for.
     */
    static String schedule(String task, boolean processing, int afterSecs) {
        Context context = app;
        JobScheduler scheduler = context == null
                ? null
                : (JobScheduler) context.getSystemService(Context.JOB_SCHEDULER_SERVICE);
        if (scheduler == null) {
            return "the app has not started yet";
        }
        PersistableBundle extras = new PersistableBundle();
        extras.putString(TASK, task);
        try {
            int number = number(task);
            for (int taken : new int[] {number, number ^ 1}) {
                JobInfo waiting = scheduler.getPendingJob(taken);
                String other = waiting == null ? task : waiting.getExtras().getString(TASK);
                if (!task.equals(other)) {
                    return "its job number is that of `" + other + "`: rename one of them";
                }
            }
            // A task asks for its next run while it runs, and to schedule the number of a running job
            // stops it. So each task has two, and the other one is what an earlier request may have.
            if (isRunning(number)) {
                number ^= 1;
            } else if (!isRunning(number ^ 1)) {
                scheduler.cancel(number ^ 1);
            }
            JobInfo job = new JobInfo.Builder(number, new ComponentName(context, ScionJobService.class))
                    // The system takes no job without a condition, and this is one.
                    .setMinimumLatency(afterSecs * 1000L)
                    .setRequiresDeviceIdle(processing)
                    .setPersisted(context.checkSelfPermission("android.permission.RECEIVE_BOOT_COMPLETED")
                            == PackageManager.PERMISSION_GRANTED)
                    .setExtras(extras)
                    .build();
            return scheduler.schedule(job) == JobScheduler.RESULT_SUCCESS ? null : "the job scheduler refused it";
        } catch (IllegalArgumentException e) {
            return "the manifest does not declare the service, which the `background-tasks` module does: " + e.getMessage();
        } catch (RuntimeException e) {
            return e.toString();
        }
    }

    /** An even number, the same in every process: {@link String#hashCode} is specified. */
    static int number(String task) {
        return NUMBERS | (task.hashCode() & 0x7FFFFF) << 1;
    }

    private static boolean isRunning(int number) {
        synchronized (RUNS) {
            for (Run run : RUNS.values()) {
                if (run.job.getJobId() == number) {
                    return true;
                }
            }
            return false;
        }
    }

    /** Called by Rust once for each run, on any thread: the handler finished, or its time was up. */
    static void finished(long run, boolean succeeded) {
        Run over;
        synchronized (RUNS) {
            over = RUNS.remove(run);
        }
        // Without one the system has stopped the job, and waits for no answer.
        if (over != null) {
            if (!succeeded) {
                Log.w(TAG, "the background task " + over.job.getExtras().getString(TASK) + " failed");
            }
            // Not again: as on iOS, a task that wants another run asks for it.
            over.service.jobFinished(over.job, false);
        }
    }

    @Override
    public void onCreate() {
        super.onCreate();
        attach(this);
        // Where `scion_platform::storage` keeps its files, as in `ScionHost`.
        try {
            Os.setenv("SCION_APP_DATA_DIR", getFilesDir().getPath(), true);
        } catch (ErrnoException ignored) {
            // Storage calls will report the missing directory.
        }
    }

    @Override
    public boolean onStartJob(JobParameters job) {
        String task = job.getExtras().getString(TASK, "");
        long id;
        Run run = new Run(this, job);
        synchronized (RUNS) {
            id = ++lastRun;
            RUNS.put(id, run);
        }
        // This is the main thread, and the handler may take minutes.
        new Thread(() -> start(id, run, task), "scion-task").start();
        return true;
    }

    private void start(long id, Run run, String task) {
        try {
            String library = library(app);
            // Without a name the host app has loaded it. A second load does nothing.
            if (library != null) {
                System.loadLibrary(library);
            }
            synchronized (RUNS) {
                if (!RUNS.containsKey(id)) {
                    return;
                }
                run.started = true;
            }
            nativeRun(app, id, task);
        } catch (RuntimeException | UnsatisfiedLinkError e) {
            // Or the system would wait until the time is up, and the app would pay for it.
            Log.e(TAG, "the background task " + task + " did not run: " + e);
            finished(id, false);
        }
    }

    @Override
    public boolean onStopJob(JobParameters job) {
        long id = 0;
        boolean started = false;
        synchronized (RUNS) {
            for (Iterator<Map.Entry<Long, Run>> runs = RUNS.entrySet().iterator(); runs.hasNext(); ) {
                Map.Entry<Long, Run> entry = runs.next();
                if (entry.getValue().job.getJobId() == job.getJobId()) {
                    id = entry.getKey();
                    started = entry.getValue().started;
                    runs.remove();
                    break;
                }
            }
        }
        if (started) {
            nativeExpire(id);
        }
        return false;
    }

    /** The app's library, as the activity finds it; {@code null} in a host app without that activity. */
    static String library(Context context) {
        try {
            Bundle data = context.getPackageManager()
                    .getActivityInfo(new ComponentName(context, ScionActivity.class), PackageManager.GET_META_DATA)
                    .metaData;
            return data == null ? null : data.getString("scion.native_lib");
        } catch (PackageManager.NameNotFoundException e) {
            return null;
        }
    }
}
