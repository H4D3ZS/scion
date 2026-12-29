package dev.scion.runner;

import android.graphics.Rect;
import android.graphics.Region;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.accessibility.AccessibilityNodeInfo.TouchDelegateInfo;
import android.view.TouchDelegate;
import java.util.LinkedHashMap;

/**
 * Lets a finger hit the controls in one container that are smaller than it. A touch that lands beside
 * such a control, and that nothing else in the container takes, is the control's.
 *
 * <p>Rust frames every view, and no frame is changed for this: a view that grew would cover its
 * neighbours, and Rust would not know. It is what {@code pointInside:} does for a switch on iOS. The
 * room ends at the edge of the container, as it does there.
 */
final class ScionTouchRoom extends TouchDelegate {
    /** What Android asks a control to offer, in dp. */
    static final float FINGER = 48f;

    /** Tells which children are such controls. */
    interface Small {
        boolean is(View child);
    }

    private final ViewGroup around;
    private final Small small;
    /** What the finger that is down belongs to. */
    private View held;

    private ScionTouchRoom(ViewGroup around, Small small) {
        super(new Rect(), around);
        this.around = around;
        this.small = small;
    }

    /** Makes room in {@code around} for every child that {@code small} names, now or later. */
    static void make(ViewGroup around, Small small) {
        if (!(around.getTouchDelegate() instanceof ScionTouchRoom)) {
            around.setTouchDelegate(new ScionTouchRoom(around, small));
        }
    }

    @Override
    public boolean onTouchEvent(MotionEvent event) {
        int action = event.getActionMasked();
        if (action == MotionEvent.ACTION_DOWN) {
            held = at(event.getX(), event.getY());
        }
        View target = held;
        if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) {
            held = null;
        }
        return target != null && pass(target, event, false);
    }

    /** The same for a finger that explores with TalkBack, from Android 10 on. */
    @Override
    public boolean onTouchExplorationHoverEvent(MotionEvent event) {
        int action = event.getActionMasked();
        View target = at(event.getX(), event.getY());
        if (held != null && held != target) {
            event.setAction(MotionEvent.ACTION_HOVER_EXIT);
            pass(held, event, true);
            event.setAction(action);
        }
        boolean entered = target != held && action == MotionEvent.ACTION_HOVER_MOVE;
        held = action == MotionEvent.ACTION_HOVER_EXIT ? null : target;
        if (target == null) {
            return false;
        }
        if (entered) {
            event.setAction(MotionEvent.ACTION_HOVER_ENTER);
        }
        boolean taken = pass(target, event, true);
        event.setAction(action);
        return taken;
    }

    @Override
    public TouchDelegateInfo getTouchDelegateInfo() {
        LinkedHashMap<Region, View> rooms = new LinkedHashMap<>();
        for (int i = 0; i < around.getChildCount(); i++) {
            View child = around.getChildAt(i);
            if (takes(child)) {
                int x = Math.round(room(child.getWidth()));
                int y = Math.round(room(child.getHeight()));
                int left = Math.round(child.getX());
                int top = Math.round(child.getY());
                rooms.put(new Region(left - x, top - y, left + child.getWidth() + x, top + child.getHeight() + y), child);
            }
        }
        // The platform refuses an empty one.
        return rooms.isEmpty() ? super.getTouchDelegateInfo() : new TouchDelegateInfo(rooms);
    }

    private View at(float x, float y) {
        // The last one is on top.
        for (int i = around.getChildCount() - 1; i >= 0; i--) {
            View child = around.getChildAt(i);
            if (takes(child) && reaches(child, x, y)) {
                return child;
            }
        }
        return null;
    }

    private boolean takes(View child) {
        return child.getVisibility() == View.VISIBLE && small.is(child);
    }

    private boolean reaches(View child, float x, float y) {
        return within(x - child.getX(), child.getWidth()) && within(y - child.getY(), child.getHeight());
    }

    private boolean within(float at, int side) {
        return at >= -room(side) && at < side + room(side);
    }

    /** What is missing on both ends of a side this long. */
    private float room(int side) {
        return Math.max(0f, (FINGER * around.getResources().getDisplayMetrics().density - side) / 2f);
    }

    /**
     * Hands {@code event} on in the target's own space: at the nearest point inside it, or where it is
     * once the finger has left the room, which lets the control go as it always does.
     */
    private boolean pass(View target, MotionEvent event, boolean hover) {
        float x = event.getX();
        float y = event.getY();
        boolean near = reaches(target, x, y);
        float inX = x - target.getX();
        float inY = y - target.getY();
        event.setLocation(near ? inside(inX, target.getWidth()) : inX, near ? inside(inY, target.getHeight()) : inY);
        boolean taken = hover ? target.dispatchGenericMotionEvent(event) : target.dispatchTouchEvent(event);
        event.setLocation(x, y);
        return taken;
    }

    private static float inside(float at, int side) {
        return Math.max(0f, Math.min(at, side - 1f));
    }
}
