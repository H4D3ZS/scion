package dev.scion.runner;

import android.content.Context;
import android.system.ErrnoException;
import android.system.Os;
import android.util.Log;

/**
 * The one door into the app's Rust. The system starts a process for an activity, for a button of a notification, for a
 * push, for a task or for a transfer, and loading the library runs the app's {@code on_launch}, which may read its files. So
 * where they are is said before, whatever the process was started for.
 */
final class ScionStart {
    private static final String TAG = "Scion";

    private ScionStart() {}

    /** Loads {@code library}, unless a host app has done it: then it is {@code null}. A second call does nothing. */
    static void load(Context context, String library) {
        // There is none yet in `attachBaseContext` of a host's application.
        Context app = context.getApplicationContext() == null ? context : context.getApplicationContext();
        ScionJobService.attach(app);
        try {
            Os.setenv("SCION_APP_DATA_DIR", app.getFilesDir().getPath(), true);
        } catch (ErrnoException e) {
            Log.e(TAG, "the app does not know its own folder: " + e);
        }
        if (library != null) {
            System.loadLibrary(library);
        }
    }

    /**
     * Runs {@code work} on a thread of its own. An exception that nobody catches there would end the app, and at the next
     * start again.
     */
    static void apart(String name, Runnable work) {
        new Thread(() -> safely(name, work), name).start();
    }

    /** Runs {@code work}, and writes down what it throws. */
    static void safely(String name, Runnable work) {
        try {
            work.run();
        } catch (RuntimeException | LinkageError | OutOfMemoryError e) {
            Log.e(TAG, name + ": " + e);
        }
    }
}
