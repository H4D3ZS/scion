// Android half of the `image-editor` plugin. `scion plugin add image-editor` writes it, and every Scion build of the app compiles it.
//
// Each call reads a picture and writes a new one into the app's cache directory, the way it is seen: a photo that a
// camera marked as turned is turned first. Sizes and places are in pixels, from the upper left corner. A picture with
// transparent parts becomes a PNG, another a JPEG.
//
// Do not change a line of the table here alone: the Rust half has the same one, from the plugin catalog.

package dev.scion.plugin.image_editor;

import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Canvas;
import android.graphics.ColorMatrix;
import android.graphics.ColorMatrixColorFilter;
import android.graphics.Matrix;
import android.graphics.Paint;
import android.media.ExifInterface;
import android.net.Uri;
import dev.scion.runner.ScionPlugin;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.util.UUID;
import org.json.JSONException;
import org.json.JSONObject;

public final class ImageEditorPlugin extends ScionPlugin {
    public ImageEditorPlugin() {
        super("image-editor");
        method("crop call path:text x:int y:int width:int height:int -> path:text width:int height:int", call -> {
            JSONObject args = new JSONObject(call.args);
            Bitmap picture = open(call, args);
            if (picture == null) {
                return;
            }
            int x = args.getInt("x");
            int y = args.getInt("y");
            int width = args.getInt("width");
            int height = args.getInt("height");
            if (x < 0 || y < 0 || width <= 0 || height <= 0 || x > picture.getWidth() - width || y > picture.getHeight() - height) {
                call.fail("outside", "the picture has " + picture.getWidth() + " x " + picture.getHeight() + " pixels, and the part is not in it");
                return;
            }
            save(call, Bitmap.createBitmap(picture, x, y, width, height));
        });
        method("resize call path:text width:int height:int -> path:text width:int height:int", call -> {
            JSONObject args = new JSONObject(call.args);
            Bitmap picture = open(call, args);
            if (picture == null) {
                return;
            }
            int width = args.getInt("width");
            int height = args.getInt("height");
            if (width <= 0 || height <= 0 || (long) width * height > 100_000_000L) {
                call.fail("size", "a picture has between 1 and 100 million pixels");
                return;
            }
            save(call, Bitmap.createScaledBitmap(picture, width, height, true));
        });
        method("rotate call path:text quarter_turns:int -> path:text width:int height:int", call -> {
            JSONObject args = new JSONObject(call.args);
            Bitmap picture = open(call, args);
            if (picture != null) {
                save(call, turned(picture, 90 * Math.floorMod(args.getInt("quarter_turns"), 4), false));
            }
        });
        method("apply_filter call path:text filter:text amount:float -> path:text width:int height:int", this::filter);
    }

    /** The picture of a call as it is seen, or null after the end of the call. */
    private static Bitmap open(Call call, JSONObject args) throws JSONException, IOException {
        String path = args.getString("path");
        String file = path.startsWith("file:") ? String.valueOf(Uri.parse(path).getPath()) : path;
        Bitmap picture = BitmapFactory.decodeFile(file);
        if (picture == null) {
            call.fail("no_picture", "there is no picture at " + path);
            return null;
        }
        switch (new ExifInterface(file).getAttributeInt(ExifInterface.TAG_ORIENTATION, ExifInterface.ORIENTATION_NORMAL)) {
            case ExifInterface.ORIENTATION_FLIP_HORIZONTAL:
                return turned(picture, 0, true);
            case ExifInterface.ORIENTATION_ROTATE_180:
                return turned(picture, 180, false);
            case ExifInterface.ORIENTATION_FLIP_VERTICAL:
                return turned(picture, 180, true);
            case ExifInterface.ORIENTATION_TRANSPOSE:
                return turned(picture, 90, true);
            case ExifInterface.ORIENTATION_ROTATE_90:
                return turned(picture, 90, false);
            case ExifInterface.ORIENTATION_TRANSVERSE:
                return turned(picture, 270, true);
            case ExifInterface.ORIENTATION_ROTATE_270:
                return turned(picture, 270, false);
            default:
                return picture;
        }
    }

    private static Bitmap turned(Bitmap picture, int degrees, boolean mirrored) {
        Matrix turn = new Matrix();
        turn.postRotate(degrees);
        if (mirrored) {
            turn.postScale(-1, 1);
        }
        return Bitmap.createBitmap(picture, 0, 0, picture.getWidth(), picture.getHeight(), turn, true);
    }

    private void save(Call call, Bitmap picture) throws JSONException, IOException {
        boolean clear = picture.hasAlpha();
        // A sign-out deletes this folder. Elsewhere the picture would stay for whoever comes next.
        File folder = new File(context().getCacheDir(), "scion-taken");
        folder.mkdirs();
        File file = new File(folder, UUID.randomUUID() + (clear ? ".png" : ".jpg"));
        try (FileOutputStream out = new FileOutputStream(file)) {
            if (!picture.compress(clear ? Bitmap.CompressFormat.PNG : Bitmap.CompressFormat.JPEG, 92, out)) {
                call.fail("not_written", "Android could not write the picture");
                return;
            }
        }
        // Nobody waits any more, for example after a sign-out: then it runs at once.
        call.onStop(file::delete);
        call.pass(new JSONObject().put("path", file.getPath()).put("width", picture.getWidth()).put("height", picture.getHeight()).toString());
    }

    /** The same five on both phones. {@code amount} is 1 for the whole effect and for a picture that stays as it is. */
    private void filter(Call call) throws JSONException, IOException {
        JSONObject args = new JSONObject(call.args);
        String name = args.getString("filter");
        float amount = (float) args.getDouble("amount");
        ColorMatrix colors = new ColorMatrix();
        switch (name) {
            case "grayscale":
                colors.setSaturation(1 - amount);
                break;
            case "sepia":
                float rest = 1 - amount;
                colors.set(new float[] {
                    rest + 0.393f * amount, 0.769f * amount, 0.189f * amount, 0, 0,
                    0.349f * amount, rest + 0.686f * amount, 0.168f * amount, 0, 0,
                    0.272f * amount, 0.534f * amount, rest + 0.131f * amount, 0, 0,
                    0, 0, 0, 1, 0,
                });
                break;
            case "invert":
                colors.set(new float[] {-1, 0, 0, 0, 255, 0, -1, 0, 0, 255, 0, 0, -1, 0, 255, 0, 0, 0, 1, 0});
                break;
            case "brightness":
                float more = 255 * (amount - 1);
                colors.set(new float[] {1, 0, 0, 0, more, 0, 1, 0, 0, more, 0, 0, 1, 0, more, 0, 0, 0, 1, 0});
                break;
            case "contrast":
                float middle = 127.5f * (1 - amount);
                colors.set(new float[] {amount, 0, 0, 0, middle, 0, amount, 0, 0, middle, 0, 0, amount, 0, middle, 0, 0, 0, 1, 0});
                break;
            default:
                call.unsupported("no_filter", "the filters are grayscale, sepia, invert, brightness and contrast, and not " + name);
                return;
        }
        Bitmap picture = open(call, args);
        if (picture == null) {
            return;
        }
        Bitmap made = Bitmap.createBitmap(picture.getWidth(), picture.getHeight(), Bitmap.Config.ARGB_8888);
        made.setHasAlpha(picture.hasAlpha());
        Paint paint = new Paint();
        paint.setColorFilter(new ColorMatrixColorFilter(colors));
        new Canvas(made).drawBitmap(picture, 0, 0, paint);
        save(call, made);
    }
}
