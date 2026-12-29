package dev.scion.runner;

import android.graphics.Bitmap;
import android.graphics.BlurMaskFilter;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.LinearGradient;
import android.graphics.Matrix;
import android.graphics.Outline;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RadialGradient;
import android.graphics.Rect;
import android.graphics.RectF;
import android.graphics.Shader;
import android.graphics.drawable.GradientDrawable;
import android.util.LruCache;

/**
 * The background of a node that asked for a shadow, a gradient or a choice of corners
 * ({@code MutationOp::SetSurface}). It is a {@link GradientDrawable} so that whatever restyles a
 * background in place (fill, radius, border, per-frame motion) works on it unchanged.
 *
 * <p>The shadow is drawn outside the view's bounds. It is blurred once into an alpha mask that is
 * stretched to the box, so a card costs the same whatever its size, colour or number of twins.
 */
final class ScionSurface extends GradientDrawable {
    private static final int TOP_LEFT = 1;
    private static final int TOP_RIGHT = 2;
    private static final int BOTTOM_LEFT = 4;
    private static final int BOTTOM_RIGHT = 8;
    static final int ALL_CORNERS = 15;
    /** Standard deviation, in pixels, above which a shadow is blurred at a reduced size. */
    private static final float MAX_SIGMA = 8f;
    private static final LruCache<String, Bitmap> MASKS =
            new LruCache<String, Bitmap>(4 * 1024 * 1024) {
                @Override
                protected int sizeOf(String key, Bitmap mask) {
                    return mask.getByteCount();
                }
            };

    private final Paint fill = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint stroke = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint gradient = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.DITHER_FLAG);
    // Without anti-aliasing: the edges of neighbouring pieces must meet.
    private final Paint shadow = new Paint(Paint.FILTER_BITMAP_FLAG);
    private final RectF box = new RectF();
    private final RectF line = new RectF();
    private final Path path = new Path();
    private final Rect from = new Rect();
    private final RectF to = new RectF();
    private final float[] radii = new float[8];

    private float radius;
    private int corners = ALL_CORNERS;

    private boolean radial;
    private float[] at;
    private int[] colors;
    private float[] positions;

    private float shadowX;
    private float shadowY;
    private float sigma;
    private float spread;
    private Bitmap mask;
    /** Shadow pixels per mask pixel, blur margin and size of the outline within the mask. */
    private float scale;
    private int margin;
    private float maskWidth;
    private float maskHeight;

    private boolean stale = true;

    ScionSurface() {
        fill.setColor(0);
        stroke.setStyle(Paint.Style.STROKE);
        stroke.setColor(0);
        shadow.setColor(0);
    }

    @Override
    public void setColor(int argb) {
        super.setColor(argb);
        fill.setColor(argb);
    }

    @Override
    public void setCornerRadius(float px) {
        super.setCornerRadius(px);
        if (radius != px) {
            radius = px;
            changed();
        }
    }

    @Override
    public void setStroke(int px, int argb) {
        super.setStroke(px, argb);
        stroke.setStrokeWidth(px);
        stroke.setColor(px > 0 ? argb : 0);
        changed();
    }

    /** The corners the radius applies to: top left 1, top right 2, bottom left 4, bottom right 8. */
    void setCorners(int bits) {
        if (corners != bits) {
            corners = bits;
            changed();
        }
    }

    /** Pixels; an {@code argb} without alpha is no shadow. */
    void setShadow(int argb, float x, float y, float blur, float grow) {
        shadow.setColor(argb);
        shadowX = x;
        shadowY = y;
        sigma = Math.max(blur, 0f) / 2f;
        spread = grow;
        changed();
    }

    boolean hasShadow() {
        return Color.alpha(shadow.getColor()) != 0;
    }

    /**
     * {@code at} is the angle in degrees of a linear gradient, or the centre and reach of a radial
     * one as fractions of the box; {@code argb == null} removes the gradient.
     */
    void setGradient(boolean isRadial, float[] geometry, int[] argb, float[] stops) {
        radial = isRadial;
        at = geometry;
        colors = argb;
        positions = stops;
        changed();
    }

    /** Eight radii, as {@link Path#addRoundRect} takes them. */
    float[] cornerRadii(float px) {
        float[] out = new float[8];
        fillRadii(out, px);
        return out;
    }

    private void fillRadii(float[] out, float px) {
        out[0] = out[1] = (corners & TOP_LEFT) != 0 ? px : 0f;
        out[2] = out[3] = (corners & TOP_RIGHT) != 0 ? px : 0f;
        out[4] = out[5] = (corners & BOTTOM_RIGHT) != 0 ? px : 0f;
        out[6] = out[7] = (corners & BOTTOM_LEFT) != 0 ? px : 0f;
    }

    private void changed() {
        stale = true;
        invalidateSelf();
    }

    @Override
    protected void onBoundsChange(Rect bounds) {
        super.onBoundsChange(bounds);
        stale = true;
    }

    private void prepare() {
        stale = false;
        box.set(getBounds());
        float w = box.width();
        float h = box.height();
        float r = Math.min(radius, Math.min(w, h) / 2f);
        path.reset();
        if (corners != ALL_CORNERS) {
            fillRadii(radii, r);
            path.addRoundRect(box, radii, Path.Direction.CW);
        }
        if (colors != null && w > 0f && h > 0f) {
            gradient.setShader(shader(w, h));
        }
        if (hasShadow() && w > 0f && h > 0f) {
            prepareShadow(w + 2f * spread, h + 2f * spread, r > 0f ? Math.max(r + spread, 0f) : 0f);
        } else {
            mask = null;
        }
    }

    private Shader shader(float w, float h) {
        if (radial) {
            Shader s = new RadialGradient(0f, 0f, 1f, colors, positions, Shader.TileMode.CLAMP);
            Matrix m = new Matrix();
            m.setScale(Math.max(at[2] * w, 0.01f), Math.max(at[2] * h, 0.01f));
            m.postTranslate(box.left + at[0] * w, box.top + at[1] * h);
            s.setLocalMatrix(m);
            return s;
        }
        double angle = Math.toRadians(at[0]);
        float cos = (float) Math.cos(angle);
        float sin = (float) Math.sin(angle);
        // Long enough for the end colours to reach the corners.
        float half = (Math.abs(w * cos) + Math.abs(h * sin)) / 2f;
        float cx = box.centerX();
        float cy = box.centerY();
        return new LinearGradient(cx - cos * half, cy - sin * half, cx + cos * half, cy + sin * half,
                colors, positions, Shader.TileMode.CLAMP);
    }

    private void prepareShadow(float w, float h, float r) {
        if (w <= 0f || h <= 0f) {
            mask = null;
            return;
        }
        scale = Math.max(1f, sigma / MAX_SIGMA);
        float blur = sigma / scale;
        margin = (int) Math.ceil(blur * 3f);
        r = Math.min(r, Math.min(w, h) / 2f) / scale;
        // Beyond a corner and its blur every row and column is the same: one of them is stretched.
        float enough = 2f * ((float) Math.ceil(r) + margin) + 3f;
        maskWidth = Math.min(w / scale, enough);
        maskHeight = Math.min(h / scale, enough);
        String key = maskWidth + "," + maskHeight + "," + r + "," + blur + "," + corners;
        mask = MASKS.get(key);
        if (mask == null) {
            mask = Bitmap.createBitmap((int) Math.ceil(maskWidth) + 2 * margin,
                    (int) Math.ceil(maskHeight) + 2 * margin, Bitmap.Config.ALPHA_8);
            Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
            // Skia's sigma is 0.57735 * radius + 0.5.
            float blurRadius = (blur - 0.5f) / 0.57735f;
            if (blurRadius > 0f) {
                paint.setMaskFilter(new BlurMaskFilter(blurRadius, BlurMaskFilter.Blur.NORMAL));
            }
            Path outline = new Path();
            outline.addRoundRect(new RectF(margin, margin, margin + maskWidth, margin + maskHeight),
                    cornerRadii(r), Path.Direction.CW);
            new Canvas(mask).drawPath(outline, paint);
            MASKS.put(key, mask);
        }
    }

    @Override
    public void draw(Canvas canvas) {
        if (stale) {
            prepare();
        }
        if (mask != null) {
            drawShadow(canvas);
        }
        float r = Math.min(radius, Math.min(box.width(), box.height()) / 2f);
        if (Color.alpha(fill.getColor()) != 0) {
            drawBox(canvas, r, fill);
        }
        if (colors != null) {
            drawBox(canvas, r, gradient);
        }
        if (Color.alpha(stroke.getColor()) != 0) {
            float inset = stroke.getStrokeWidth() / 2f;
            line.set(box);
            line.inset(inset, inset);
            float inner = Math.max(r - inset, 0f);
            if (corners == ALL_CORNERS) {
                canvas.drawRoundRect(line, inner, inner, stroke);
            } else {
                fillRadii(radii, inner);
                path.reset();
                path.addRoundRect(line, radii, Path.Direction.CW);
                canvas.drawPath(path, stroke);
                fillRadii(radii, r);
                path.reset();
                path.addRoundRect(box, radii, Path.Direction.CW);
            }
        }
    }

    private void drawBox(Canvas canvas, float r, Paint paint) {
        if (corners == ALL_CORNERS) {
            canvas.drawRoundRect(box, r, r, paint);
        } else {
            canvas.drawPath(path, paint);
        }
    }

    /** Draws the mask in nine pieces around its middle column and row. */
    private void drawShadow(Canvas canvas) {
        float left = box.left - spread + shadowX;
        float top = box.top - spread + shadowY;
        float right = box.right + spread + shadowX;
        float bottom = box.bottom + spread + shadowY;
        int width = mask.getWidth();
        int height = mask.getHeight();
        int midX = width / 2;
        int midY = height / 2;
        float x1 = left + (midX - margin) * scale;
        float x2 = right - (margin + maskWidth - midX - 1) * scale;
        float y1 = top + (midY - margin) * scale;
        float y2 = bottom - (margin + maskHeight - midY - 1) * scale;
        for (int row = 0; row < 3; row++) {
            from.top = row == 0 ? 0 : row == 1 ? midY : midY + 1;
            from.bottom = row == 0 ? midY : row == 1 ? midY + 1 : height;
            to.top = row == 0 ? top - margin * scale : row == 1 ? y1 : y2;
            to.bottom = row == 0 ? y1 : row == 1 ? y2 : y2 + (height - midY - 1) * scale;
            for (int column = 0; column < 3; column++) {
                from.left = column == 0 ? 0 : column == 1 ? midX : midX + 1;
                from.right = column == 0 ? midX : column == 1 ? midX + 1 : width;
                to.left = column == 0 ? left - margin * scale : column == 1 ? x1 : x2;
                to.right = column == 0 ? x1 : column == 1 ? x2 : x2 + (width - midX - 1) * scale;
                // The large middle is under an opaque box: not worth its pixels.
                if (row == 1 && column == 1 && Color.alpha(fill.getColor()) == 255 && box.contains(to)) {
                    continue;
                }
                if (to.width() > 0f && to.height() > 0f) {
                    canvas.drawBitmap(mask, from, to, shadow);
                }
            }
        }
    }

    /**
     * An outline must be a rounded rectangle to clip to, so one with square corners reaches past
     * the box on their side. Three rounded corners, or two that face each other, cannot be had so.
     */
    @Override
    public void getOutline(Outline outline) {
        Rect b = getBounds();
        int r = Math.round(Math.min(radius, Math.min(b.width(), b.height()) / 2f));
        int left = b.left;
        int top = b.top;
        int right = b.right;
        int bottom = b.bottom;
        switch (corners) {
            case ALL_CORNERS:
                break;
            case TOP_LEFT | TOP_RIGHT:
                bottom += r;
                break;
            case BOTTOM_LEFT | BOTTOM_RIGHT:
                top -= r;
                break;
            case TOP_LEFT | BOTTOM_LEFT:
                right += r;
                break;
            case TOP_RIGHT | BOTTOM_RIGHT:
                left -= r;
                break;
            case TOP_LEFT:
                right += r;
                bottom += r;
                break;
            case TOP_RIGHT:
                left -= r;
                bottom += r;
                break;
            case BOTTOM_LEFT:
                right += r;
                top -= r;
                break;
            case BOTTOM_RIGHT:
                left -= r;
                top -= r;
                break;
            default:
                r = 0;
                break;
        }
        outline.setRoundRect(left, top, right, bottom, r);
    }
}
