package dev.scion.runner;

import android.app.RemoteInput;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.os.Bundle;
import android.system.ErrnoException;
import android.system.Os;
import android.util.Log;
import java.util.HashMap;
import java.util.Map;

/**
 * What the system wakes the app for on account of a notification: one is due, a button was tapped that needs no
 * screen, one was swiped away, or the alarms have to be set again. There may be no activity, and nothing here asks for
 * one.
 *
 * <p>Only the manifest of an app with the {@code push} module declares it, not exported: the system's own broadcasts
 * reach it, and no other app does.
 */
public final class ScionNotificationReceiver extends BroadcastReceiver {
    private static final String TAG = "Scion";
    static final String DUE = "dev.scion.notification.DUE";
    static final String BUTTON = "dev.scion.notification.BUTTON";
    static final String DISMISSED = "dev.scion.notification.DISMISSED";
    static final String EXTRA_DUE = "scion.due";

    /** What Rust has not finished yet, by a number that is never used twice. */
    private static final Map<Long, Runnable> OPEN = new HashMap<>();
    private static long last;

    /** Gives what the user did to {@code push::on_response}. {@code button} is empty for one that was swiped away. */
    private static native void nativeResponse(
            Context app, long run, String id, String button, String text, String link, String payload);

    /** Gives a push that shows nothing to {@code push::on_background_push}. */
    private static native void nativeMessage(Context app, long run, String payload, String title, String body);

    /** Gives what a push service said about this phone: a token, or why there is none. */
    private static native void nativeToken(Context app, String token, String failure);

    @Override
    public void onReceive(Context context, Intent intent) {
        String action = intent.getAction() == null ? "" : intent.getAction();
        String id = intent.getStringExtra(ScionLaunch.EXTRA_ID);
        switch (action) {
            case DUE:
                ScionNotifications.isDue(context, id, intent.getLongExtra(EXTRA_DUE, 0));
                break;
            case Intent.ACTION_BOOT_COMPLETED:
            case Intent.ACTION_MY_PACKAGE_REPLACED:
                ScionNotifications.rearm(context, false);
                break;
            case Intent.ACTION_TIME_CHANGED:
            case Intent.ACTION_TIMEZONE_CHANGED:
                ScionNotifications.rearm(context, true);
                break;
            case BUTTON:
            case DISMISSED:
                Bundle typed = RemoteInput.getResultsFromIntent(intent);
                CharSequence text = typed == null ? null : typed.getCharSequence(ScionLaunch.TYPED);
                if (BUTTON.equals(action)) {
                    // Android leaves it there, and with a typed answer it would show a wheel for ever.
                    ScionNotifications.cancel(context, id);
                }
                PendingResult result = goAsync();
                Context app = context.getApplicationContext();
                String said = text == null ? null : text.toString();
                inRust(app, "a button of a notification", result::finish, run -> nativeResponse(
                        app, run, id, text(intent, ScionLaunch.EXTRA_BUTTON), said, text(intent, ScionLaunch.EXTRA_LINK),
                        text(intent, ScionLaunch.EXTRA_PAYLOAD)));
                break;
            default:
                break;
        }
    }

    private static String text(Intent intent, String key) {
        String text = intent.getStringExtra(key);
        return text == null ? "" : text;
    }

    /**
     * For a push service that is no part of the runner, such as Firebase: a message came, with its data as a JSON
     * object. {@code done} runs once, when the app is done with it or had too long.
     */
    public static void message(Context context, String payload, String title, String body, Runnable done) {
        Context app = context.getApplicationContext();
        inRust(app, "a push", done, run -> nativeMessage(app, run, payload, title, body));
    }

    /** For a push service: this phone is reached with {@code token}, or, if that is {@code null}, why it is not. */
    public static void token(Context context, String token, String failure) {
        Context app = context.getApplicationContext();
        ScionNotifications.defaultChannel(app);
        inRust(app, "a token", () -> {}, run -> {
            nativeToken(app, token, failure);
            finished(run);
        });
    }

    private interface Call {
        void with(long run);
    }

    private static void inRust(Context app, String what, Runnable done, Call call) {
        long run;
        synchronized (OPEN) {
            run = ++last;
            OPEN.put(run, done);
        }
        // Loading the library and the app's launch function take time, and this may be the main thread.
        new Thread(() -> {
            try {
                ScionJobService.attach(app);
                try {
                    Os.setenv("SCION_APP_DATA_DIR", app.getFilesDir().getPath(), true);
                } catch (ErrnoException ignored) {
                    // Storage calls will report the missing directory.
                }
                String library = ScionJobService.library(app);
                if (library != null) {
                    System.loadLibrary(library);
                }
                call.with(run);
            } catch (RuntimeException | UnsatisfiedLinkError e) {
                Log.e(TAG, what + " did not reach the app: " + e);
                finished(run);
            }
        }, "scion-push").start();
    }

    /** Called by Rust once for each run, on any thread. */
    static void finished(long run) {
        Runnable done;
        synchronized (OPEN) {
            done = OPEN.remove(run);
        }
        if (done != null) {
            done.run();
        }
    }
}
