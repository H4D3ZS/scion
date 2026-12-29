package dev.scion.runner;

import android.app.Activity;
import android.content.ClipData;
import android.content.Intent;
import android.net.Uri;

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
