package dev.scion.runner;

import android.content.ClipData;
import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.Context;
import android.content.Intent;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;
import android.webkit.MimeTypeMap;
import java.io.DataInputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileNotFoundException;
import java.io.FileOutputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.util.List;
import java.util.UUID;

/**
 * Gives a file of this app to the app that the user chose in the share sheet, and to no other: the provider is not exported,
 * and the intent carries the permission to read this one. What is given is named by a number that cannot be guessed, and
 * the path stays here, on disk, because the other app may read after this one has ended.
 */
public final class ScionFiles extends ContentProvider {
    /** A file that was shared can be read for so long. */
    private static final long KEPT_MS = 7 * 24 * 3600_000L;

    private static File folder(Context context) {
        return new File(context.getNoBackupFilesDir(), "scion_files");
    }

    /** The intent that gives {@code path}. */
    static Intent share(Context context, String path, String mime) throws IOException {
        File file = new File(path);
        if (!file.isFile() || !file.canRead()) {
            throw new FileNotFoundException(path + " is no file that can be read");
        }
        File folder = folder(context);
        if (!folder.isDirectory() && !folder.mkdirs()) {
            throw new IOException("no room for it");
        }
        File[] before = folder.listFiles();
        for (File old : before == null ? new File[0] : before) {
            if (System.currentTimeMillis() - old.lastModified() > KEPT_MS) {
                old.delete();
            }
        }
        String token = UUID.randomUUID().toString();
        try (FileOutputStream out = new FileOutputStream(new File(folder, token))) {
            out.write(file.getAbsolutePath().getBytes(StandardCharsets.UTF_8));
        }
        Uri uri = new Uri.Builder()
                .scheme("content")
                .authority(context.getPackageName() + ".scion.files")
                .appendPath(token)
                .appendPath(file.getName())
                .build();
        Intent send = new Intent(Intent.ACTION_SEND).setType(mime.isEmpty() ? "application/octet-stream" : mime);
        send.putExtra(Intent.EXTRA_STREAM, uri);
        // The permission goes with the clip, through the chooser, too.
        send.setClipData(ClipData.newRawUri(null, uri));
        return send.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
    }

    private File file(Uri uri) throws FileNotFoundException {
        List<String> parts = uri.getPathSegments();
        String token = parts.size() == 2 ? parts.get(0) : "";
        // A name that this class made, and no path.
        File kept = token.matches("[0-9a-f-]{36}") ? new File(folder(getContext()), token) : null;
        if (kept == null || !kept.isFile()) {
            throw new FileNotFoundException(uri + " was not shared, or a week ago");
        }
        try (DataInputStream in = new DataInputStream(new FileInputStream(kept))) {
            byte[] path = new byte[(int) kept.length()];
            in.readFully(path);
            return new File(new String(path, StandardCharsets.UTF_8));
        } catch (IOException e) {
            throw new FileNotFoundException(e.toString());
        }
    }

    @Override
    public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        if (!"r".equals(mode)) {
            throw new SecurityException("a shared file can only be read");
        }
        return ParcelFileDescriptor.open(file(uri), ParcelFileDescriptor.MODE_READ_ONLY);
    }

    @Override
    public Cursor query(Uri uri, String[] columns, String where, String[] args, String order) {
        String[] asked = columns == null ? new String[] {OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE} : columns;
        MatrixCursor rows = new MatrixCursor(asked);
        try {
            File file = file(uri);
            MatrixCursor.RowBuilder row = rows.newRow();
            for (String column : asked) {
                row.add(OpenableColumns.DISPLAY_NAME.equals(column) ? file.getName()
                        : OpenableColumns.SIZE.equals(column) ? (Object) file.length() : null);
            }
        } catch (FileNotFoundException e) {
            // No row says it.
        }
        return rows;
    }

    @Override
    public String getType(Uri uri) {
        String type = MimeTypeMap.getSingleton()
                .getMimeTypeFromExtension(MimeTypeMap.getFileExtensionFromUrl(uri.toString()));
        return type == null ? "application/octet-stream" : type;
    }

    @Override
    public boolean onCreate() {
        return true;
    }

    @Override
    public Uri insert(Uri uri, ContentValues values) {
        throw new UnsupportedOperationException();
    }

    @Override
    public int update(Uri uri, ContentValues values, String where, String[] args) {
        throw new UnsupportedOperationException();
    }

    @Override
    public int delete(Uri uri, String where, String[] args) {
        throw new UnsupportedOperationException();
    }
}
