package dev.scion.runner;

import android.content.Context;
import android.content.res.ColorStateList;
import android.graphics.drawable.GradientDrawable;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.widget.EditText;
import android.widget.ImageView;
import android.widget.SearchView;

/**
 * The platform's search field, for a text field tagged {@link ScionChrome#SEARCH}. It brings its own magnifier and
 * clear button. What Rust says about the field's text goes to {@link #field}, the {@code EditText} inside it.
 */
final class ScionSearch extends SearchView {
    /** {@code null} if this phone's search view has no such field, and then it is of no use here. */
    final EditText field;
    /** See {@code ScionFrameLayout.ghost}. */
    boolean ghost;

    ScionSearch(Context context) {
        super(context);
        setIconifiedByDefault(false);
        setMaxWidth(Integer.MAX_VALUE);
        // The field inside has an id of the platform's, by which its text would go into the saved state.
        setSaveEnabled(false);
        setSaveFromParentEnabled(false);
        field = strip(this);
        if (field != null) {
            field.setSaveEnabled(false);
            field.setMinWidth(0);
            // The platform gives it 36 dp, and large type is higher than that.
            ViewGroup.LayoutParams size = field.getLayoutParams();
            size.height = ViewGroup.LayoutParams.MATCH_PARENT;
            field.setLayoutParams(size);
        }
    }

    /** Takes away the theme's line under the text, and returns the field. */
    private static EditText strip(ViewGroup group) {
        EditText found = null;
        for (int i = 0; i < group.getChildCount(); i++) {
            View child = group.getChildAt(i);
            if (child instanceof EditText) {
                found = (EditText) child;
            } else if (child instanceof ViewGroup) {
                child.setBackground(null);
                EditText inside = strip((ViewGroup) child);
                found = inside != null ? inside : found;
            }
        }
        return found;
    }

    /** Has the symbols follow the colour of the text, and the field too unless the app gave it a background. */
    void ink(int argb, boolean painted) {
        tint(this, ColorStateList.valueOf(argb & 0xFFFFFF | 0xB3000000));
        if (!painted) {
            GradientDrawable pill = new GradientDrawable();
            pill.setColor(argb & 0xFFFFFF | 0x14000000);
            // More than half of any height, which Android takes for half.
            pill.setCornerRadius(10_000f);
            setBackground(pill);
        }
    }

    private static void tint(ViewGroup group, ColorStateList color) {
        for (int i = 0; i < group.getChildCount(); i++) {
            View child = group.getChildAt(i);
            if (child instanceof ImageView) {
                ((ImageView) child).setImageTintList(color);
            } else if (child instanceof ViewGroup) {
                tint((ViewGroup) child, color);
            }
        }
    }

    @Override
    public boolean dispatchTouchEvent(MotionEvent event) {
        return !ghost && super.dispatchTouchEvent(event);
    }
}
