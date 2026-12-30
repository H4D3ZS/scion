package dev.scion.runner;

import android.view.GestureDetector;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewConfiguration;

/**
 * Pure reporter for the fingers on a node with {@code .on_zoom_motion(..)}.
 *
 * <p>It says how far the point between them moved, how much further apart they are and how far they
 * turned since it last said so, and where a double tap was. What the view does about it is decided
 * in Rust, for iOS and Android alike. Points are measured from the middle of the place the view was
 * laid out in, in the space of its parent, so that they do not grow and turn with the view.
 *
 * <p>One finger belongs to the page as long as the view is not zoomed in.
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

    /** A view that is this much larger than laid out is zoomed in. */
    private static final float ZOOMED_IN = 1.01f;

    private final View view;
    private final boolean turns;
    private final float density;
    private final int slop;
    private final Reporter reporter;
    /** Null without a double tap: the view then handles its taps itself. */
    private final GestureDetector taps;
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

    ScionZoom(View view, boolean turns, boolean doubleTap, float density, Reporter reporter) {
        this.view = view;
        this.turns = turns;
        this.density = density;
        this.reporter = reporter;
        this.slop = ViewConfiguration.get(view.getContext()).getScaledTouchSlop();
        this.taps = doubleTap ? new GestureDetector(view.getContext(), this) : null;
    }

    @Override
    public boolean onTouch(View v, MotionEvent e) {
        boolean tapped = taps != null && taps.onTouchEvent(e);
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
                passOn(e);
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
                        passOn(e);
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
                } else if (!tapped) {
                    passOn(e);
                }
                active = false;
                keepFromPage(false);
                return true;
            default:
                return active;
        }
    }

    private void begin(MotionEvent e) {
        active = true;
        keepFromPage(true);
        if (taps == null) {
            // Neither a tap nor a long press any more.
            MotionEvent cancel = MotionEvent.obtain(e);
            cancel.setAction(MotionEvent.ACTION_CANCEL);
            view.onTouchEvent(cancel);
            cancel.recycle();
        }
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

    /** Lets the view have its taps, where no double tap has to be told from one. */
    private void passOn(MotionEvent e) {
        if (taps == null) {
            view.onTouchEvent(e);
        }
    }

    @Override
    public boolean onDoubleTap(MotionEvent e) {
        look(e, -1);
        reporter.report(DOUBLE_TAP, x / density, y / density, 0f, 0f, 1f, 0f, 0f, 0f);
        return true;
    }

    @Override
    public boolean onSingleTapConfirmed(MotionEvent e) {
        return view.performClick();
    }

    @Override
    public void onLongPress(MotionEvent e) {
        if (!active) {
            view.performLongClick();
        }
    }
}
