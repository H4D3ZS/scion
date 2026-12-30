// Android half of the `rating-prompt` plugin. `scion plugin add rating-prompt` writes it, and every Scion build of the app compiles it.
//
// Google Play decides whether it shows the question, and tells nobody. So `request_review` passes when Play was asked,
// and says nothing of a rating. It takes an app that was installed from Play.
//
// Do not change a line of the table here alone: the Rust half has the same one, from the plugin catalog.

package dev.scion.plugin.rating_prompt;

import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.net.Uri;
import com.google.android.play.core.review.ReviewManager;
import com.google.android.play.core.review.ReviewManagerFactory;
import dev.scion.runner.ScionPlugin;
import org.json.JSONObject;

public final class RatingPromptPlugin extends ScionPlugin {
    public RatingPromptPlugin() {
        super("rating-prompt");
        method("request_review call -> nothing", call -> {
            Activity activity = activity();
            if (activity == null) {
                call.blocked("no_activity", "there is no window to ask over");
                return;
            }
            ReviewManager reviews = ReviewManagerFactory.create(activity);
            reviews.requestReviewFlow().addOnCompleteListener(asked -> {
                if (!asked.isSuccessful()) {
                    call.blocked("no_play", String.valueOf(asked.getException()));
                    return;
                }
                reviews.launchReviewFlow(activity, asked.getResult()).addOnCompleteListener(shown -> call.pass());
            });
        });
        method("open_store_page call app_id:text -> nothing", call -> {
            String id = new JSONObject(call.args).getString("app_id");
            Activity activity = activity();
            if (!id.matches("[A-Za-z][A-Za-z0-9_]*(\\.[A-Za-z][A-Za-z0-9_]*)+")) {
                call.fail("app_id", "the package name of the app is needed, and " + id + " is none");
            } else if (activity == null) {
                call.blocked("no_activity", "there is no window to leave from");
            } else {
                try {
                    activity.startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse("market://details?id=" + id)));
                    call.pass();
                } catch (ActivityNotFoundException e) {
                    call.blocked("no_store", "nothing here opens Google Play");
                }
            }
        });
    }
}
