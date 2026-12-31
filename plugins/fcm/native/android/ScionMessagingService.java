// What Google's library tells an app. The system may have started the process for it, with no activity.

package dev.scion.plugin.fcm;

import com.google.firebase.messaging.FirebaseMessagingService;
import com.google.firebase.messaging.RemoteMessage;
import dev.scion.runner.ScionNotificationReceiver;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import org.json.JSONException;
import org.json.JSONObject;

public final class ScionMessagingService extends FirebaseMessagingService {
    /**
     * The library holds the phone awake while one of its methods runs, for 20 seconds at most, and lets go of it when it
     * returns. A handler of the app is told after 17 that its time is up.
     */
    private static final long PATIENCE_SECS = 20;

    @Override
    public void onMessageReceived(RemoteMessage message) {
        RemoteMessage.Notification shown = message.getNotification();
        JSONObject said = null;
        if (shown != null && (has(shown.getTitle()) || has(shown.getBody()))) {
            // Google's own code shows it while the app is closed. What it goes by has to be the same here.
            said = new JSONObject();
            try {
                said.put("title", shown.getTitle());
                said.put("body", shown.getBody());
                said.put("channel", shown.getChannelId());
                said.put("tag", shown.getTag());
                said.put("id", message.getMessageId());
            } catch (JSONException e) {
                throw new IllegalStateException(e);
            }
        }
        toTheApp(new JSONObject(message.getData()).toString(), said);
    }

    /** Google held messages back until there were too many, and dropped them. The app has to fetch what it missed. */
    @Override
    public void onDeletedMessages() {
        toTheApp("{\"scion_messages_lost\":true}", null);
    }

    private static boolean has(String text) {
        return text != null && !text.isEmpty();
    }

    private void toTheApp(String payload, JSONObject shown) {
        CountDownLatch done = new CountDownLatch(1);
        ScionNotificationReceiver.message(this, payload, shown, done::countDown);
        try {
            // This is a thread of the library's own.
            done.await(PATIENCE_SECS, TimeUnit.SECONDS);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        }
    }

    /** Also without being asked: after a restore, and when Google gives the installation another id. */
    @Override
    public void onRegistered(String installation) {
        ScionNotificationReceiver.token(this, installation, null);
    }
}
