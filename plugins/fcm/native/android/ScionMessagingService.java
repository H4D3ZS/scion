// What Google's library tells an app. The system may have started the process for it, with no activity.

package dev.scion.plugin.fcm;

import com.google.firebase.messaging.FirebaseMessagingService;
import com.google.firebase.messaging.RemoteMessage;
import dev.scion.runner.ScionNotificationReceiver;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import org.json.JSONObject;

public final class ScionMessagingService extends FirebaseMessagingService {
    /** The library holds the phone awake while {@link #onMessageReceived} runs, and lets go of it when it returns. */
    private static final long PATIENCE_SECS = 20;

    @Override
    public void onMessageReceived(RemoteMessage message) {
        RemoteMessage.Notification shown = message.getNotification();
        CountDownLatch done = new CountDownLatch(1);
        ScionNotificationReceiver.message(
                this,
                new JSONObject(message.getData()).toString(),
                shown == null || shown.getTitle() == null ? "" : shown.getTitle(),
                shown == null || shown.getBody() == null ? "" : shown.getBody(),
                done::countDown);
        try {
            // This is a thread of the library's own.
            done.await(PATIENCE_SECS, TimeUnit.SECONDS);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        }
    }

    /** Google held messages back until there were too many, and dropped them. The app has to fetch what it missed. */
    @Override
    public void onDeletedMessages() {
        ScionNotificationReceiver.message(this, "{\"scion_messages_lost\":true}", "", "", () -> {});
    }

    /** Also without being asked: after a restore, and when Google gives the installation another id. */
    @Override
    public void onRegistered(String installation) {
        ScionNotificationReceiver.token(this, installation, null);
    }
}
