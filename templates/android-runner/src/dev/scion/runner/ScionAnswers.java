package dev.scion.runner;

import android.content.Context;
import android.util.Log;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.util.UUID;
import org.json.JSONException;
import org.json.JSONObject;

/**
 * What the user did with a notification, on disk before anything of the app runs. Rust takes a file away when the app's
 * handler has returned ({@code scion_platform::sdk::push}, {@code kept.rs}, which reads and writes the same files), so
 * that an answer is not lost with the process.
 */
final class ScionAnswers {
    static final String OPEN = "open";
    static final String DISMISS = "dismiss";
    static final String BUTTON = "button";

    private ScionAnswers() {}

    /** Not in the backup: another phone must not give the answer a second time. */
    static File folder(Context context) {
        return new File(context.getNoBackupFilesDir(), "scion_answers");
    }

    /** Whether one waits for the app. */
    static boolean wait(Context context) {
        String[] names = folder(context).list((folder, name) -> name.endsWith(".json"));
        return names != null && names.length > 0;
    }

    /** Writes it down and returns its name. {@code text} is {@code null} unless something was typed. */
    static String keep(Context context, String what, String id, String button, String text, String link, String payload) {
        String key = UUID.randomUUID().toString();
        File folder = folder(context);
        File fresh = new File(folder, key + ".new");
        try {
            JSONObject answer = new JSONObject()
                    .put("what", what)
                    .put("id", id)
                    .put("button", button)
                    .put("text", text == null ? JSONObject.NULL : text)
                    .put("link", link)
                    .put("payload", payload)
                    .put("came", System.currentTimeMillis())
                    .put("given", 0);
            if (!folder.isDirectory() && !folder.mkdirs()) {
                throw new IOException("no folder " + folder);
            }
            try (FileOutputStream out = new FileOutputStream(fresh)) {
                out.write(answer.toString().getBytes(StandardCharsets.UTF_8));
                out.getFD().sync();
            }
            if (!fresh.renameTo(new File(folder, key + ".json"))) {
                throw new IOException("no room for " + key);
            }
        } catch (IOException | JSONException e) {
            // The app still hears of it, and only a process that ends first would lose it.
            Log.e("Scion", "an answer to a notification is not on disk: " + e);
        }
        return key;
    }
}
