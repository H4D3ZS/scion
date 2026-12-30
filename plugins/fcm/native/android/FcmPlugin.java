// Firebase Cloud Messaging for Scion, over version 26.0.3 of the library. It only asks Google; what Google says comes to
// ScionMessagingService, which hands it to the runner.
//
// The lines given to `method` are the table of the Rust half (`plugins/fcm/src/lib.rs`), which is compared with this
// one when the app starts. Do not change a line here alone.

package dev.scion.plugin.fcm;

import com.google.android.gms.tasks.Task;
import com.google.firebase.messaging.FirebaseMessaging;
import dev.scion.runner.ScionPlugin;
import org.json.JSONObject;

public final class FcmPlugin extends ScionPlugin {
    /** Finds Firebase. A test finds another one. */
    public interface Firebase {
        FirebaseMessaging find();
    }

    private final Firebase firebase;

    public FcmPlugin() {
        this(FirebaseMessaging::getInstance);
    }

    public FcmPlugin(Firebase firebase) {
        super("fcm");
        this.firebase = firebase;
        method("register call -> nothing", call -> with(call, FirebaseMessaging::register));
        method("unregister call -> nothing", call -> with(call, FirebaseMessaging::unregister));
        method("topic call name:text on:bool -> nothing", call -> {
            JSONObject args = new JSONObject(call.args);
            String name = args.getString("name");
            boolean on = args.getBoolean("on");
            with(call, messaging -> on ? messaging.subscribeToTopic(name) : messaging.unsubscribeFromTopic(name));
        });
    }

    private interface Ask {
        Task<Void> of(FirebaseMessaging messaging);
    }

    private void with(Call call, Ask ask) {
        FirebaseMessaging messaging;
        try {
            messaging = firebase.find();
        } catch (IllegalStateException e) {
            // Firebase starts itself from the app's resources, and there are none.
            call.blocked("no_project", "the app has no Firebase project: [android] google_services in scion.toml names its file");
            return;
        }
        ask.of(messaging).addOnCompleteListener(done -> {
            Exception why = done.getException();
            if (done.isSuccessful()) {
                call.pass();
            } else if (why != null && String.valueOf(why.getMessage()).contains("SERVICE_NOT_AVAILABLE")) {
                call.fail("offline", "Google's services did not answer; try again with growing waits");
            } else {
                call.fail("firebase", String.valueOf(why));
            }
        });
    }
}
