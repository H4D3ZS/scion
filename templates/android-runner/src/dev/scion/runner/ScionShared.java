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
    /** How many are copied at once. */
    private static final int MOST_AT_ONCE = 8;
    /** And how many threads may be held up by apps that give nothing and do not let go either. */
    private static final int MOST_THREADS = 32;
    /**
     * Who brings less than {@link #PACE} in this time loses place and room to another that needs them. One byte now and then is
     * no progress: an app could hold both with it for ever.
     */
    static long patienceMs = 60_000;
    private static final int PACE = 64 * 1024;

    /** One that is on its way into the inbox. All of it belongs to the lock of this class. */
    private static final class Coming {
        /** Of its folder, and with a dot before it until it is whole: the app may look at any moment. */
        final String name = UUID.randomUUID().toString();
        long bytes;
        /** When it last had brought as much as it has to, and what it has brought since. */
        long moved = System.nanoTime();
        long since;
        boolean isGivenUp;
        InputStream from;
        File fresh;

        boolean isSilent() {
            return System.nanoTime() - moved >= patienceMs * 1_000_000L;
        }
    }

    /** Each has a thread, also one that was given up: the other app may still hold it. */
    private static final List<Coming> COMING = new ArrayList<>();
    /** What the whole ones have, and what all of it together may have, as it was last measured. */
    private static long whole;
    private static long most;

    private ScionShared() {}

    static synchronized int onTheirWay() {
        return COMING.size();
    }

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
        Coming coming = place();
        if (coming == null) {
            Log.e("Scion", "what was shared is lost: another app shares without end");
            return false;
        }
        ScionStart.apart("scion-share", () -> {
            try {
                keep(context, coming, shared, files);
                nativeReceived();
            } catch (IOException | JSONException | RuntimeException | LinkageError e) {
                Log.e("Scion", "what was shared is lost: " + e);
            } finally {
                gone(coming);
            }
        });
        return true;
    }

    /** A place for one more, or {@code null}. */
    private static synchronized Coming place() {
        int open = 0;
        for (Coming one : COMING) {
            open += one.isGivenUp ? 0 : 1;
        }
        if (COMING.size() >= MOST_THREADS) {
            return null;
        }
        if (open >= MOST_AT_ONCE) {
            Coming silent = slowest(null);
            if (silent == null || !silent.isSilent()) {
                return null;
            }
            giveUp(silent);
        }
        Coming coming = new Coming();
        COMING.add(coming);
        return coming;
    }

    /** The one beside {@code other} that has brought nothing for the longest time. */
    private static Coming slowest(Coming other) {
        Coming slowest = null;
        for (Coming one : COMING) {
            if (one != other && !one.isGivenUp && (slowest == null || one.moved < slowest.moved)) {
                slowest = one;
            }
        }
        return slowest;
    }

    /** Its place and its room are free at once. Its thread ends when the other app lets go of it. */
    private static void giveUp(Coming silent) {
        silent.isGivenUp = true;
        makeRoom(silent);
        Log.e("Scion", "what was shared is lost: the other app gives nothing");
        InputStream from = silent.from;
        if (from != null) {
            // Ends the read that it waits in, and may wait itself.
            ScionStart.apart("scion-share-stop", () -> close(from));
        }
    }

    /** What it has brought goes in the same moment in which it is no longer counted, or the phone would have less room than is said. */
    private static void makeRoom(Coming one) {
        File[] parts = one.fresh == null ? null : one.fresh.listFiles();
        for (File part : parts == null ? new File[0] : parts) {
            // Its thread may have it open until the other app lets go, and a deleted file keeps its room as long as that.
            try {
                new FileOutputStream(part).close();
            } catch (IOException e) {
                Log.w("Scion", "a share keeps its room: " + e);
            }
        }
        if (one.fresh != null) {
            delete(one.fresh);
        }
        one.bytes = 0;
    }

    private static void close(InputStream from) {
        try {
            from.close();
        } catch (IOException e) {
            Log.w("Scion", "a share: " + e);
        }
    }

    private static synchronized void gone(Coming coming) {
        COMING.remove(coming);
    }

    /** Counts what is there, and takes away what a process left that ended in the middle. */
    private static int measure(File inbox) {
        int items = 0;
        whole = 0;
        File[] there = inbox.listFiles();
        for (File item : there == null ? new File[0] : there) {
            if (item.getName().startsWith(".")) {
                if (!isComing(item.getName().substring(1))) {
                    delete(item);
                }
                continue;
            }
            items++;
            File[] parts = item.listFiles();
            for (File part : parts == null ? new File[0] : parts) {
                whole += part.length();
            }
        }
        most = Math.min(mostBytes, whole + coming() + inbox.getUsableSpace() / 2);
        return items;
    }

    private static synchronized void begins(File inbox, Coming coming) throws IOException {
        if (!inbox.isDirectory() && !inbox.mkdirs()) {
            throw new IOException("no room for it");
        }
        mayBeOneMore(measure(inbox));
        coming.fresh = new File(inbox, "." + coming.name);
        if (!coming.fresh.mkdir()) {
            throw new IOException("no room for it");
        }
    }

    private static void mayBeOneMore(int items) throws IOException {
        if (items >= MOST_KEPT) {
            throw new IOException(items + " things wait for the app, which has taken none away");
        }
    }

    private static boolean isComing(String name) {
        for (Coming one : COMING) {
            if (one.name.equals(name)) {
                return true;
            }
        }
        return false;
    }

    private static long coming() {
        long bytes = 0;
        for (Coming one : COMING) {
            bytes += one.bytes;
        }
        return bytes;
    }

    /** Opening took time, and the place may be gone: then nobody else would close it. */
    private static synchronized void opened(Coming coming, InputStream from) throws IOException {
        if (coming.isGivenUp) {
            if (from != null) {
                ScionStart.apart("scion-share-stop", () -> close(from));
            }
            throw new IOException("it came too late");
        }
        coming.from = from;
    }

    /** {@code bytes} came, and are counted if there is room. One that is silent has to make some; if that is not enough, this one ends. */
    private static synchronized void came(File inbox, Coming coming, int bytes) throws IOException {
        coming.since += bytes;
        if (coming.since >= PACE) {
            coming.since = 0;
            coming.moved = System.nanoTime();
        }
        if (!coming.isGivenUp && whole + coming() + bytes > most) {
            measure(inbox);
            for (Coming other; whole + coming() + bytes > most && (other = slowest(coming)) != null && other.isSilent(); ) {
                giveUp(other);
            }
            if (whole + coming() + bytes > most) {
                // At once, and not when its thread ends: another may need it in the same moment.
                makeRoom(coming);
                throw new IOException("more than there is room for");
            }
        }
        if (coming.isGivenUp) {
            throw new IOException("it came too late");
        }
        coming.bytes += bytes;
    }

    /** The app can see it from here on. The number again: others became whole since it began. */
    private static synchronized void isWhole(File inbox, Coming coming) throws IOException {
        if (coming.isGivenUp) {
            throw new IOException("it came too late");
        }
        mayBeOneMore(measure(inbox));
        if (!coming.fresh.renameTo(new File(inbox, coming.name))) {
            throw new IOException("no room for it");
        }
        whole += coming.bytes;
        coming.bytes = 0;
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

    /** Copies it. The other app decides how long that takes, so nobody waits for it: the lock is only held to count. */
    private static void keep(Context context, Coming coming, String text, List<Uri> files) throws IOException, JSONException {
        File inbox = new File(folder(context), "received");
        begins(inbox, coming);
        File fresh = coming.fresh;
        boolean isWhole = false;
        try {
            JSONArray names = new JSONArray();
            for (int i = 0; i < files.size(); i++) {
                String copy = i + "-" + nameOf(context, files.get(i));
                InputStream from = context.getContentResolver().openInputStream(files.get(i));
                opened(coming, from);
                ScionPicks.copy(from == null ? null : counted(inbox, coming, from), new File(fresh, copy));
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
            isWhole(inbox, coming);
            isWhole = true;
        } finally {
            if (!isWhole) {
                delete(fresh);
            }
        }
    }

    private static InputStream counted(File inbox, Coming coming, InputStream from) {
        return new FilterInputStream(from) {
            @Override
            public int read(byte[] buffer, int at, int length) throws IOException {
                int read = super.read(buffer, at, length);
                came(inbox, coming, Math.max(0, read));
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
