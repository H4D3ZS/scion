package dev.scion.runner;

import android.app.Activity;
import android.content.ClipData;
import android.content.Intent;
import android.net.Uri;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;

/**
 * What the system's document or photo picker came to, as {@code picks.rs} reads it: a line for each thing
 * chosen, or nothing at all for a cancel. A line that begins with a tab says why something could not be had,
 * so that a failure is never taken for a cancel.
 */
final class ScionPicks {
    /** Writes the record of one thing that was chosen, at once and at its end. */
    interface Reader {
        void append(StringBuilder records, Uri uri) throws Exception;
    }

    private ScionPicks() {}

    static String records(int resultCode, Intent data, Reader reader) {
        if (resultCode == Activity.RESULT_CANCELED) {
            return "";
        }
        StringBuilder records = new StringBuilder();
        if (resultCode != Activity.RESULT_OK) {
            lost(records, "the picker ended with result " + resultCode);
            return records.toString();
        }
        ClipData clip = data == null ? null : data.getClipData();
        if (clip != null) {
            for (int i = 0; i < clip.getItemCount(); i++) {
                append(records, clip.getItemAt(i).getUri(), reader);
            }
        } else if (data != null && data.getData() != null) {
            append(records, data.getData(), reader);
        }
        if (records.length() == 0) {
            lost(records, "the picker answered and named nothing");
        }
        return records.toString();
    }

    /**
     * Copies what was chosen to {@code dest} and returns its length. If it cannot be read or kept to its end,
     * that is thrown, and nothing stays behind.
     */
    static long copy(InputStream from, File dest) throws IOException {
        if (from == null) {
            throw new IOException("the app that has it gave no file");
        }
        long copied = 0;
        boolean whole = false;
        try {
            try (InputStream in = from; OutputStream out = new FileOutputStream(dest)) {
                byte[] buf = new byte[8192];
                int n;
                while ((n = in.read(buf)) > 0) {
                    out.write(buf, 0, n);
                    copied += n;
                }
            }
            whole = true;
        } finally {
            if (!whole) {
                dest.delete();
            }
        }
        return copied;
    }

    private static void append(StringBuilder records, Uri uri, Reader reader) {
        if (uri == null) {
            lost(records, "an item came without an address");
            return;
        }
        int before = records.length();
        try {
            reader.append(records, uri);
        } catch (Exception e) {
            // The file is another app's, which may refuse it, or be gone.
            records.setLength(before);
            lost(records, e.toString());
        }
    }

    private static void lost(StringBuilder records, String why) {
        records.append('\t').append(why.replaceAll("[\\t\\r\\n]", " ")).append('\n');
    }
}
