package dev.scion.runner;

import android.app.AlarmManager;
import android.app.PendingIntent;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.util.Log;
import java.util.Collections;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.Set;
import org.json.JSONObject;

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
    /** An answer was on its way to the app a while ago. If the process ended before it was dealt with, it is given again. */
    static final String AGAIN = "dev.scion.notification.AGAIN";
    private static final String EXTRA_ROUND = "scion.round";
    /** How long after the answer, and after each look at it. Then it waits for the next start of the app. */
    private static final long[] ROUNDS_MS = {60_000, 10 * 60_000, 60 * 60_000};

    /** What Rust has not finished yet, by a number that is never used twice. */
    private static final Map<Long, Runnable> OPEN = new HashMap<>();
    private static long last;

    /**
     * Gives what the user did to {@code push::on_response}. {@code button} is empty for one that was swiped away, and
     * {@code key} names it in {@link ScionAnswers}.
     */
    private static native void nativeResponse(
            Context app, long run, String key, String id, String button, String text, String link, String payload);

    /** Gives the answers that a process before this one did not finish to {@code push::on_response}. */
    private static native void nativeAgain(Context app, long run);

    /**
     * Gives a push to the app: to {@code push::on_background_push}, or, if {@code shown} says what it shows, to
     * {@code push::on_present}. That is a JSON object with {@code title}, {@code body}, {@code channel}, {@code tag} and
     * {@code id}, or {@code null}.
     */
    private static native void nativeMessage(Context app, long run, String payload, String shown);

    /** Gives what a push service said about this phone: a token, or why there is none. */
    private static native void nativeToken(Context app, String token, String failure);

    @Override
    public void onReceive(Context context, Intent intent) {
        // On the main thread, where an exception ends the app, and at the next start of the phone again.
        ScionStart.safely("a notification", () -> receive(context, intent));
    }

    private void receive(Context context, Intent intent) {
        String action = intent.getAction() == null ? "" : intent.getAction();
        String id = intent.getStringExtra(ScionLaunch.EXTRA_ID);
        switch (action) {
            case DUE:
                ScionNotifications.isDue(context, id, intent.getLongExtra(EXTRA_DUE, 0));
                break;
            case Intent.ACTION_BOOT_COMPLETED:
            case Intent.ACTION_MY_PACKAGE_REPLACED:
            case Intent.ACTION_TIME_CHANGED:
            case Intent.ACTION_TIMEZONE_CHANGED:
                ScionNotifications.rearm(context);
                if (ScionAnswers.wait(context)) {
                    // The look at it that was asked for is forgotten with the other alarms.
                    look(context, 0);
                }
                break;
            case AGAIN:
                again(context, intent.getIntExtra(EXTRA_ROUND, 0));
                break;
            case BUTTON:
            case DISMISSED:
                answer(context, intent, BUTTON.equals(action), id);
                break;
            default:
                break;
        }
    }

    /** The buttons that were pressed in this process, by notification and the time it was made. The last ones are enough. */
    private static final Set<String> PRESSED = Collections.newSetFromMap(new LinkedHashMap<String, Boolean>() {
        @Override
        protected boolean removeEldestEntry(Map.Entry<String, Boolean> eldest) {
            return size() > 64;
        }
    });

    private void answer(Context context, Intent intent, boolean isButton, String id) {
        String button = text(intent, ScionLaunch.EXTRA_BUTTON);
        // The notification goes with the first press, but a second can be on its way already. With a key of its own the server
        // could not tell it from another order.
        if (isButton && !PRESSED.add(id + "\n" + button + "\n" + intent.getLongExtra(ScionLaunch.EXTRA_POSTED, 0))) {
            return;
        }
        String said = ScionLaunch.typed(intent);
        String link = text(intent, ScionLaunch.EXTRA_LINK);
        String payload = text(intent, ScionLaunch.EXTRA_PAYLOAD);
        // First of all: whatever ends the process now, the answer is there.
        String key = ScionAnswers.keep(
                context, isButton ? ScionAnswers.BUTTON : ScionAnswers.DISMISS, id, button, said, link, payload);
        if (isButton) {
            // Android leaves it there, and with a typed answer it would show a wheel for ever.
            ScionNotifications.dismiss(context, id);
            look(context, 0);
        }
        PendingResult result = goAsync();
        Context app = context.getApplicationContext();
        inRust(app, "a button of a notification", result::finish,
                run -> nativeResponse(app, run, key, id, button, said, link, payload));
    }

    private void again(Context context, int round) {
        if (!ScionAnswers.wait(context)) {
            return;
        }
        look(context, round + 1);
        PendingResult result = goAsync();
        Context app = context.getApplicationContext();
        inRust(app, "an answer from before", result::finish, run -> nativeAgain(app, run));
    }

    /** Has the system look after a while whether an answer still waits, in place of an earlier request to look. */
    private static void look(Context context, int round) {
        AlarmManager alarms = (AlarmManager) context.getSystemService(Context.ALARM_SERVICE);
        if (alarms != null && round < ROUNDS_MS.length) {
            Intent intent = new Intent(context, ScionNotificationReceiver.class).setAction(AGAIN).putExtra(EXTRA_ROUND, round);
            PendingIntent alarm = PendingIntent.getBroadcast(
                    context, 0, intent, PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
            // With too many alarms in the app there is no look, and the answer itself still goes to the app.
            ScionStart.safely("a look at the answers", () -> alarms.setAndAllowWhileIdle(
                    AlarmManager.RTC_WAKEUP, System.currentTimeMillis() + ROUNDS_MS[round], alarm));
        }
    }

    private static String text(Intent intent, String key) {
        String text = intent.getStringExtra(key);
        return text == null ? "" : text;
    }

    /**
     * For a push service that is no part of the runner, such as Firebase: a message came, with its data as a JSON
     * object. {@code shown} is {@code null} for one that shows nothing, or has its {@code title}, {@code body},
     * {@code channel}, {@code tag} and the {@code id} that the service gave it. {@code done} runs once, when the app is done
     * with it or had 17 seconds.
     */
    public static void message(Context context, String payload, JSONObject shown, Runnable done) {
        Context app = context.getApplicationContext();
        inRust(app, "a push", done, run -> nativeMessage(app, run, payload, shown == null ? null : shown.toString()));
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
        ScionStart.apart("scion-push", () -> {
            try {
                ScionStart.load(app, ScionJobService.library(app));
                call.with(run);
            } catch (RuntimeException | LinkageError e) {
                Log.e(TAG, what + " did not reach the app: " + e);
                finished(run);
            }
        });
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
