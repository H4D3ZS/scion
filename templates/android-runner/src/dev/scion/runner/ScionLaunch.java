package dev.scion.runner;

import android.content.Intent;
import android.os.Bundle;
import org.json.JSONException;
import org.json.JSONObject;

/**
 * Why an intent opened the app, in the words of {@code scion_core::LaunchReason}.
 *
 * <p>The activity is exported, so any app on the phone can send any of this. It says where to go and
 * nothing else; the router decides whether the user may.
 */
final class ScionLaunch {
    static final int USER = 0;
    static final int LINK = 1;
    static final int NOTIFICATION = 2;
    static final int RESTORED = 3;

    /** The identifier of a notification that {@link ScionHost#scionNotify} posted, and when. */
    static final String EXTRA_ID = "scion.notification_id";
    static final String EXTRA_POSTED = "scion.notification_posted";
    /** Where a notification leads: a deep link, under the same key on iOS and in a server's payload. */
    static final String EXTRA_LINK = "link";
    /** The button of it that was tapped, and the data it was scheduled with as a JSON object. */
    static final String EXTRA_BUTTON = "scion.button";
    static final String EXTRA_PAYLOAD = "scion.payload";
    /** Where the system puts what was typed. */
    static final String TYPED = "scion.typed";
    /** Firebase puts its message, and this name for it, in the intent of a tap. */
    private static final String FIREBASE_ID = "google.message_id";

    static final ScionLaunch OPENED = new ScionLaunch(USER, "", "", "", "", "{}");
    /** The system built the activity again from its saved state. */
    static final ScionLaunch REBUILT = new ScionLaunch(RESTORED, "", "", "", "", "{}");

    final int kind;
    /** Names this one tap, so that it counts once; empty when it has no name. */
    final String claim;
    final String id;
    /** The button that was tapped, or empty for the notification itself. */
    final String button;
    final String link;
    final String payload;

    private ScionLaunch(int kind, String claim, String id, String button, String link, String payload) {
        this.kind = kind;
        this.claim = claim;
        this.id = id;
        this.button = button;
        this.link = link;
        this.payload = payload;
    }

    static ScionLaunch of(Intent intent) {
        // Reopened from the recents: the intent is the one of the first time, which was told then.
        if (intent == null || (intent.getFlags() & Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0) {
            return OPENED;
        }
        String uri = Intent.ACTION_VIEW.equals(intent.getAction()) && intent.getData() != null
                ? intent.getData().toString()
                : "";
        String id = "";
        String claim = "";
        String button = "";
        String link = "";
        String payload = "{}";
        try {
            Bundle extras = intent.getExtras();
            if (extras != null) {
                id = text(extras, EXTRA_ID);
                claim = id.isEmpty() ? text(extras, FIREBASE_ID) : id + "@" + extras.getLong(EXTRA_POSTED);
                id = id.isEmpty() ? claim : id;
                link = text(extras, EXTRA_LINK);
                button = text(extras, EXTRA_BUTTON);
                payload = json(extras);
            }
        } catch (RuntimeException e) {
            // Another app can put an object in here that this one has no class for.
            android.util.Log.w("Scion", "the extras of an intent could not be read: " + e);
        }
        if (link.isEmpty()) {
            link = uri;
        }
        if (!id.isEmpty()) {
            return new ScionLaunch(NOTIFICATION, claim, id, button, link, payload);
        }
        return link.isEmpty() ? OPENED : new ScionLaunch(LINK, "", "", "", link, "{}");
    }

    private static String text(Bundle extras, String key) {
        Object value = extras.get(key);
        return value instanceof String ? (String) value : "";
    }

    /** The data the notification was scheduled with, and the extras that JSON has a word for, without the runner's own. */
    private static String json(Bundle extras) {
        JSONObject object;
        try {
            String own = text(extras, EXTRA_PAYLOAD);
            object = own.isEmpty() ? new JSONObject() : new JSONObject(own);
        } catch (JSONException e) {
            object = new JSONObject();
        }
        for (String key : extras.keySet()) {
            Object value = extras.get(key);
            if (!key.startsWith("scion.")
                    && (value instanceof String || value instanceof Boolean || value instanceof Number)) {
                try {
                    object.put(key, value);
                } catch (JSONException e) {
                    // Not a number, or infinite: JSON has no word for it.
                    continue;
                }
            }
        }
        return object.toString();
    }
}
