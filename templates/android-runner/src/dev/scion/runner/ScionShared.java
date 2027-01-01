package dev.scion.runner;

import android.content.ComponentName;
import android.content.ContentResolver;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.database.Cursor;
import android.net.Uri;
import android.os.Bundle;
import android.provider.OpenableColumns;
import android.util.Log;
import java.io.File;
import java.io.FileOutputStream;
import java.io.FilterInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import java.util.UUID;
import java.util.concurrent.atomic.AtomicInteger;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/**
 * What another app gives to this one in the share sheet, for {@code scion_platform::sdk::app_group::received}: a folder for
 * each time, with a text, an address and files, as the share extension of iOS leaves them.
 *
 * <p>Only an app that takes something ({@code [android] share} in {@code scion.toml}) is in the sheet. The activity is
 * exported, so anything can be in the intent: files are taken from other apps and never from this one, whose own files the
 * sender could otherwise have it read.
 */
final class ScionShared {
    private static final int MOST = 100;
    /**
     * For everything that the app has not taken away yet, and never more than half of the room there is: the sender decides when
     * its end comes, and how often it shares.
     */
    static long mostBytes = 2L << 30;
    static final int MOST_KEPT = 50;
    /** How many wait while one is copied. */
    private static final int MOST_AT_ONCE = 8;
    private static final AtomicInteger AT_ONCE = new AtomicInteger();

    private ScionShared() {}

    /** Tells {@code app_group::on_received} that there is something new. */
    private static native void nativeReceived();

    static File folder(Context context) {
        return new File(context.getNoBackupFilesDir(), "scion_shared");
    }

    /** Takes what {@code intent} brings, on a thread of its own. {@code false} when it brings nothing. */
    static boolean receive(Context context, Intent intent) {
        String action = intent == null ? null : intent.getAction();
        boolean isShare = Intent.ACTION_SEND.equals(action) || Intent.ACTION_SEND_MULTIPLE.equals(action);
        if (!isShare || (intent.getFlags() & Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0 || !takes(context)) {
            return false;
        }
        String text = "";
        List<Uri> files = new ArrayList<>();
        try {
            Bundle extras = intent.getExtras();
            Object said = extras == null ? null : extras.get(Intent.EXTRA_TEXT);
            text = said instanceof CharSequence ? said.toString() : "";
            Object streams = extras == null ? null : extras.get(Intent.EXTRA_STREAM);
            for (Object stream : streams instanceof List ? (List<?>) streams : java.util.Collections.singletonList(streams)) {
                if (stream instanceof Uri && files.size() < MOST && isForeign(context, (Uri) stream)) {
                    files.add((Uri) stream);
                }
            }
        } catch (RuntimeException e) {
            Log.w("Scion", "the extras of a share could not be read: " + e);
        }
        if (text.isEmpty() && files.isEmpty()) {
            return false;
        }
        String shared = text;
        // The permission to read them goes with the activity, so it is the one that reads.
        if (AT_ONCE.incrementAndGet() > MOST_AT_ONCE) {
            AT_ONCE.decrementAndGet();
            Log.e("Scion", "what was shared is lost: another app shares without end");
            return false;
        }
        ScionStart.apart("scion-share", () -> {
            try {
                keep(context, shared, files);
                nativeReceived();
            } catch (IOException | JSONException | RuntimeException | LinkageError e) {
                Log.e("Scion", "what was shared is lost: " + e);
            } finally {
                AT_ONCE.decrementAndGet();
            }
        });
        return true;
    }

    private static boolean takes(Context context) {
        try {
            Bundle data = context.getPackageManager()
                    .getActivityInfo(new ComponentName(context, ScionActivity.class), PackageManager.GET_META_DATA)
                    .metaData;
            return data != null && data.getBoolean("scion.share");
        } catch (PackageManager.NameNotFoundException e) {
            return false;
        }
    }

    /** Whether another app has it. {@code file:} is a path that this app could read and the sender not. */
    static boolean isForeign(Context context, Uri uri) {
        String authority = uri.getAuthority();
        if (!ContentResolver.SCHEME_CONTENT.equals(uri.getScheme()) || authority == null) {
            return false;
        }
        // `10@com.example.files` is that of another user of the phone.
        String whose = authority.substring(authority.lastIndexOf('@') + 1);
        String own = context.getPackageName();
        return !whose.equals(own) && !whose.startsWith(own + ".");
    }

    /** One after the other: each sees what the last one has left of the room. */
    private static synchronized void keep(Context context, String text, List<Uri> files) throws IOException, JSONException {
        String name = UUID.randomUUID().toString();
        File inbox = new File(folder(context), "received");
        File[] there = inbox.listFiles();
        if (there != null && there.length >= MOST_KEPT) {
            throw new IOException(there.length + " things wait for the app, which has taken none away");
        }
        long kept = 0;
        for (File item : there == null ? new File[0] : there) {
            File[] parts = item.listFiles();
            for (File part : parts == null ? new File[0] : parts) {
                kept += part.length();
            }
        }
        // Under another name until it is whole: the app may look at any moment.
        File fresh = new File(inbox, "." + name);
        if (!fresh.mkdirs()) {
            throw new IOException("no room for it");
        }
        boolean whole = false;
        try {
            JSONArray names = new JSONArray();
            long[] room = {Math.min(mostBytes - kept, fresh.getUsableSpace() / 2)};
            for (int i = 0; i < files.size(); i++) {
                String copy = i + "-" + nameOf(context, files.get(i));
                InputStream from = context.getContentResolver().openInputStream(files.get(i));
                ScionPicks.copy(from == null ? null : within(room, from), new File(fresh, copy));
                names.put(copy);
            }
            boolean isAddress = text.trim().matches("https?://\\S+");
            JSONObject item = new JSONObject().put("files", names);
            if (!text.isEmpty()) {
                item.put(isAddress ? "url" : "text", isAddress ? text.trim() : text);
            }
            try (FileOutputStream out = new FileOutputStream(new File(fresh, "item.json"))) {
                out.write(item.toString().getBytes(StandardCharsets.UTF_8));
                out.getFD().sync();
            }
            whole = fresh.renameTo(new File(inbox, name));
            if (!whole) {
                throw new IOException("no room for it");
            }
        } finally {
            if (!whole) {
                delete(fresh);
            }
        }
    }

    private static InputStream within(long[] room, InputStream from) {
        return new FilterInputStream(from) {
            @Override
            public int read(byte[] buffer, int at, int length) throws IOException {
                int read = super.read(buffer, at, length);
                room[0] -= Math.max(0, read);
                if (room[0] < 0) {
                    throw new IOException("more than there is room for");
                }
                return read;
            }
        };
    }

    /** What the other app calls it, as a name and never as a path. */
    private static String nameOf(Context context, Uri uri) {
        String name = null;
        try (Cursor found = context.getContentResolver().query(uri, new String[] {OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (found != null && found.moveToFirst()) {
                name = found.getString(0);
            }
        } catch (RuntimeException e) {
            // It has to give the file, and no name.
            Log.w("Scion", "a shared file has no name: " + e);
        }
        String safe = name == null ? "" : name.replaceAll("[/\\\\\\p{Cntrl}]", "_");
        return safe.isEmpty() ? "file" : safe.substring(Math.max(0, safe.length() - 100));
    }

    private static void delete(File folder) {
        File[] inside = folder.listFiles();
        for (File file : inside == null ? new File[0] : inside) {
            file.delete();
        }
        folder.delete();
    }
}
