package dev.scion.runner;

import android.graphics.Canvas;
import android.graphics.ColorFilter;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.graphics.drawable.Drawable;

import java.io.ByteArrayOutputStream;
import java.nio.charset.StandardCharsets;
import java.util.HashMap;
import java.util.zip.Inflater;

/**
 * A system symbol (`sf:heart.fill`) in one colour. The drawings come with the Rust library
 * (`scion_core::SYMBOL_DRAWINGS`): paths of lines and quadratic curves on a 960-unit grid.
 */
final class ScionSymbol extends Drawable {
    /** The drawings keep a margin inside their 960 units; SF Symbols, which iOS fits to the frame, do not. */
    private static final float VIEW = 880f;

    /** Path data by symbol name, unpacked when the first symbol is shown. */
    private static HashMap<String, String> drawings;
    /** Parsed paths, shared by every view that shows the symbol. */
    private static final HashMap<String, Path> PATHS = new HashMap<>();

    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private Path path;
    private int argb = 0xFF000000;
    private int alpha = 255;
    private int weight = 400;
    /** Side in pixels where the drawing decides its own size, as in a menu; -1 to fill its bounds. */
    int size = -1;

    ScionSymbol() {
        paint.setStrokeJoin(Paint.Join.ROUND);
    }

    /** Shows `name`, or nothing when it has no drawing. Returns whether it has one. */
    boolean show(String name) {
        path = pathOf(name);
        invalidateSelf();
        return path != null;
    }

    void style(int argb, int weight) {
        if (this.argb != argb || this.weight != weight) {
            this.argb = argb;
            this.weight = weight;
            invalidateSelf();
        }
    }

    @Override
    public void draw(Canvas canvas) {
        Rect box = getBounds();
        if (path == null || box.isEmpty()) {
            return;
        }
        paint.setColor(argb);
        paint.setAlpha((argb >>> 24) * alpha / 255);
        // The drawings are of regular weight; heavier ones get an outline of the same colour.
        boolean heavy = weight >= 500;
        paint.setStyle(heavy ? Paint.Style.FILL_AND_STROKE : Paint.Style.FILL);
        paint.setStrokeWidth(heavy ? (weight - 400) * 0.12f : 0f);
        float scale = Math.min(box.width(), box.height()) / VIEW;
        int saved = canvas.save();
        canvas.translate(box.exactCenterX(), box.exactCenterY());
        canvas.scale(scale, scale);
        canvas.translate(-480f, 480f);
        canvas.drawPath(path, paint);
        canvas.restoreToCount(saved);
    }

    @Override
    public int getIntrinsicWidth() {
        return size;
    }

    @Override
    public int getIntrinsicHeight() {
        return size;
    }

    @Override
    public void setAlpha(int alpha) {
        this.alpha = alpha;
        invalidateSelf();
    }

    @Override
    public void setColorFilter(ColorFilter filter) {
        paint.setColorFilter(filter);
        invalidateSelf();
    }

    @Override
    @SuppressWarnings("deprecation")
    public int getOpacity() {
        return PixelFormat.TRANSLUCENT;
    }

    private static Path pathOf(String name) {
        Path known = PATHS.get(name);
        if (known != null) {
            return known;
        }
        if (drawings == null) {
            drawings = unpack();
        }
        String data = drawings.get(name);
        if (data == null) {
            return null;
        }
        Path parsed = parse(data);
        PATHS.put(name, parsed);
        return parsed;
    }

    private static HashMap<String, String> unpack() {
        HashMap<String, String> all = new HashMap<>();
        Inflater inflater = new Inflater();
        try {
            inflater.setInput(nativeDrawings());
            ByteArrayOutputStream text = new ByteArrayOutputStream(1 << 18);
            byte[] part = new byte[1 << 14];
            int count;
            while ((count = inflater.inflate(part)) > 0) {
                text.write(part, 0, count);
            }
            for (String line : new String(text.toByteArray(), StandardCharsets.US_ASCII).split("\n")) {
                int tab = line.indexOf('\t');
                if (tab > 0) {
                    String data = line.substring(tab + 1);
                    for (String name : line.substring(0, tab).split(" ")) {
                        all.put(name, data);
                    }
                }
            }
        } catch (java.util.zip.DataFormatException | UnsatisfiedLinkError e) {
            android.util.Log.e("Scion", "system symbols cannot be read", e);
        } finally {
            inflater.end();
        }
        return all;
    }

    /** Reads `M` with absolute whole numbers and `l h v q z` with relative ones, as `gen-symbols.py` writes them. */
    private static Path parse(String data) {
        Path path = new Path();
        int length = data.length();
        int at = 0;
        char command = 'z';
        float[] v = new float[4];
        while (at < length) {
            char c = data.charAt(at);
            if (c >= 'A') {
                command = c;
                at++;
                if (c == 'z') {
                    path.close();
                    continue;
                }
            }
            int wanted = command == 'q' ? 4 : command == 'h' || command == 'v' ? 1 : 2;
            for (int i = 0; i < wanted; i++) {
                while (at < length && data.charAt(at) == ' ') {
                    at++;
                }
                boolean negative = at < length && data.charAt(at) == '-';
                if (negative) {
                    at++;
                }
                int number = 0;
                int start = at;
                while (at < length && data.charAt(at) >= '0' && data.charAt(at) <= '9') {
                    number = number * 10 + data.charAt(at++) - '0';
                }
                if (at == start) {
                    return path;
                }
                v[i] = negative ? -number : number;
            }
            switch (command) {
                case 'M':
                    path.moveTo(v[0], v[1]);
                    break;
                case 'l':
                    path.rLineTo(v[0], v[1]);
                    break;
                case 'h':
                    path.rLineTo(v[0], 0f);
                    break;
                case 'v':
                    path.rLineTo(0f, v[0]);
                    break;
                case 'q':
                    path.rQuadTo(v[0], v[1], v[2], v[3]);
                    break;
                default:
                    return path;
            }
        }
        return path;
    }

    private static native byte[] nativeDrawings();
}
