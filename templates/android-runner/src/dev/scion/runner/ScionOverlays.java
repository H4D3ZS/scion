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
    /** In the order they came to the front. */
    private final LinkedHashMap<Long, View> layers = new LinkedHashMap<>();

    void present(long id, View view) {
        layers.remove(id);
        layers.put(id, view);
    }

    void forget(long id) {
        layers.remove(id);
    }

    /**
     * The layer that Back is for: the foremost that shows, or null. One that {@code page} lies over, the page that Back would
     * leave, does not count: nobody sees it.
     */
    Long front(View page) {
        Long front = null;
        for (Map.Entry<Long, View> layer : layers.entrySet()) {
            if (layer.getValue().isShown() && !liesUnder(layer.getValue(), page)) {
                front = layer.getKey();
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
