package dev.scion.runner;

import android.app.RemoteInput;
import android.content.Context;
import android.content.Intent;
import android.os.Bundle;
import org.json.JSONException;
import org.json.JSONObject;

/**
 * Why an intent opened the app, in the words of {@code scion_core::LaunchReason}.
 *
 * <p>The activity is exported, so any app on the phone can send any of this. What the runner itself put into an intent has
 * a secret of this install with it ({@link ScionNotifications#secret}). Without it nothing is believed but where to go, and
 * the router decides whether the user may: no button was tapped, and no notification.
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
    /** The person that a server's push is for: {@code scion_platform::sdk::push::WHOM_KEY}. */
    static final String EXTRA_WHOM = "scion_for";
    /** The button of it that was tapped, and the data it was scheduled with as a JSON object. */
    static final String EXTRA_BUTTON = "scion.button";
    static final String EXTRA_PAYLOAD = "scion.payload";
    /** Where the system puts what was typed. */
    static final String TYPED = "scion.typed";
    /** Says that this install made the intent. */
    static final String EXTRA_SECRET = "scion.secret";

    static final ScionLaunch OPENED = new ScionLaunch(USER, "", "", "", null, "", "{}");
    /** The system built the activity again from its saved state. */
    static final ScionLaunch REBUILT = new ScionLaunch(RESTORED, "", "", "", null, "", "{}");

    final int kind;
    /** Names this one tap, so that it counts once; empty when it has no name. */
    final String claim;
    final String id;
    /** The button that was tapped, or empty for the notification itself. */
    final String button;
    /** What was typed into the button, or {@code null}. */
    final String text;
    final String link;
    final String payload;

    private ScionLaunch(int kind, String claim, String id, String button, String text, String link, String payload) {
        this.kind = kind;
        this.claim = claim;
        this.id = id;
        this.button = button;
        this.text = text;
        this.link = link;
        this.payload = payload;
    }

    static ScionLaunch of(Context context, Intent intent) {
        // Reopened from the recents: the intent is the one of the first time, which was told then.
        if (intent == null || (intent.getFlags() & Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0) {
            return OPENED;
        }
        String uri = Intent.ACTION_VIEW.equals(intent.getAction()) && intent.getData() != null
                ? intent.getData().toString()
                : "";
        String link = "";
        String payload = "{}";
        try {
            Bundle extras = intent.getExtras();
            if (extras != null) {
                link = text(extras, EXTRA_LINK);
                String id = text(extras, EXTRA_ID);
                if (!id.isEmpty() && ScionNotifications.isOurs(context, text(extras, EXTRA_SECRET))) {
                    String button = text(extras, EXTRA_BUTTON);
                    return new ScionLaunch(NOTIFICATION, id + "@" + extras.getLong(EXTRA_POSTED) + "/" + button, id, button,
                            typed(intent), link, payload(extras));
                }
                // Whom a push of Firebase's is for. A stranger can only have the link dropped with it.
                Object whom = extras.get(EXTRA_WHOM);
                payload = whom == null ? payload : new JSONObject().put(EXTRA_WHOM, String.valueOf(whom)).toString();
            }
        } catch (JSONException | RuntimeException e) {
            // Another app can put an object in here that this one has no class for.
            android.util.Log.w("Scion", "the extras of an intent could not be read: " + e);
        }
        // Firebase's own code makes the intent of a tap on what it showed, and any other app could make the same one.
        link = link.isEmpty() ? uri : link;
        return link.isEmpty() ? OPENED : new ScionLaunch(LINK, "", "", "", null, link, payload);
    }

    /** What the user typed into the button that made {@code intent}, or {@code null}. */
    static String typed(Intent intent) {
        Bundle typed = RemoteInput.getResultsFromIntent(intent);
        CharSequence text = typed == null ? null : typed.getCharSequence(TYPED);
        return text == null ? null : text.toString();
    }

    private static String payload(Bundle extras) {
        String own = text(extras, EXTRA_PAYLOAD);
        return own.isEmpty() ? "{}" : own;
    }

    private static String text(Bundle extras, String key) {
        Object value = extras.get(key);
        return value instanceof String ? (String) value : "";
    }
}
