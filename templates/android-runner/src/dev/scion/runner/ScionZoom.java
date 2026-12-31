package dev.scion.runner;

import android.graphics.drawable.Drawable;
import android.view.GestureDetector;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewConfiguration;
import android.view.accessibility.AccessibilityNodeInfo;
import android.widget.ImageView;

/**
 * Pure reporter for the fingers on a node with {@code .on_zoom_motion(..)}.
 *
 * <p>It says how far the point between them moved, how much further apart they are and how far they
 * turned since it last said so, and where a double tap was. What the view does about it is decided
 * in Rust, for iOS and Android alike. Points are measured from the middle of the place the view was
 * laid out in, in the space of its parent, so that they do not grow and turn with the view.
 *
 * <p>One finger belongs to the page as long as the view is not zoomed in. A tap belongs to the view, or
 * to the box around it that wants one, and comes once: not before no second one can follow.
 */
final class ScionZoom extends GestureDetector.SimpleOnGestureListener implements View.OnTouchListener {
    /** Where the reports go. Points are logical, speeds are logical points a second. */
    interface Reporter {
        void report(
                int phase, float x, float y, float dx, float dy, float scaleBy, float turnBy, float vx, float vy);
    }

    private static final int BEGAN = 0;
    private static final int CHANGED = 1;
    private static final int ENDED = 2;
    private static final int CANCELLED = 3;
    private static final int DOUBLE_TAP = 4;
    private static final int CLOSER = 5;
    private static final int FURTHER = 6;
    private static final int SHOWS = 7;

    /** The numbers of our own actions. Android keeps those without a type in the highest byte for its own. */
    private static final int ACTION_CLOSER = 0x7F0F5C01;
    private static final int ACTION_FURTHER = 0x7F0F5C02;

    /** A view that is this much larger than laid out is zoomed in. */
    private static final float ZOOMED_IN = 1.01f;

    private final View view;
    private final boolean turns;
    private final float density;
    private final int slop;
    private final Reporter reporter;
    private final GestureDetector taps;
    private final boolean doubleTap;
    private final String closer;
    private final String further;
    private final ScionVelocity velocity = new ScionVelocity();
    private final float[] point = new float[2];

    private boolean active;
    private int fingers;
    private float x;
    private float y;
    private float spread;
    private double angle;
    private float downX;
    private float downY;

    ScionZoom(
            View view, boolean turns, boolean doubleTap, String closer, String further, float density, Reporter reporter) {
        this.view = view;
        this.turns = turns;
        this.density = density;
        this.reporter = reporter;
        this.slop = ViewConfiguration.get(view.getContext()).getScaledTouchSlop();
        this.doubleTap = doubleTap;
        this.closer = closer;
        this.further = further;
        this.taps = new GestureDetector(view.getContext(), this);
        if (!doubleTap) {
            taps.setOnDoubleTapListener(null);
        }
    }

    @Override
    public boolean onTouch(View v, MotionEvent e) {
        lookForTaps(e);
        int action = e.getActionMasked();
        switch (action) {
            case MotionEvent.ACTION_DOWN:
                active = false;
                look(e, -1);
                downX = x;
                downY = y;
                velocity.reset();
                velocity.add(e.getEventTime() / 1000.0, x, y);
                if (isZoomedIn()) {
                    keepFromPage(true);
                }
                return true;
            case MotionEvent.ACTION_POINTER_DOWN:
                look(e, -1);
                if (!active) {
                    begin(e);
                }
                velocity.reset();
                return true;
            case MotionEvent.ACTION_MOVE:
                if (!active) {
                    float wasX = x;
                    float wasY = y;
                    look(e, -1);
                    if (!isZoomedIn() || Math.hypot(x - downX, y - downY) <= slop) {
                        x = wasX;
                        y = wasY;
                        return true;
                    }
                    begin(e);
                }
                move(e);
                return true;
            case MotionEvent.ACTION_POINTER_UP:
                look(e, e.getActionIndex());
                velocity.reset();
                return true;
            case MotionEvent.ACTION_UP:
            case MotionEvent.ACTION_CANCEL:
                if (active) {
                    boolean ended = action == MotionEvent.ACTION_UP;
                    float[] speed = ended ? velocity.velocity() : new float[] {0f, 0f};
                    reporter.report(
                            ended ? ENDED : CANCELLED, x / density, y / density, 0f, 0f, 1f, 0f,
                            speed[0] / density, speed[1] / density);
                }
                active = false;
                keepFromPage(false);
                return true;
            default:
                return active;
        }
    }

    /**
     * The view moves with the finger once it is zoomed in, so in its own space a finger that drags it stays
     * where it was, and a drag would be a tap. A tap is looked for in the space of the parent.
     */
    private void lookForTaps(MotionEvent e) {
        MotionEvent still = MotionEvent.obtain(e);
        still.transform(view.getMatrix());
        taps.onTouchEvent(still);
        still.recycle();
    }

    private void begin(MotionEvent e) {
        active = true;
        keepFromPage(true);
        tellWhatItShows();
        reporter.report(BEGAN, x / density, y / density, 0f, 0f, 1f, 0f, 0f, 0f);
    }

    private void move(MotionEvent e) {
        int wereFingers = fingers;
        float wasX = x;
        float wasY = y;
        float wasSpread = spread;
        double wasAngle = angle;
        look(e, -1);
        if (fingers != wereFingers) {
            return;
        }
        velocity.add(e.getEventTime() / 1000.0, x, y);
        float scaleBy = fingers > 1 && wasSpread > 1f && spread > 1f ? spread / wasSpread : 1f;
        double turned = fingers > 1 && turns ? angle - wasAngle : 0.0;
        // The short way round.
        turned -= 360.0 * Math.rint(turned / 360.0);
        reporter.report(
                CHANGED, x / density, y / density, (x - wasX) / density, (y - wasY) / density,
                scaleBy, (float) turned, 0f, 0f);
    }

    /** Reads where the fingers are, without the one at {@code lifted}. */
    private void look(MotionEvent e, int lifted) {
        fingers = 0;
        float sumX = 0f;
        float sumY = 0f;
        float firstX = 0f;
        float firstY = 0f;
        float lastX = 0f;
        float lastY = 0f;
        for (int i = 0; i < e.getPointerCount(); i++) {
            if (i == lifted) {
                continue;
            }
            // The event is in the space of the view, which moves with it.
            point[0] = e.getX(i);
            point[1] = e.getY(i);
            view.getMatrix().mapPoints(point);
            if (fingers == 0) {
                firstX = point[0];
                firstY = point[1];
            } else if (fingers == 1) {
                lastX = point[0];
                lastY = point[1];
            }
            sumX += point[0];
            sumY += point[1];
            fingers++;
        }
        if (fingers == 0) {
            return;
        }
        x = sumX / fingers - view.getWidth() / 2f;
        y = sumY / fingers - view.getHeight() / 2f;
        spread = fingers > 1 ? (float) Math.hypot(lastX - firstX, lastY - firstY) : 0f;
        angle = fingers > 1 ? Math.toDegrees(Math.atan2(lastY - firstY, lastX - firstX)) : 0.0;
    }

    private boolean isZoomedIn() {
        return view.getScaleX() > ZOOMED_IN;
    }

    private void keepFromPage(boolean keep) {
        if (view.getParent() != null) {
            view.getParent().requestDisallowInterceptTouchEvent(keep);
        }
    }

    /** A picture that is fitted into its view leaves bars beside it, and those are not to be dragged into sight. */
    private void tellWhatItShows() {
        float aspect = 0f;
        if (view instanceof ImageView && ((ImageView) view).getScaleType() == ImageView.ScaleType.FIT_CENTER) {
            Drawable picture = ((ImageView) view).getDrawable();
            if (picture != null && picture.getIntrinsicWidth() > 0 && picture.getIntrinsicHeight() > 0) {
                aspect = (float) picture.getIntrinsicWidth() / picture.getIntrinsicHeight();
            }
        }
        reporter.report(SHOWS, aspect, 0f, 0f, 0f, 1f, 0f, 0f, 0f);
    }

    /** The view, or the nearest box around it, that hears taps. */
    private View wants() {
        View at = view;
        while (at != null && !at.hasOnClickListeners()) {
            at = at.getParent() instanceof View ? (View) at.getParent() : null;
        }
        return at;
    }

    private boolean click() {
        View at = wants();
        return at != null && at.performClick();
    }

    /** Offers a screen reader what fingers do. */
    void offer(AccessibilityNodeInfo info) {
        info.addAction(new AccessibilityNodeInfo.AccessibilityAction(ACTION_CLOSER, closer));
        info.addAction(new AccessibilityNodeInfo.AccessibilityAction(ACTION_FURTHER, further));
    }

    /** Whether the action was one of {@link #offer}. */
    boolean act(int action) {
        if (action != ACTION_CLOSER && action != ACTION_FURTHER) {
            return false;
        }
        tellWhatItShows();
        reporter.report(action == ACTION_CLOSER ? CLOSER : FURTHER, 0f, 0f, 0f, 0f, 1f, 0f, 0f, 0f);
        return true;
    }

    @Override
    public boolean onDoubleTap(MotionEvent e) {
        // Its point is in the space of the parent already.
        x = e.getX() - view.getWidth() / 2f;
        y = e.getY() - view.getHeight() / 2f;
        tellWhatItShows();
        reporter.report(DOUBLE_TAP, x / density, y / density, 0f, 0f, 1f, 0f, 0f, 0f);
        return true;
    }

    @Override
    public boolean onSingleTapConfirmed(MotionEvent e) {
        return click();
    }

    @Override
    public boolean onSingleTapUp(MotionEvent e) {
        // With a double tap it is not known yet that this one is all.
        return !doubleTap && click();
    }

    @Override
    public void onLongPress(MotionEvent e) {
        if (!active) {
            view.performLongClick();
        }
    }
}
