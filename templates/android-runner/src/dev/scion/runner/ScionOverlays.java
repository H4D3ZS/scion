package dev.scion.runner;

import android.graphics.Color;
import android.graphics.Matrix;
import android.graphics.drawable.ColorDrawable;
import android.graphics.drawable.Drawable;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewParent;
import java.util.LinkedHashMap;
import java.util.Map;

/** The layers over a page, such as a sheet: which one the Back button closes, and where a tap reaches what is behind its content. */
final class ScionOverlays {
    private static final class Layer {
        final View view;
        final boolean closes;

        Layer(View view, boolean closes) {
            this.view = view;
            this.closes = closes;
        }
    }

    /** In the order they came to the front. */
    private final LinkedHashMap<Long, Layer> layers = new LinkedHashMap<>();

    /** {@code closes}: a tap beside its content closes it, and so does Back. */
    void present(long id, View view, boolean closes) {
        layers.remove(id);
        layers.put(id, new Layer(view, closes));
    }

    void forget(long id) {
        layers.remove(id);
    }

    /**
     * The layer that Back closes: the foremost that shows, if it closes at all. One that {@code page} lies over, the page that Back
     * would leave, does not count: nobody sees it.
     */
    Long toClose(View page) {
        Long front = null;
        for (Map.Entry<Long, Layer> entry : layers.entrySet()) {
            Layer layer = entry.getValue();
            if (layer.view.isShown() && !liesUnder(layer.view, page)) {
                front = layer.closes ? entry.getKey() : null;
            }
        }
        return front;
    }

    /** Whether {@code page} is drawn over {@code view}: where their ways up meet, it is the later child. */
    private static boolean liesUnder(View view, View page) {
        for (View below = page; below != null; below = parentOf(below)) {
            ViewParent meets = below.getParent();
            for (View at = view; at != null; at = parentOf(at)) {
                if (at == below) {
                    return false;
                }
                if (meets instanceof ViewGroup && at.getParent() == meets) {
                    return ((ViewGroup) meets).indexOfChild(at) < ((ViewGroup) meets).indexOfChild(below);
                }
            }
        }
        return false;
    }

    private static View parentOf(View view) {
        ViewParent parent = view.getParent();
        return parent instanceof View ? (View) parent : null;
    }

    /**
     * Whether a touch at ({@code x}, {@code y}) in {@code group}'s space reaches the scrim: no visible view with a painted
     * background is under it (mirrors iOS's backdrop delegate). A view is where it is drawn, and not where it was laid out: a
     * sheet that was dragged down leaves the scrim free above it.
     */
    static boolean isBackdrop(ViewGroup group, float x, float y) {
        for (int i = group.getChildCount() - 1; i >= 0; i--) {
            View child = group.getChildAt(i);
            if (child.getVisibility() != View.VISIBLE) {
                continue;
            }
            float[] at = {x + group.getScrollX() - child.getLeft(), y + group.getScrollY() - child.getTop()};
            Matrix drawn = child.getMatrix();
            if (!drawn.isIdentity()) {
                Matrix back = new Matrix();
                if (!drawn.invert(back)) {
                    continue;
                }
                back.mapPoints(at);
            }
            if (at[0] < 0 || at[0] >= child.getWidth() || at[1] < 0 || at[1] >= child.getHeight()) {
                continue;
            }
            if (isPainted(child.getBackground())
                    || child instanceof ViewGroup && !isBackdrop((ViewGroup) child, at[0], at[1])) {
                return false;
            }
        }
        return true;
    }

    private static boolean isPainted(Drawable background) {
        return background != null
                && !(background instanceof ColorDrawable && Color.alpha(((ColorDrawable) background).getColor()) == 0);
    }
}
