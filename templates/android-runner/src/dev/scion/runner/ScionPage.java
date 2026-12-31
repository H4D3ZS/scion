package dev.scion.runner;

import android.animation.Animator;
import android.animation.AnimatorListenerAdapter;
import android.animation.ValueAnimator;
import android.graphics.Outline;
import android.graphics.Rect;
import android.os.SystemClock;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewOutlineProvider;
import android.view.ViewParent;
import android.view.ViewTreeObserver;

/**
 * A page that grows out of the card that opened it, follows a finger back, and goes into the card
 * again: motions 23 and 24, and the back gesture of such a page.
 *
 * <p>The page is one view that is moved, drawn smaller and cut by its outline. Nothing in it is laid
 * out again. A finger, or another motion, catches it wherever it is.
 */
final class ScionPage {
    /**
     * Where a page is drawn: the same arithmetic as {@code scion_layout::motion::page}, on the same
     * numbers, which a test holds against it. Lengths are measured on the screen, from where the page is
     * laid out.
     */
    static final class Pose {
        static final float HELD_SHRINKS = 0.35f;
        static final float HELD_RADIUS = 36f;
        static final float HELD_ROUNDS = 0.08f;

        /** Scale, how far the middle is moved, what is seen (left, top, width, height), and its corners. */
        static float[] open(float w, float h) {
            return new float[] {1f, 0f, 0f, 0f, 0f, w, h, 0f};
        }

        static float[] onCard(float w, float h, float[] picture, float[] card, float radius) {
            boolean there = picture != null && picture[0] < w && picture[1] < h && picture[2] >= 1f && picture[3] >= 1f
                    && picture[0] + picture[2] > 0f && picture[1] + picture[3] > 0f;
            float[] from = there ? picture : new float[] {0f, 0f, w, h};
            float scale = Math.max(card[2] / Math.max(1f, from[2]), card[3] / Math.max(1f, from[3]));
            return new float[] {
                scale,
                card[0] + card[2] / 2f - w / 2f - scale * (from[0] + from[2] / 2f - w / 2f),
                card[1] + card[3] / 2f - h / 2f - scale * (from[1] + from[3] / 2f - h / 2f),
                card[0], card[1], card[2], card[3],
                radius
            };
        }

        static float[] away(float[] p, float w, float h) {
            return held(p, w, h, p[3] + p[5] / 2f, p[4] + p[6] / 2f, 0f, 0f, 0.92f);
        }

        static float[] dragged(float[] p, float w, float h, float atX, float atY, float dx, float dy, float density) {
            float way = Math.max(0f, Math.min(1f, Math.abs(dx) / Math.max(1f, w)));
            float[] page = held(p, w, h, atX, atY, dx, dy, 1f - HELD_SHRINKS * way * (2f - way));
            page[7] = Math.max(page[7], HELD_RADIUS * density * Math.min(1f, way / HELD_ROUNDS));
            return page;
        }

        private static float[] held(
                float[] p, float w, float h, float atX, float atY, float dx, float dy, float smaller) {
            return new float[] {
                p[0] * smaller,
                atX + dx + smaller * (w / 2f + p[1] - atX) - w / 2f,
                atY + dy + smaller * (h / 2f + p[2] - atY) - h / 2f,
                atX + dx + smaller * (p[3] - atX),
                atY + dy + smaller * (p[4] - atY),
                p[5] * smaller, p[6] * smaller,
                p[7]
            };
        }

        static float[] toward(float[] a, float[] b, float part) {
            float[] p = new float[a.length];
            for (int i = 0; i < p.length; i++) {
                p[i] = a[i] + (b[i] - a[i]) * part;
            }
            for (int i = 5; i < p.length; i++) {
                p[i] = Math.max(0f, p[i]);
            }
            return p;
        }

        /** What is left of the page in its own lengths: left, top, right, bottom and corners. */
        static float[] mask(float[] p, float w, float h) {
            float scale = Math.max(1e-3f, p[0]);
            float left = (p[3] - w / 2f - p[1]) / scale + w / 2f;
            float top = (p[4] - h / 2f - p[2]) / scale + h / 2f;
            return new float[] {left, top, left + p[5] / scale, top + p[6] / scale, p[7] / scale};
        }

        /** How many ways a second a page sets out with that moves at the given speed. */
        static float launch(float[] a, float[] b, float vx, float vy) {
            float x = b[3] + b[5] / 2f - a[3] - a[5] / 2f;
            float y = b[4] + b[6] / 2f - a[4] - a[6] / 2f;
            float length = x * x + y * y;
            return length > 1f ? Math.max(-12f, Math.min(12f, (vx * x + vy * y) / length)) : 0f;
        }

        /** How much is seen of the page, and of the card under it, {@code part} of the way into the card. */
        static float[] handOver(float part) {
            return new float[] {
                1f - Math.max(0f, Math.min(1f, (part - 0.93f) / 0.065f)),
                Math.max(0f, Math.min(1f, (part - 0.8f) / 0.13f))
            };
        }
    }

    /** At the far end of a flight is the card: page and card change over there. */
    private static final int CARD = 0;
    /** There is where a finger left the page, which is seen all the way. */
    private static final int HAND = 1;
    /** There is nothing, as the card is not to be seen, and the page fades. */
    private static final int NOTHING = 2;

    private final ScionViewMounter mounter;
    private final View page;
    private final View card;
    private final View picture;
    private final float density;
    private float[] pose;
    private float cardAlpha = -1f;
    private float[] held;
    private float atX;
    private float atY;
    private float speedX;
    private float speedY;
    private float lastX;
    private float lastY;
    private long lastMs;
    private ValueAnimator flight;
    /** The opening that waits for the page to have a size. */
    private ViewTreeObserver.OnPreDrawListener waiting;
    private boolean cut;
    private boolean clippedBefore;
    private ViewOutlineProvider outlineBefore;

    /** {@code cardRadius} is in pixels, like every length here. */
    private final float cardRadius;

    ScionPage(ScionViewMounter mounter, View page, View card, View picture, float cardRadius, float density) {
        this.mounter = mounter;
        this.page = page;
        this.card = card;
        this.picture = picture == page ? null : picture;
        this.cardRadius = cardRadius;
        this.density = density;
        this.pose = Pose.open(page.getWidth(), page.getHeight());
    }

    boolean isHeld() {
        return held != null;
    }

    boolean isFlying() {
        return flight != null || waiting != null;
    }

    /**
     * Lets the page grow out of its card. A page that was mounted in this frame has no size yet: then it
     * sets out right before it is drawn for the first time.
     */
    void openOut(final float response, final float damping) {
        stop();
        if (page.isLaidOut() && !page.isLayoutRequested()) {
            growOut(response, damping);
            return;
        }
        waiting = new ViewTreeObserver.OnPreDrawListener() {
            @Override
            public boolean onPreDraw() {
                page.getViewTreeObserver().removeOnPreDrawListener(this);
                if (waiting == this) {
                    waiting = null;
                    growOut(response, damping);
                }
                return true;
            }
        };
        page.getViewTreeObserver().addOnPreDrawListener(waiting);
    }

    private void growOut(float response, float damping) {
        float[] open = Pose.open(page.getWidth(), page.getHeight());
        float[] area = cardArea();
        fly(onCard(area, open), open, response, damping, false, area != null ? CARD : NOTHING);
    }

    /** Lets the page go back into its card, from wherever it is and as fast as it is. */
    void close(float response, float damping) {
        float[] area = cardArea();
        fly(now(), onCard(area, now()), response, damping, true, area != null ? CARD : NOTHING);
    }

    /** Has the page go back to its place from where the finger left it. */
    void settle(float response, float damping) {
        fly(now(), Pose.open(page.getWidth(), page.getHeight()), response, damping, false, HAND);
    }

    /** A finger takes the page. The point is one of the window. */
    void take(float x, float y) {
        stop();
        hideCard();
        page.setAlpha(1f);
        int[] around = new int[2];
        ((View) page.getParent()).getLocationInWindow(around);
        atX = x - around[0] - page.getLeft();
        atY = y - around[1] - page.getTop();
        held = now();
        speedX = 0f;
        speedY = 0f;
        lastX = x;
        lastY = y;
        lastMs = SystemClock.uptimeMillis();
        show(held);
    }

    /** The finger is now at this point of the window, having come {@code dx, dy}. */
    void drag(float x, float y, float dx, float dy) {
        if (held == null) {
            return;
        }
        long now = SystemClock.uptimeMillis();
        if (now > lastMs) {
            float secs = (now - lastMs) / 1000f;
            // Half of the last speed evens out a finger that is reported unevenly.
            speedX = 0.5f * speedX + 0.5f * (x - lastX) / secs;
            speedY = 0.5f * speedY + 0.5f * (y - lastY) / secs;
            lastX = x;
            lastY = y;
            lastMs = now;
        }
        show(Pose.dragged(held, page.getWidth(), page.getHeight(), atX, atY, dx, dy, density));
    }

    void letGo() {
        held = null;
        if (SystemClock.uptimeMillis() - lastMs > 80) {
            // It lay still before it lifted.
            speedX = 0f;
            speedY = 0f;
        }
    }

    /** Ends whatever the page does and leaves it in its place: something else moves it from here. */
    void finish() {
        if (!isFlying() && held == null) {
            return;
        }
        stop();
        held = null;
        rest();
    }

    /** The page goes: its card is what it was. */
    void detach() {
        stop();
        showCard();
    }

    private float[] onCard(float[] area, float[] now) {
        float w = page.getWidth();
        float h = page.getHeight();
        return area == null ? Pose.away(now, w, h) : Pose.onCard(w, h, areaIn(picture, (ViewGroup) page), area, cardRadius);
    }

    /** The card, measured from where the page is laid out, or null when it is not to be seen any more. */
    private float[] cardArea() {
        ViewParent around = page.getParent();
        if (!(around instanceof ViewGroup) || !card.isShown()) {
            return null;
        }
        float[] area = areaIn(card, (ViewGroup) around);
        if (area == null) {
            return null;
        }
        area[0] -= page.getLeft();
        area[1] -= page.getTop();
        boolean onScreen = area[0] < page.getWidth() && area[1] < page.getHeight()
                && area[0] + area[2] > 0f && area[1] + area[3] > 0f;
        return onScreen && area[2] >= 1f && area[3] >= 1f ? area : null;
    }

    /** Where a view is laid out and scrolled to in {@code around}, or null when it is not in it. */
    private static float[] areaIn(View view, ViewGroup around) {
        if (view == null) {
            return null;
        }
        ViewParent at = view.getParent();
        while (at != null && at != around) {
            at = at.getParent();
        }
        if (at == null) {
            return null;
        }
        Rect rect = new Rect(0, 0, view.getWidth(), view.getHeight());
        around.offsetDescendantRectToMyCoords(view, rect);
        return new float[] {rect.left, rect.top, rect.width(), rect.height()};
    }

    private void hideCard() {
        if (cardAlpha < 0f) {
            cardAlpha = card.getAlpha();
        }
        card.setAlpha(0f);
    }

    private void showCard() {
        if (cardAlpha >= 0f) {
            card.setAlpha(cardAlpha);
            cardAlpha = -1f;
        }
    }

    /** Where the page is drawn. In its place it is as large as it is laid out, also after the phone was turned. */
    private float[] now() {
        return cut ? pose : Pose.open(page.getWidth(), page.getHeight());
    }

    private void stop() {
        waiting = null;
        ValueAnimator flying = flight;
        flight = null;
        if (flying != null) {
            flying.cancel();
        }
    }

    private void rest() {
        page.setScaleX(1f);
        page.setScaleY(1f);
        page.setTranslationX(0f);
        page.setTranslationY(0f);
        page.setAlpha(1f);
        if (cut) {
            page.setOutlineProvider(outlineBefore);
            page.setClipToOutline(clippedBefore);
            cut = false;
        }
        pose = Pose.open(page.getWidth(), page.getHeight());
        speedX = 0f;
        speedY = 0f;
        showCard();
    }

    private void show(float[] next) {
        pose = next;
        page.setScaleX(next[0]);
        page.setScaleY(next[0]);
        page.setTranslationX(next[1]);
        page.setTranslationY(next[2]);
        if (cut) {
            page.invalidateOutline();
            return;
        }
        cut = true;
        clippedBefore = page.getClipToOutline();
        outlineBefore = page.getOutlineProvider();
        page.setOutlineProvider(new ViewOutlineProvider() {
            @Override
            public void getOutline(View view, Outline outline) {
                float[] m = Pose.mask(pose, view.getWidth(), view.getHeight());
                outline.setRoundRect(Math.round(m[0]), Math.round(m[1]), Math.round(m[2]), Math.round(m[3]), m[4]);
            }
        });
        page.setClipToOutline(true);
    }

    /** {@code far}: what is at the end that is not the page's own place. */
    private void fly(
            final float[] from, final float[] to, final float response, final float damping, final boolean leaves,
            final int far) {
        stop();
        held = null;
        hideCard();
        final float alpha = cardAlpha;
        final float launch = Pose.launch(from, to, speedX, speedY);
        final float wayX = to[3] + to[5] / 2f - from[3] - from[5] / 2f;
        final float wayY = to[4] + to[6] / 2f - from[4] - from[6] / 2f;
        final float settle = ScionViewMounter.HeroFlight.settle(response, damping);
        final ValueAnimator flying = ValueAnimator.ofFloat(0f, settle);
        flying.setInterpolator(null);
        flying.setDuration((long) (settle * 1000f));
        flying.addUpdateListener(a -> {
            if (flight != flying) {
                return;
            }
            float[] spring = ScionViewMounter.HeroFlight.state(response, damping, launch, (float) a.getAnimatedValue());
            float gone = 1f - spring[0];
            speedX = -spring[1] * wayX;
            speedY = -spring[1] * wayY;
            float near = leaves ? gone : 1f - gone;
            float[] seen =
                    far == CARD
                            ? Pose.handOver(near)
                            : far == HAND ? new float[] {1f, 0f} : new float[] {Math.max(0f, Math.min(1f, 1f - near)), 1f};
            page.setAlpha(seen[0]);
            card.setAlpha(alpha * seen[1]);
            show(Pose.toward(from, to, gone));
        });
        flying.addListener(new AnimatorListenerAdapter() {
            @Override
            public void onAnimationEnd(Animator a) {
                if (flight != flying) {
                    return;
                }
                flight = null;
                if (leaves) {
                    page.setAlpha(0f);
                    showCard();
                } else {
                    rest();
                }
            }
        });
        flight = flying;
        mounter.pace(page, (long) (settle * 1000f));
        flying.start();
    }
}
