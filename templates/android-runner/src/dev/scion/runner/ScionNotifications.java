package dev.scion.runner;

import android.app.AlarmManager;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.RemoteInput;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageInfo;
import android.content.pm.PackageManager;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.net.Uri;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.provider.Settings;
import android.util.Log;
import java.io.DataInputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.security.SecureRandom;
import java.util.ArrayList;
import java.util.Calendar;
import java.util.Iterator;
import java.util.List;
import java.util.TimeZone;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/**
 * The notifications of {@code scion_platform::sdk::push} on Android: channels, what waits, and what is shown.
 *
 * <p>What waits is in a file, and an alarm of the system's wakes {@link ScionNotificationReceiver} for it, so it comes
 * also when the process has ended and after the phone was restarted. Nothing here needs an activity or Rust.
 */
final class ScionNotifications {
    private static final String TAG = "Scion";
    private static final String PERMISSION = "android.permission.POST_NOTIFICATIONS";
    /** Every notification of this class has its id as its tag, and this number. */
    private static final int NUMBER = 0x5C10;
    /** The number that Firebase gives to what it shows, so that one of the same tag takes the place of the other. */
    private static final int FIREBASE = 0;
    static final String DEFAULT_CHANNEL = "scion_default";
    /**
     * As many as iOS keeps ({@code push::MOST_PENDING}). Android ends an app that sets more than 500 alarms, and others in
     * the app have some, too.
     */
    static final int MOST_WAITING = 64;

    /** The system may let an alarm in late to save the battery, by an hour or so. While the process lives, this is exact. */
    private static final long EXACT_MS = 15 * 60_000L;

    /** What the user allows: the codes that Rust reads. */
    static final int NOT_ASKED = 0;
    static final int GRANTED = 1;
    static final int DENIED = 2;
    static final int UNDECLARED = 3;

    private static final Handler SOON = new Handler(Looper.getMainLooper());

    private ScionNotifications() {}

    // --- What Rust calls, on any thread: over the application, which the activity or the receiver set ---

    private static final String NO_APP = "blocked:the app has not started yet";
    private static final String NO_ROOM = "failed:the phone has no room to write it down, and it could come again";

    static int allowed() {
        Context app = ScionJobService.app();
        return app == null ? NOT_ASKED : permission(app);
    }

    static String schedule(String json) {
        Context app = ScionJobService.app();
        return app == null ? NO_APP : schedule(app, json);
    }

    static String channels(String json) {
        Context app = ScionJobService.app();
        if (app == null) {
            return NO_APP;
        }
        channels(app, json);
        return null;
    }

    /** Shows a push that came while the app is open. What waits under the same id goes on waiting. */
    static String show(String json) {
        Context app = ScionJobService.app();
        if (app == null) {
            return NO_APP;
        }
        try {
            post(app, new JSONObject(json));
            return null;
        } catch (JSONException | RuntimeException e) {
            return "failed:" + e;
        }
    }

    static String cancel(String id) {
        Context app = ScionJobService.app();
        if (app == null) {
            return NO_APP;
        }
        return cancel(app, id) ? null : NO_ROOM;
    }

    static String cancelAll(String unused) {
        Context app = ScionJobService.app();
        if (app == null) {
            return NO_APP;
        }
        return cancelAll(app) ? null : NO_ROOM;
    }

    static String pending() {
        Context app = ScionJobService.app();
        return app == null ? "[]" : pending(app);
    }

    // --- What the user allows ---

    static int permission(Context context) {
        if (Build.VERSION.SDK_INT >= 33) {
            if (context.checkSelfPermission(PERMISSION) == PackageManager.PERMISSION_GRANTED) {
                return GRANTED;
            }
            if (!declares(context, PERMISSION)) {
                return UNDECLARED;
            }
            return read(context).optBoolean("refused") ? DENIED : NOT_ASKED;
        }
        NotificationManager manager = manager(context);
        return manager != null && manager.areNotificationsEnabled() ? GRANTED : DENIED;
    }

    /**
     * What came of the system's question. {@code mayAskAgain} is what the activity says after it, and is true once the
     * user has said no: one who swiped the question away has not answered, and Android leaves everything as it was.
     */
    static synchronized void answered(Context context, boolean granted, boolean mayAskAgain) {
        if (granted || mayAskAgain) {
            JSONObject kept = read(context);
            try {
                kept.put("refused", !granted);
            } catch (JSONException e) {
                return;
            }
            write(context, kept);
        }
    }

    static boolean declares(Context context, String permission) {
        try {
            PackageInfo info = context.getPackageManager()
                    .getPackageInfo(context.getPackageName(), PackageManager.GET_PERMISSIONS);
            for (String asked : info.requestedPermissions == null ? new String[0] : info.requestedPermissions) {
                if (permission.equals(asked)) {
                    return true;
                }
            }
        } catch (PackageManager.NameNotFoundException e) {
            Log.w(TAG, "the app does not find itself: " + e);
        }
        return false;
    }

    // --- Channels ---

    /** Makes the channels in {@code json} and keeps the list, for a process that has no Rust to ask. */
    static synchronized void channels(Context context, String json) {
        try {
            JSONObject kept = read(context);
            kept.put("channels", new JSONArray(json));
            write(context, kept);
            makeChannels(context, kept);
        } catch (JSONException e) {
            Log.e(TAG, "notification channels: " + e);
        }
    }

    /** Makes those that are not there. One that is keeps what the user chose; only its name may change. */
    private static void makeChannels(Context context, JSONObject kept) {
        NotificationManager manager = manager(context);
        if (Build.VERSION.SDK_INT < 26 || manager == null) {
            return;
        }
        JSONArray channels = kept.optJSONArray("channels");
        for (int i = 0; channels != null && i < channels.length(); i++) {
            JSONObject asked = channels.optJSONObject(i);
            NotificationChannel channel = new NotificationChannel(
                    asked.optString("id"), asked.optString("name"), asked.optInt("importance", 3));
            channel.setDescription(asked.optString("description"));
            channel.setShowBadge(asked.optBoolean("badge", true));
            manager.createNotificationChannel(channel);
        }
    }

    /** The channel a notification goes to: its own if it exists, or the default, made only when it is needed. */
    private static String channel(Context context, String asked) {
        NotificationManager manager = manager(context);
        if (manager.getNotificationChannel(asked) != null) {
            return asked;
        }
        if (manager.getNotificationChannel(DEFAULT_CHANNEL) == null) {
            CharSequence name = context.getApplicationInfo().loadLabel(context.getPackageManager());
            manager.createNotificationChannel(
                    new NotificationChannel(DEFAULT_CHANNEL, name, NotificationManager.IMPORTANCE_DEFAULT));
        }
        return DEFAULT_CHANNEL;
    }

    /** Makes the default channel. Google's code shows a push while the app is closed, in a channel that has to be there. */
    static void defaultChannel(Context context) {
        if (Build.VERSION.SDK_INT >= 26 && manager(context) != null) {
            channel(context, DEFAULT_CHANNEL);
        }
    }

    // --- What waits ---

    /**
     * Shows the notification in {@code json}, or keeps it until it is due, in place of an earlier one with its id.
     * Returns why it did not, or {@code null}.
     */
    static synchronized String schedule(Context context, String json) {
        int allowed = permission(context);
        if (allowed != GRANTED) {
            return allowed == UNDECLARED
                    ? "blocked:the manifest does not declare " + PERMISSION + ", which `push` under [sdk] enabled does"
                    : "blocked:the user has not allowed notifications: ask with `push::authorize`, or point to the "
                            + "system's settings after a refusal";
        }
        try {
            JSONObject asked = new JSONObject(json);
            String image = asked.optString("image");
            if (!image.isEmpty() && !new File(image).canRead()) {
                return "failed:the picture " + image + " cannot be read";
            }
            String id = asked.getString("id");
            if (clockJump(read(context)) != 0) {
                // Before anything is counted from the new time.
                rearm(context);
            }
            if (!forget(context, id)) {
                return "failed:there is no room to take the place of the one that waits";
            }
            JSONObject trigger = asked.getJSONObject("trigger");
            long now = System.currentTimeMillis();
            long due = due(trigger, now, TimeZone.getDefault());
            if (due < 0) {
                return "failed:the moment it was to come at is over";
            }
            if (due <= now) {
                post(context, asked);
                return null;
            }
            asked.put("due", due);
            JSONObject kept = read(context);
            if (waiting(kept).length() >= MOST_WAITING) {
                return "failed:" + MOST_WAITING + " notifications wait already, and that is the most: schedule the next "
                        + "ones when some of them have come";
            }
            waiting(kept).put(id, asked);
            if (!write(context, kept)) {
                return "failed:there is no room to keep it until it is due";
            }
            arm(context, id, due, now);
            return null;
        } catch (JSONException | RuntimeException e) {
            return "failed:" + e;
        }
    }

    /** When {@code trigger} is due next, in milliseconds since 1970; negative if never again. */
    static long due(JSONObject trigger, long now, TimeZone zone) {
        switch (trigger.optString("kind")) {
            case "after":
            case "every":
                return now + trigger.optLong("secs") * 1000L;
            case "at": {
                long at = trigger.optLong("ms");
                return at > now ? at : -1;
            }
            case "clock": {
                Calendar next = Calendar.getInstance(zone);
                next.setTimeInMillis(now);
                next.set(Calendar.HOUR_OF_DAY, trigger.optInt("hour"));
                next.set(Calendar.MINUTE, trigger.optInt("minute"));
                next.set(Calendar.SECOND, 0);
                next.set(Calendar.MILLISECOND, 0);
                // Java's week begins with 1 on Sunday, and ours on Monday; 0 is every day.
                int weekday = trigger.optInt("weekday");
                while (next.getTimeInMillis() <= now
                        || (weekday != 0 && next.get(Calendar.DAY_OF_WEEK) != weekday % 7 + 1)) {
                    next.add(Calendar.DAY_OF_MONTH, 1);
                }
                return next.getTimeInMillis();
            }
            default:
                return -1;
        }
    }

    /** An alarm fired, or the timer that is faster while the process lives. The second of the two finds nothing. */
    static synchronized void isDue(Context context, String id, long due) {
        JSONObject kept = read(context);
        JSONObject asked = waiting(kept).optJSONObject(id);
        if (asked == null || asked.optLong("due") != due) {
            return;
        }
        if (clockJump(kept) != 0) {
            // Somebody set the clock, which is what let this alarm go off, or held it back.
            rearm(context);
            return;
        }
        comes(context, kept, id, asked);
    }

    /** Shows one that is due, and sets the next time of one that repeats. */
    private static void comes(Context context, JSONObject kept, String id, JSONObject asked) {
        long now = System.currentTimeMillis();
        JSONObject trigger = asked.optJSONObject("trigger");
        String kind = trigger.optString("kind");
        boolean again = "every".equals(kind) || "clock".equals(kind);
        try {
            if (again) {
                long next = due(trigger, now, TimeZone.getDefault());
                asked.put("due", next);
                write(context, kept);
                arm(context, id, next, now);
            } else {
                waiting(kept).remove(id);
                write(context, kept);
            }
        } catch (JSONException e) {
            Log.e(TAG, "notification " + id + " does not come again: " + e);
        }
        post(context, asked);
    }

    /**
     * Sets every alarm again. Android forgets them when the phone starts again, when the app is updated, and when the
     * user stops the app by force, and says nothing of the last; so this runs whenever the app starts, too. **What is
     * overdue is shown first**: the phone was off or asleep, or the clock was set past it.
     */
    static synchronized void rearm(Context context) {
        JSONObject kept = read(context);
        if (kept.optJSONArray("channels") != null) {
            makeChannels(context, kept);
        }
        JSONObject waiting = waiting(kept);
        if (waiting.length() == 0) {
            return;
        }
        long jump = clockJump(kept);
        long now = System.currentTimeMillis();
        List<String> over = new ArrayList<>();
        for (Iterator<String> ids = waiting.keys(); ids.hasNext(); ) {
            String id = ids.next();
            JSONObject asked = waiting.optJSONObject(id);
            JSONObject trigger = asked.optJSONObject("trigger");
            String kind = trigger.optString("kind");
            long due = asked.optLong("due");
            if ("after".equals(kind) || "every".equals(kind)) {
                // An hour from now stays an hour, whatever the clock says.
                due += jump;
            }
            boolean isOver = due <= now;
            if (!isOver && "clock".equals(kind)) {
                // Half past eight is another moment after the clock was set, and in another time zone.
                due = due(trigger, now, TimeZone.getDefault());
            }
            try {
                asked.put("due", due);
            } catch (JSONException e) {
                continue;
            }
            if (isOver) {
                over.add(id);
            } else {
                arm(context, id, due, now);
            }
        }
        write(context, kept);
        for (String id : over) {
            comes(context, kept, id, waiting.optJSONObject(id));
        }
    }

    /** What the clock says, less the time since the phone started, which nobody can set. */
    private static long clock() {
        return System.currentTimeMillis() - SystemClock.elapsedRealtime();
    }

    /** By how much the clock was set since {@code kept} was written. 0 after a restart, where nothing can tell. */
    private static long clockJump(JSONObject kept) {
        if (!kept.has("clock") || kept.optInt("start") != start) {
            return 0;
        }
        long jump = clock() - kept.optLong("clock");
        // The network puts the clock right by a little all the time.
        return Math.abs(jump) < 2_000 ? 0 : jump;
    }

    /** Which start of the phone this is. */
    private static int start;

    private static int startOf(Context context) {
        return Settings.Global.getInt(context.getContentResolver(), Settings.Global.BOOT_COUNT, 0);
    }

    private static void arm(Context context, String id, long due, long now) {
        AlarmManager alarms = (AlarmManager) context.getSystemService(Context.ALARM_SERVICE);
        PendingIntent alarm = alarm(context, id, due);
        try {
            // Only an app that is a clock or a calendar may have exact ones, and then it has asked for them.
            if (Build.VERSION.SDK_INT >= 31 && alarms.canScheduleExactAlarms() || Build.VERSION.SDK_INT < 31) {
                alarms.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, due, alarm);
            } else {
                alarms.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, due, alarm);
            }
        } catch (RuntimeException e) {
            // Too many alarms, or the permission for exact ones was taken away. The file has it, and the next start tries again.
            Log.e(TAG, "notification " + id + " has no alarm: " + e);
        }
        if (due - now <= EXACT_MS) {
            Context app = context.getApplicationContext();
            SOON.postDelayed(() -> ScionStart.safely("a notification", () -> isDue(app, id, due)), due - now);
        }
    }

    private static PendingIntent alarm(Context context, String id, long due) {
        Intent intent = new Intent(context, ScionNotificationReceiver.class)
                .setAction(ScionNotificationReceiver.DUE)
                .setData(name(id, "due"))
                .putExtra(ScionLaunch.EXTRA_ID, id)
                .putExtra(ScionNotificationReceiver.EXTRA_DUE, due);
        return PendingIntent.getBroadcast(context, 0, intent,
                PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
    }

    /**
     * Tells one intent from another: the system gives the same pending intent for two that differ only in their extras, and
     * a number made of the id would be the same for some of them.
     */
    private static Uri name(String id, String what) {
        return Uri.fromParts("scion-notification", what, id);
    }

    /** The ids of what waits, as a JSON array. */
    static synchronized String pending(Context context) {
        JSONArray ids = new JSONArray();
        for (Iterator<String> all = waiting(read(context)).keys(); all.hasNext(); ) {
            ids.put(all.next());
        }
        return ids.toString();
    }

    /** Takes {@code id} back, whether it waits or is shown. {@code false} when it could come again. */
    static synchronized boolean cancel(Context context, String id) {
        boolean isGone = forget(context, id);
        dismiss(context, id);
        return isGone;
    }

    /** Takes away what is shown of {@code id}, and leaves what waits: a daily reminder comes again tomorrow. */
    static void dismiss(Context context, String id) {
        NotificationManager manager = manager(context);
        if (manager != null) {
            manager.cancel(id, NUMBER);
            manager.cancel(id, FIREBASE);
        }
    }

    /** Takes back everything. {@code false} when something could come again. */
    static synchronized boolean cancelAll(Context context) {
        JSONObject kept = read(context);
        List<String> ids = new ArrayList<>();
        for (Iterator<String> all = waiting(kept).keys(); all.hasNext(); ) {
            ids.add(all.next());
        }
        for (String id : ids) {
            disarm(context, id);
            waiting(kept).remove(id);
        }
        NotificationManager manager = manager(context);
        if (manager != null) {
            manager.cancelAll();
        }
        // Without room for a new file the old one goes, with the channels, which the app declares at its next start.
        return ids.isEmpty() || write(context, kept) || file(context).delete();
    }

    /** {@code false} when it is still in the file. */
    private static boolean forget(Context context, String id) {
        JSONObject kept = read(context);
        if (waiting(kept).remove(id) == null) {
            return true;
        }
        disarm(context, id);
        return write(context, kept);
    }

    private static void disarm(Context context, String id) {
        AlarmManager alarms = (AlarmManager) context.getSystemService(Context.ALARM_SERVICE);
        if (alarms != null) {
            alarms.cancel(alarm(context, id, 0));
        }
    }

    // --- What is shown ---

    /** Shows {@code asked} now. */
    @SuppressWarnings("deprecation")
    static void post(Context context, JSONObject asked) {
        NotificationManager manager = manager(context);
        if (manager == null) {
            return;
        }
        String id = asked.optString("id");
        String thread = asked.optString("thread");
        boolean silent = asked.optBoolean("silent");
        Notification.Builder builder;
        if (Build.VERSION.SDK_INT >= 26) {
            builder = new Notification.Builder(context, channel(context, asked.optString("channel")));
            if (silent) {
                // The channel makes the sound, and this is how one notification of it stays quiet.
                builder.setGroupAlertBehavior(Notification.GROUP_ALERT_SUMMARY);
                thread = thread.isEmpty() ? "scion.silent" : thread;
            }
        } else {
            int level = asked.optInt("level", 1);
            builder = new Notification.Builder(context)
                    .setPriority(level == 0 ? Notification.PRIORITY_LOW
                            : level > 1 ? Notification.PRIORITY_HIGH : Notification.PRIORITY_DEFAULT)
                    .setDefaults(silent ? 0 : Notification.DEFAULT_ALL);
        }
        String body = asked.optString("body");
        builder.setContentTitle(asked.optString("title"))
                .setContentText(body)
                .setSmallIcon(icon(context))
                .setAutoCancel(true)
                .setShowWhen(true)
                .setContentIntent(tap(context, asked, "", false));
        if (!asked.optString("subtitle").isEmpty()) {
            builder.setSubText(asked.optString("subtitle"));
        }
        if (asked.optInt("badge") > 0) {
            builder.setNumber(asked.optInt("badge"));
        }
        if (!thread.isEmpty()) {
            builder.setGroup(thread);
        }
        String image = asked.optString("image");
        Bitmap picture = image.isEmpty() ? null : BitmapFactory.decodeFile(image);
        if (picture != null) {
            builder.setLargeIcon(picture)
                    .setStyle(new Notification.BigPictureStyle().bigPicture(picture).setSummaryText(body));
        } else {
            builder.setStyle(new Notification.BigTextStyle().bigText(body));
        }
        JSONArray buttons = asked.optJSONArray("buttons");
        for (int i = 0; buttons != null && i < buttons.length(); i++) {
            builder.addAction(button(context, asked, buttons.optJSONObject(i)));
        }
        if (asked.optBoolean("dismissal")) {
            builder.setDeleteIntent(broadcast(context, asked, ScionNotificationReceiver.DISMISSED, "", false));
        }
        manager.notify(id, asked.optInt("number", NUMBER), builder.build());
    }

    @SuppressWarnings("deprecation")
    private static Notification.Action button(Context context, JSONObject asked, JSONObject button) {
        String name = button.optString("id");
        boolean typed = !button.isNull("reply");
        PendingIntent does = button.optBoolean("opens")
                ? tap(context, asked, name, typed)
                : broadcast(context, asked, ScionNotificationReceiver.BUTTON, name, typed);
        Notification.Action.Builder action = new Notification.Action.Builder(0, button.optString("title"), does);
        if (typed) {
            action.addRemoteInput(new RemoteInput.Builder(ScionLaunch.TYPED).setLabel(button.optString("reply")).build());
        }
        if (Build.VERSION.SDK_INT >= 31) {
            action.setAuthenticationRequired(button.optBoolean("unlock"));
        }
        return action.build();
    }

    /** Opens the app at the link of {@code asked}: a tap on it, or on one of its buttons. */
    private static PendingIntent tap(Context context, JSONObject asked, String button, boolean typed) {
        Intent launch = context.getPackageManager().getLaunchIntentForPackage(context.getPackageName());
        if (launch == null) {
            return null;
        }
        // Without the category it is not taken for the launcher's own icon, which only brings a running app to
        // the front.
        launch.removeCategory(Intent.CATEGORY_LAUNCHER);
        launch.setData(name(asked.optString("id"), "tap/" + button));
        fill(context, launch, asked, button);
        return PendingIntent.getActivity(context, 0, launch, flags(typed));
    }

    private static PendingIntent broadcast(
            Context context, JSONObject asked, String action, String button, boolean typed) {
        Intent intent = new Intent(context, ScionNotificationReceiver.class)
                .setAction(action)
                .setData(name(asked.optString("id"), button));
        fill(context, intent, asked, button);
        return PendingIntent.getBroadcast(context, 0, intent, flags(typed));
    }

    private static void fill(Context context, Intent intent, JSONObject asked, String button) {
        intent.putExtra(ScionLaunch.EXTRA_SECRET, secret(context));
        intent.putExtra(ScionLaunch.EXTRA_ID, asked.optString("id"));
        intent.putExtra(ScionLaunch.EXTRA_POSTED, System.currentTimeMillis());
        intent.putExtra(ScionLaunch.EXTRA_LINK, asked.optString("link"));
        intent.putExtra(ScionLaunch.EXTRA_BUTTON, button);
        JSONObject data = asked.optJSONObject("data");
        intent.putExtra(ScionLaunch.EXTRA_PAYLOAD, data == null ? "{}" : data.toString());
    }

    /** The system writes what was typed into the intent, which then has to be one that can be changed. */
    private static int flags(boolean typed) {
        int change = !typed ? PendingIntent.FLAG_IMMUTABLE : Build.VERSION.SDK_INT >= 31 ? PendingIntent.FLAG_MUTABLE : 0;
        return PendingIntent.FLAG_UPDATE_CURRENT | change;
    }

    /** The app's own picture for the status bar, which has one colour, if it has one. */
    private static int icon(Context context) {
        int own = context.getResources().getIdentifier("scion_notification", "drawable", context.getPackageName());
        return own != 0 ? own : android.R.drawable.ic_dialog_info;
    }

    private static NotificationManager manager(Context context) {
        return (NotificationManager) context.getSystemService(Context.NOTIFICATION_SERVICE);
    }

    // --- What tells the runner's own intents from another app's ---

    private static String secret;

    /** Made once for each install, and not in the backup. No other app can read what is in a pending intent. */
    static synchronized String secret(Context context) {
        if (secret == null) {
            File file = new File(context.getNoBackupFilesDir(), "scion_secret");
            String kept = file.isFile() ? text(file) : null;
            if (kept == null || kept.length() != 32) {
                byte[] made = new byte[16];
                new SecureRandom().nextBytes(made);
                StringBuilder hex = new StringBuilder();
                for (byte part : made) {
                    hex.append(String.format("%02x", part));
                }
                kept = hex.toString();
                // Not kept, it is good for this process, and what is shown now only opens the app later.
                write(file, kept);
            }
            secret = kept;
        }
        return secret;
    }

    static boolean isOurs(Context context, String said) {
        return MessageDigest.isEqual(
                said.getBytes(StandardCharsets.UTF_8), secret(context).getBytes(StandardCharsets.UTF_8));
    }

    // --- The file ---

    /** Not in the backup: what waits here says things about the user, and is for this phone. */
    private static File file(Context context) {
        return new File(context.getNoBackupFilesDir(), "scion_notifications.json");
    }

    private static JSONObject read(Context context) {
        start = startOf(context);
        File file = file(context);
        if (!file.isFile()) {
            return new JSONObject();
        }
        try {
            String text = text(file);
            return text == null ? new JSONObject() : new JSONObject(text);
        } catch (JSONException e) {
            Log.e(TAG, "the notifications that waited are lost: " + e);
        }
        return new JSONObject();
    }

    private static String text(File file) {
        try (DataInputStream in = new DataInputStream(new FileInputStream(file))) {
            byte[] text = new byte[(int) file.length()];
            in.readFully(text);
            return new String(text, StandardCharsets.UTF_8);
        } catch (IOException e) {
            Log.e(TAG, file.getName() + " cannot be read: " + e);
            return null;
        }
    }

    private static JSONObject waiting(JSONObject kept) {
        JSONObject waiting = kept.optJSONObject("waiting");
        if (waiting == null) {
            waiting = new JSONObject();
            try {
                kept.put("waiting", waiting);
            } catch (JSONException e) {
                Log.e(TAG, "notifications: " + e);
            }
        }
        return waiting;
    }

    private static boolean write(Context context, JSONObject kept) {
        try {
            kept.put("clock", clock()).put("start", start);
        } catch (JSONException e) {
            Log.e(TAG, "notifications: " + e);
        }
        return write(file(context), kept.toString());
    }

    /** Writes it whole or not at all: the process can end at any moment. */
    private static boolean write(File file, String text) {
        File fresh = new File(file.getPath() + ".new");
        try (FileOutputStream out = new FileOutputStream(fresh)) {
            out.write(text.getBytes(StandardCharsets.UTF_8));
            out.getFD().sync();
        } catch (IOException e) {
            Log.e(TAG, file.getName() + " is not kept: " + e);
            return false;
        }
        return fresh.renameTo(file);
    }
}
