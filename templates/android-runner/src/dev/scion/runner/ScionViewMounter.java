package dev.scion.runner;

import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.os.Build;
import android.text.Editable;
import android.text.Layout;
import android.text.StaticLayout;
import android.text.TextPaint;
import android.text.TextWatcher;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.SurfaceView;
import android.view.View;
import android.view.ViewGroup;
import android.widget.Button;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.ScrollView;
import android.widget.TextView;
import java.util.HashMap;

/**
 * Unpacks Project Scion's 3-buffer packed-array JNI batch directly onto authentic Android views
 * in one single JNI call per frame, and provides {@link StaticLayout} text measurement.
 */
public final class ScionViewMounter {
    private static final int OP_CREATE_VIEW = 1;
    private static final int OP_DESTROY_VIEW = 2;
    private static final int OP_ATTACH_CHILD = 3;
    private static final int OP_DETACH_CHILD = 4;
    private static final int OP_SET_FRAME = 5;
    private static final int OP_SET_CONTENT_SIZE = 6;
    private static final int OP_SET_TEXT = 7;
    private static final int OP_SET_TEXT_STYLE = 8;
    private static final int OP_SET_BACKGROUND = 9;
    private static final int OP_SET_VISIBILITY = 10;
    private static final int OP_BIND_EVENT = 11;

    private static final int KIND_SCREEN = 0;
    private static final int KIND_VIEW = 1;
    private static final int KIND_TEXT = 2;
    private static final int KIND_BUTTON = 3;
    private static final int KIND_TEXT_INPUT = 4;
    private static final int KIND_SCROLL_VIEW = 5;
    private static final int KIND_LAZY_LIST = 6;
    private static final int KIND_METAL_SURFACE = 7;

    private static final int EVENT_TAP = 0;
    private static final int EVENT_TEXT_CHANGED = 1;

    private final ScionActivity activity;
    private final FrameLayout rootContainer;
    private final HashMap<Long, View> views = new HashMap<>();
    private final HashMap<Long, ViewGroup> childHosts = new HashMap<>();
    private final HashMap<Long, TextWatcher> textWatchers = new HashMap<>();
    private final TextPaint measurePaint = new TextPaint(TextPaint.ANTI_ALIAS_FLAG);

    private float density;
    private float fontScale;
    private boolean updatingTextFromRust = false;

    public ScionViewMounter(
            ScionActivity activity, FrameLayout rootContainer, float density, float fontScale) {
        this.activity = activity;
        this.rootContainer = rootContainer;
        this.density = Math.max(density, 1f);
        this.fontScale = fontScale > 0f ? fontScale : 1f;
    }

    public void updateMetrics(float density, float fontScale) {
        this.density = Math.max(density, 1f);
        this.fontScale = fontScale > 0f ? fontScale : 1f;
    }

    private static long unpackId(int hi, int lo) {
        return (((long) hi) << 32) | (lo & 0xFFFFFFFFL);
    }

    private static int rgbaToArgb(int rgba) {
        return ((rgba & 0xFF) << 24) | ((rgba >>> 8) & 0x00FFFFFF);
    }

    private int dpToPx(float dp) {
        return Math.round(dp * density);
    }

    private static Typeface typefaceForWeight(int weight) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            int clamped = Math.max(100, Math.min(900, weight));
            return Typeface.create(Typeface.DEFAULT, clamped, false);
        }
        return weight >= 600 ? Typeface.DEFAULT_BOLD : Typeface.DEFAULT;
    }

    /**
     * Native text leaf measurement called by Rust's {@code AndroidTextMeasurer} during {@code
     * taffy} layout computation.
     *
     * @param text UTF-8 text string to measure.
     * @param scaledFontSizeSp Font size already scaled by {@code viewport.font_scale}.
     * @param weight Numeric CSS font weight ({@code 100..=900}).
     * @param maxWidthDp Optional wrap width in dp, or {@code < 0} for unbounded.
     * @return Packed {@code (widthDp << 32) | heightDp} float bits.
     */
    public long measureText(
            String text, float scaledFontSizeSp, int weight, float maxWidthDp) {
        String sample = (text == null || text.isEmpty()) ? " " : text;
        measurePaint.setTextSize(Math.max(1f, scaledFontSizeSp) * density);
        measurePaint.setTypeface(typefaceForWeight(weight));

        int widthLimitPx;
        if (maxWidthDp >= 0f && Float.isFinite(maxWidthDp)) {
            widthLimitPx = Math.max(1, (int) Math.ceil(maxWidthDp * density));
        } else {
            widthLimitPx = Math.max(1, (int) Math.ceil(Layout.getDesiredWidth(sample, measurePaint)));
        }

        StaticLayout layout =
                StaticLayout.Builder.obtain(sample, 0, sample.length(), measurePaint, widthLimitPx)
                        .setAlignment(Layout.Alignment.ALIGN_NORMAL)
                        .setIncludePad(false)
                        .build();

        float maxLinePx = 0f;
        int lineCount = layout.getLineCount();
        for (int i = 0; i < lineCount; i++) {
            maxLinePx = Math.max(maxLinePx, layout.getLineWidth(i));
        }

        float widthDp = (text == null || text.isEmpty()) ? 0f : (float) Math.ceil(maxLinePx / density);
        if (maxWidthDp >= 0f && Float.isFinite(maxWidthDp)) {
            widthDp = Math.min(widthDp, maxWidthDp);
        }
        float heightDp = (float) Math.ceil(layout.getHeight() / density);

        long wBits = Float.floatToRawIntBits(Math.max(0f, widthDp)) & 0xFFFFFFFFL;
        long hBits = Float.floatToRawIntBits(Math.max(0f, heightDp)) & 0xFFFFFFFFL;
        return (wBits << 32) | hBits;
    }

    /**
     * Applies an entire frame's packed {@code MutationOp} delta in a single JNI crossing.
     */
    public void applyBatch(int[] opcodes, float[] floats, String[] strings) {
        if (opcodes == null || opcodes.length == 0) {
            return;
        }
        int oi = 0;
        int fi = 0;

        while (oi < opcodes.length) {
            int op = opcodes[oi++];
            switch (op) {
                case OP_CREATE_VIEW: {
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    int kind = opcodes[oi++];
                    createView(id, kind);
                    break;
                }
                case OP_DESTROY_VIEW: {
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    destroyView(id);
                    break;
                }
                case OP_ATTACH_CHILD: {
                    long parentId = unpackId(opcodes[oi++], opcodes[oi++]);
                    long childId = unpackId(opcodes[oi++], opcodes[oi++]);
                    int index = opcodes[oi++];
                    attachChild(parentId, childId, index);
                    break;
                }
                case OP_DETACH_CHILD: {
                    long parentId = unpackId(opcodes[oi++], opcodes[oi++]);
                    long childId = unpackId(opcodes[oi++], opcodes[oi++]);
                    detachChild(parentId, childId);
                    break;
                }
                case OP_SET_FRAME: {
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    float x = floats[fi++];
                    float y = floats[fi++];
                    float w = floats[fi++];
                    float h = floats[fi++];
                    setFrame(id, x, y, w, h);
                    break;
                }
                case OP_SET_CONTENT_SIZE: {
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    float w = floats[fi++];
                    float h = floats[fi++];
                    setContentSize(id, w, h);
                    break;
                }
                case OP_SET_TEXT: {
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    int strIdx = opcodes[oi++];
                    String text = (strings != null && strIdx >= 0 && strIdx < strings.length)
                            ? strings[strIdx]
                            : "";
                    setText(id, text);
                    break;
                }
                case OP_SET_TEXT_STYLE: {
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    int weight = opcodes[oi++];
                    int colorRgba = opcodes[oi++];
                    float fontSize = floats[fi++];
                    setTextStyle(id, fontSize, weight, colorRgba);
                    break;
                }
                case OP_SET_BACKGROUND: {
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    int colorRgba = opcodes[oi++];
                    int borderRgba = opcodes[oi++];
                    float cornerRadius = floats[fi++];
                    float borderWidth = floats[fi++];
                    setBackground(id, colorRgba, cornerRadius, borderWidth, borderRgba);
                    break;
                }
                case OP_SET_VISIBILITY: {
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    boolean hidden = opcodes[oi++] != 0;
                    float opacity = floats[fi++];
                    setVisibility(id, hidden, opacity);
                    break;
                }
                case OP_BIND_EVENT: {
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    int eventKind = opcodes[oi++];
                    long handlerId = unpackId(opcodes[oi++], opcodes[oi++]);
                    bindEvent(id, eventKind, handlerId);
                    break;
                }
                default:
                    throw new IllegalStateException("Unknown Scion opcode: " + op);
            }
        }
    }

    private void createView(long id, int kind) {
        View view;
        switch (kind) {
            case KIND_SCREEN:
            case KIND_VIEW: {
                FrameLayout frame = new FrameLayout(activity);
                frame.setClipChildren(false);
                frame.setClipToPadding(false);
                childHosts.put(id, frame);
                view = frame;
                if (kind == KIND_SCREEN) {
                    rootContainer.addView(
                            frame,
                            new FrameLayout.LayoutParams(
                                    ViewGroup.LayoutParams.MATCH_PARENT,
                                    ViewGroup.LayoutParams.MATCH_PARENT));
                }
                break;
            }
            case KIND_TEXT: {
                TextView tv = new TextView(activity);
                tv.setIncludeFontPadding(false);
                view = tv;
                break;
            }
            case KIND_BUTTON: {
                Button btn = new Button(activity);
                btn.setAllCaps(false);
                btn.setGravity(Gravity.CENTER);
                btn.setPadding(0, 0, 0, 0);
                btn.setMinWidth(0);
                btn.setMinimumWidth(0);
                btn.setMinHeight(0);
                btn.setMinimumHeight(0);
                btn.setStateListAnimator(null);
                view = btn;
                break;
            }
            case KIND_TEXT_INPUT: {
                EditText edit = new EditText(activity);
                edit.setSingleLine(true);
                edit.setGravity(Gravity.CENTER_VERTICAL);
                int padH = dpToPx(12f);
                edit.setPadding(padH, 0, padH, 0);
                view = edit;
                break;
            }
            case KIND_SCROLL_VIEW:
            case KIND_LAZY_LIST: {
                ScrollView scroll = new ScrollView(activity);
                scroll.setFillViewport(false);
                FrameLayout content = new FrameLayout(activity);
                content.setClipChildren(false);
                scroll.addView(
                        content,
                        new FrameLayout.LayoutParams(
                                ViewGroup.LayoutParams.MATCH_PARENT,
                                ViewGroup.LayoutParams.WRAP_CONTENT));
                childHosts.put(id, content);
                view = scroll;
                break;
            }
            case KIND_METAL_SURFACE: {
                view = new SurfaceView(activity);
                break;
            }
            default: {
                FrameLayout fallback = new FrameLayout(activity);
                childHosts.put(id, fallback);
                view = fallback;
                break;
            }
        }
        views.put(id, view);
    }

    private void destroyView(long id) {
        View view = views.remove(id);
        childHosts.remove(id);
        textWatchers.remove(id);
        if (view != null && view.getParent() instanceof ViewGroup) {
            ((ViewGroup) view.getParent()).removeView(view);
        }
    }

    private void attachChild(long parentId, long childId, int index) {
        ViewGroup host = childHosts.get(parentId);
        View child = views.get(childId);
        if (host == null || child == null) {
            return;
        }
        if (child.getParent() instanceof ViewGroup) {
            ((ViewGroup) child.getParent()).removeView(child);
        }
        int clampedIndex = Math.max(0, Math.min(index, host.getChildCount()));
        if (child.getLayoutParams() == null) {
            child.setLayoutParams(new FrameLayout.LayoutParams(0, 0, Gravity.TOP | Gravity.START));
        }
        host.addView(child, clampedIndex);
    }

    private void detachChild(long parentId, long childId) {
        ViewGroup host = childHosts.get(parentId);
        View child = views.get(childId);
        if (host != null && child != null && child.getParent() == host) {
            host.removeView(child);
        }
    }

    private void setFrame(long id, float xDp, float yDp, float wDp, float hDp) {
        View view = views.get(id);
        if (view == null) {
            return;
        }
        int wPx = Math.max(0, dpToPx(wDp));
        int hPx = Math.max(0, dpToPx(hDp));
        int xPx = dpToPx(xDp);
        int yPx = dpToPx(yDp);

        FrameLayout.LayoutParams lp = new FrameLayout.LayoutParams(wPx, hPx, Gravity.TOP | Gravity.START);
        lp.leftMargin = xPx;
        lp.topMargin = yPx;
        view.setLayoutParams(lp);
    }

    private void setContentSize(long id, float wDp, float hDp) {
        ViewGroup content = childHosts.get(id);
        if (content == null) {
            return;
        }
        int wPx = Math.max(0, dpToPx(wDp));
        int hPx = Math.max(0, dpToPx(hDp));
        FrameLayout.LayoutParams lp = new FrameLayout.LayoutParams(wPx, hPx, Gravity.TOP | Gravity.START);
        content.setLayoutParams(lp);
    }

    private void setText(long id, String text) {
        View view = views.get(id);
        if (!(view instanceof TextView)) {
            return;
        }
        TextView tv = (TextView) view;
        CharSequence current = tv.getText();
        if (current != null && current.toString().equals(text)) {
            return;
        }
        updatingTextFromRust = true;
        try {
            tv.setText(text);
            if (tv instanceof EditText) {
                ((EditText) tv).setSelection(text.length());
            }
        } finally {
            updatingTextFromRust = false;
        }
    }

    private void setTextStyle(long id, float fontSize, int weight, int colorRgba) {
        View view = views.get(id);
        if (!(view instanceof TextView)) {
            return;
        }
        TextView tv = (TextView) view;
        tv.setTextSize(TypedValue.COMPLEX_UNIT_DIP, Math.max(1f, fontSize * fontScale));
        tv.setTextColor(rgbaToArgb(colorRgba));
        tv.setTypeface(typefaceForWeight(weight));
    }

    private void setBackground(
            long id, int colorRgba, float cornerRadiusDp, float borderWidthDp, int borderRgba) {
        View view = views.get(id);
        if (view == null) {
            return;
        }
        GradientDrawable drawable = new GradientDrawable();
        drawable.setShape(GradientDrawable.RECTANGLE);
        drawable.setColor(rgbaToArgb(colorRgba));
        if (cornerRadiusDp > 0f) {
            drawable.setCornerRadius(cornerRadiusDp * density);
        }
        if (borderWidthDp > 0f) {
            drawable.setStroke(Math.max(1, dpToPx(borderWidthDp)), rgbaToArgb(borderRgba));
        }
        view.setBackground(drawable);
        view.setClipToOutline(cornerRadiusDp > 0f);
    }

    private void setVisibility(long id, boolean hidden, float opacity) {
        View view = views.get(id);
        if (view == null) {
            return;
        }
        view.setVisibility(hidden ? View.INVISIBLE : View.VISIBLE);
        view.setAlpha(Math.max(0f, Math.min(1f, opacity)));
    }

    private void bindEvent(long id, int eventKind, long handlerId) {
        View view = views.get(id);
        if (view == null) {
            return;
        }
        if (eventKind == EVENT_TAP) {
            view.setClickable(true);
            view.setOnClickListener(v -> activity.dispatchClick(handlerId));
        } else if (eventKind == EVENT_TEXT_CHANGED && view instanceof EditText) {
            EditText edit = (EditText) view;
            TextWatcher old = textWatchers.remove(id);
            if (old != null) {
                edit.removeTextChangedListener(old);
            }
            TextWatcher watcher =
                    new TextWatcher() {
                        @Override
                        public void beforeTextChanged(CharSequence s, int start, int count, int after) {}

                        @Override
                        public void onTextChanged(CharSequence s, int start, int before, int count) {}

                        @Override
                        public void afterTextChanged(Editable s) {
                            if (!updatingTextFromRust && s != null) {
                                activity.dispatchText(handlerId, s.toString());
                            }
                        }
                    };
            edit.addTextChangedListener(watcher);
            textWatchers.put(id, watcher);
        }
    }
}
