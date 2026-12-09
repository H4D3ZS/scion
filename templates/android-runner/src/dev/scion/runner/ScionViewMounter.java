package dev.scion.runner;

import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Color;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.os.Build;
import android.text.Editable;
import android.text.InputType;
import android.text.Layout;
import android.text.StaticLayout;
import android.text.TextPaint;
import android.text.TextWatcher;
import android.util.Base64;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.SurfaceView;
import android.view.View;
import android.view.ViewGroup;
import android.view.animation.DecelerateInterpolator;
import android.view.animation.OvershootInterpolator;
import android.widget.Button;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.ScrollView;
import android.widget.TextView;
import java.io.InputStream;
import java.util.ArrayDeque;
import java.util.HashMap;

/**
 * Unpacks Project Scion's 3-buffer packed-array JNI batch directly onto authentic Android views
 * in one single JNI call per frame, supporting native {@link ImageView}, 120fps {@code
 * ViewPropertyAnimator} transitions, TalkBack accessibility labels, {@code LazyList} template view
 * pooling, native sheet overlays, and {@link StaticLayout} text measurement.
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
    private static final int OP_SET_IMAGE = 12;
    private static final int OP_SET_ACCESSIBILITY = 13;
    private static final int OP_BIND_LIST_TEMPLATE = 14;
    private static final int OP_UPDATE_LIST_ITEM = 15;
    private static final int OP_PUSH_ROUTE = 16;
    private static final int OP_POP_ROUTE = 17;
    private static final int OP_PRESENT_SHEET = 18;
    private static final int OP_DISMISS_SHEET = 19;

    private static final int KIND_SCREEN = 0;
    private static final int KIND_VIEW = 1;
    private static final int KIND_TEXT = 2;
    private static final int KIND_BUTTON = 3;
    private static final int KIND_TEXT_INPUT = 4;
    private static final int KIND_SCROLL_VIEW = 5;
    private static final int KIND_LAZY_LIST = 6;
    private static final int KIND_METAL_SURFACE = 7;
    private static final int KIND_IMAGE = 8;

    private static final int EVENT_TAP = 0;
    private static final int EVENT_TEXT_CHANGED = 1;

    private final ScionActivity activity;
    private final FrameLayout rootContainer;
    private final HashMap<Long, View> views = new HashMap<>();
    private final HashMap<Long, ViewGroup> childHosts = new HashMap<>();
    private final HashMap<Long, TextWatcher> textWatchers = new HashMap<>();
    private final HashMap<Integer, ArrayDeque<View>> templatePools = new HashMap<>();
    private final HashMap<Long, HashMap<Integer, View>> boundListSlots = new HashMap<>();
    private final ArrayDeque<String> routeStack = new ArrayDeque<>();
    private final TextPaint measurePaint = new TextPaint(TextPaint.ANTI_ALIAS_FLAG);

    private FrameLayout activeSheetOverlay = null;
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

    /** Handles Android system back gesture/button by dismissing active sheets or popping routes. */
    public boolean handleBackPress() {
        if (activeSheetOverlay != null) {
            dismissSheet(true);
            return true;
        }
        if (!routeStack.isEmpty()) {
            popRoute(true);
            return true;
        }
        return false;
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

    private static String safeString(String[] strings, int index) {
        return (strings != null && index >= 0 && index < strings.length) ? strings[index] : "";
    }

    /** Native text leaf measurement called by Rust's {@code AndroidTextMeasurer}. */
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

    /** Applies an entire frame's packed {@code MutationOp} delta in a single JNI crossing. */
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
                    int transitionMode = opcodes[oi++];
                    int durationMs = opcodes[oi++];
                    float damping = 0.85f;
                    if (transitionMode == 2) {
                        damping = floats[fi++];
                        fi++; // spring response
                    }
                    setFrame(id, x, y, w, h, transitionMode, durationMs, damping);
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
                    String text = safeString(strings, opcodes[oi++]);
                    setText(id, text);
                    break;
                }
                case OP_SET_TEXT_STYLE: {
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    int weight = opcodes[oi++];
                    int colorRgba = opcodes[oi++];
                    // Rust packs the interned font-family index (-1 = none) after the color.
                    int familyIdx = opcodes[oi++];
                    String family = familyIdx >= 0 ? safeString(strings, familyIdx) : null;
                    float fontSize = floats[fi++];
                    setTextStyle(id, fontSize, weight, colorRgba, family);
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
                    int transitionMode = opcodes[oi++];
                    int durationMs = opcodes[oi++];
                    float damping = 0.85f;
                    if (transitionMode == 2) {
                        damping = floats[fi++];
                        fi++; // spring response
                    }
                    setVisibility(id, hidden, opacity, transitionMode, durationMs, damping);
                    break;
                }
                case OP_BIND_EVENT: {
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    int eventKind = opcodes[oi++];
                    long handlerId = unpackId(opcodes[oi++], opcodes[oi++]);
                    bindEvent(id, eventKind, handlerId);
                    break;
                }
                case OP_SET_IMAGE: {
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    int srcKind = opcodes[oi++];
                    String payload = safeString(strings, opcodes[oi++]);
                    int contentMode = opcodes[oi++];
                    setImage(id, srcKind, payload, contentMode);
                    break;
                }
                case OP_SET_ACCESSIBILITY: {
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    boolean hasLabel = opcodes[oi++] != 0;
                    int labelIdx = opcodes[oi++];
                    int roleCode = opcodes[oi++];
                    String label = hasLabel ? safeString(strings, labelIdx) : null;
                    setAccessibility(id, label, roleCode);
                    break;
                }
                case OP_BIND_LIST_TEMPLATE: {
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    int templateId = opcodes[oi++];
                    int itemCount = opcodes[oi++];
                    bindListTemplate(id, templateId, itemCount);
                    break;
                }
                case OP_UPDATE_LIST_ITEM: {
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    int templateId = opcodes[oi++];
                    int slotIndex = opcodes[oi++];
                    int itemIndex = opcodes[oi++];
                    updateListItem(id, templateId, slotIndex, itemIndex);
                    break;
                }
                case OP_PUSH_ROUTE: {
                    String routeId = safeString(strings, opcodes[oi++]);
                    boolean hasTitle = opcodes[oi++] != 0;
                    int titleIdx = opcodes[oi++];
                    boolean animated = opcodes[oi++] != 0;
                    String title = hasTitle ? safeString(strings, titleIdx) : null;
                    pushRoute(routeId, title, animated);
                    break;
                }
                case OP_POP_ROUTE: {
                    boolean animated = opcodes[oi++] != 0;
                    popRoute(animated);
                    break;
                }
                case OP_PRESENT_SHEET: {
                    String sheetId = safeString(strings, opcodes[oi++]);
                    boolean animated = opcodes[oi++] != 0;
                    int detentCount = opcodes[oi++];
                    float primaryDetent = 0.55f;
                    for (int d = 0; d < detentCount; d++) {
                        float val = floats[fi++];
                        if (d == 0) {
                            primaryDetent = val;
                        }
                    }
                    presentSheet(sheetId, primaryDetent, animated);
                    break;
                }
                case OP_DISMISS_SHEET: {
                    boolean animated = opcodes[oi++] != 0;
                    dismissSheet(animated);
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
            case KIND_IMAGE: {
                ImageView img = new ImageView(activity);
                img.setScaleType(ImageView.ScaleType.CENTER_CROP);
                view = img;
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
        boundListSlots.remove(id);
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

    private void setFrame(
            long id,
            float xDp,
            float yDp,
            float wDp,
            float hDp,
            int transitionMode,
            int durationMs,
            float damping) {
        View view = views.get(id);
        if (view == null) {
            return;
        }
        int wPx = Math.max(0, dpToPx(wDp));
        int hPx = Math.max(0, dpToPx(hDp));
        int xPx = dpToPx(xDp);
        int yPx = dpToPx(yDp);

        int prevX = 0;
        int prevY = 0;
        boolean hadPrev = false;
        if (view.getLayoutParams() instanceof FrameLayout.LayoutParams) {
            FrameLayout.LayoutParams prev = (FrameLayout.LayoutParams) view.getLayoutParams();
            prevX = prev.leftMargin;
            prevY = prev.topMargin;
            hadPrev = prev.width > 0 || prev.height > 0;
        }

        FrameLayout.LayoutParams lp =
                new FrameLayout.LayoutParams(wPx, hPx, Gravity.TOP | Gravity.START);
        lp.leftMargin = xPx;
        lp.topMargin = yPx;
        view.setLayoutParams(lp);

        if (transitionMode != 0 && durationMs > 0 && hadPrev && (prevX != xPx || prevY != yPx)) {
            view.animate().cancel();
            view.setTranslationX(prevX - xPx);
            view.setTranslationY(prevY - yPx);
            view.animate()
                    .translationX(0f)
                    .translationY(0f)
                    .setDuration(durationMs)
                    .setInterpolator(
                            transitionMode == 2
                                    ? new OvershootInterpolator(Math.max(0.2f, 1.4f - damping))
                                    : new DecelerateInterpolator())
                    .start();
        }
    }

    private void setContentSize(long id, float wDp, float hDp) {
        ViewGroup content = childHosts.get(id);
        if (content == null) {
            return;
        }
        int wPx = Math.max(0, dpToPx(wDp));
        int hPx = Math.max(0, dpToPx(hDp));
        FrameLayout.LayoutParams lp =
                new FrameLayout.LayoutParams(wPx, hPx, Gravity.TOP | Gravity.START);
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

    private void setTextStyle(long id, float fontSize, int weight, int colorRgba, String family) {
        View view = views.get(id);
        if (!(view instanceof TextView)) {
            return;
        }
        TextView tv = (TextView) view;
        // `scion:` families are a text-traits list shared with scion-layout:
        // tnum (tabular numerals), cap=<x> (Dynamic Type cap), secure (password masking).
        boolean tnum = false;
        boolean secure = false;
        float cap = -1f;
        if (family != null && family.startsWith("scion:")) {
            for (String raw : family.substring(6).split(",")) {
                String t = raw.trim();
                if (t.equals("tnum")) {
                    tnum = true;
                } else if (t.equals("secure")) {
                    secure = true;
                } else if (t.startsWith("cap=")) {
                    try {
                        cap = Float.parseFloat(t.substring(4));
                    } catch (NumberFormatException ignored) {
                        cap = -1f;
                    }
                }
            }
        }
        float scale = cap >= 1f ? Math.min(fontScale, cap) : fontScale;
        if (tv instanceof EditText) {
            int password = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD;
            int current = tv.getInputType();
            if (secure && current != password) {
                tv.setInputType(password);
            } else if (!secure && current == password) {
                tv.setInputType(InputType.TYPE_CLASS_TEXT);
            }
        }
        tv.setTextSize(TypedValue.COMPLEX_UNIT_DIP, Math.max(1f, fontSize * scale));
        tv.setTextColor(rgbaToArgb(colorRgba));
        tv.setTypeface(typefaceForWeight(weight));
        tv.setFontFeatureSettings(tnum ? "tnum" : null);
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

    private void setVisibility(
            long id,
            boolean hidden,
            float opacity,
            int transitionMode,
            int durationMs,
            float damping) {
        View view = views.get(id);
        if (view == null) {
            return;
        }
        float clampedAlpha = Math.max(0f, Math.min(1f, opacity));
        if (transitionMode != 0 && durationMs > 0) {
            if (!hidden) {
                view.setVisibility(View.VISIBLE);
            }
            view.animate().cancel();
            view.animate()
                    .alpha(hidden ? 0f : clampedAlpha)
                    .setDuration(durationMs)
                    .setInterpolator(
                            transitionMode == 2
                                    ? new OvershootInterpolator(Math.max(0.2f, 1.4f - damping))
                                    : new DecelerateInterpolator())
                    .withEndAction(
                            () -> {
                                if (hidden) {
                                    view.setVisibility(View.INVISIBLE);
                                }
                            })
                    .start();
        } else {
            view.setVisibility(hidden ? View.INVISIBLE : View.VISIBLE);
            view.setAlpha(clampedAlpha);
        }
    }

    private void setImage(long id, int srcKind, String payload, int contentMode) {
        View view = views.get(id);
        if (!(view instanceof ImageView)) {
            return;
        }
        ImageView img = (ImageView) view;
        if (contentMode == 1) {
            img.setScaleType(ImageView.ScaleType.FIT_CENTER);
        } else if (contentMode == 2) {
            img.setScaleType(ImageView.ScaleType.FIT_XY);
        } else {
            img.setScaleType(ImageView.ScaleType.CENTER_CROP);
        }

        if (srcKind == 0 && !payload.isEmpty()) {
            try {
                byte[] decoded = Base64.decode(payload, Base64.DEFAULT);
                Bitmap bmp = BitmapFactory.decodeByteArray(decoded, 0, decoded.length);
                if (bmp != null) {
                    img.setImageBitmap(bmp);
                }
            } catch (IllegalArgumentException ignored) {
                // Ignore invalid base64 payloads.
            }
        } else if (srcKind == 1 && !payload.isEmpty()) {
            try (InputStream is = activity.getAssets().open(payload)) {
                Bitmap bmp = BitmapFactory.decodeStream(is);
                if (bmp != null) {
                    img.setImageBitmap(bmp);
                }
            } catch (Exception ignored) {
                // Asset may not exist in minimal runner bundle.
            }
        }
    }

    private void setAccessibility(long id, String label, int roleCode) {
        View view = views.get(id);
        if (view == null) {
            return;
        }
        if (label != null) {
            view.setContentDescription(label);
            view.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_YES);
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            view.setAccessibilityHeading(roleCode == 2);
        }
    }

    private void bindListTemplate(long id, int templateId, int itemCount) {
        templatePools.computeIfAbsent(templateId, k -> new ArrayDeque<>());
        boundListSlots.computeIfAbsent(id, k -> new HashMap<>());
        View host = childHosts.get(id);
        if (host != null) {
            host.setTag(Integer.valueOf(itemCount));
        }
    }

    private void updateListItem(long id, int templateId, int slotIndex, int itemIndex) {
        HashMap<Integer, View> slots = boundListSlots.computeIfAbsent(id, k -> new HashMap<>());
        ArrayDeque<View> pool = templatePools.computeIfAbsent(templateId, k -> new ArrayDeque<>());
        View slotView = slots.get(slotIndex);
        if (slotView == null) {
            slotView = pool.pollFirst();
            if (slotView == null) {
                slotView = new FrameLayout(activity);
            }
            slots.put(slotIndex, slotView);
        }
        slotView.setTag(Integer.valueOf(itemIndex));
    }

    private void pushRoute(String routeId, String title, boolean animated) {
        routeStack.push(routeId);
        if (title != null && !title.isEmpty()) {
            activity.setTitle(title);
        }
        if (animated && rootContainer.getWidth() > 0) {
            rootContainer.setTranslationX(rootContainer.getWidth() * 0.08f);
            rootContainer
                    .animate()
                    .translationX(0f)
                    .setDuration(220)
                    .setInterpolator(new DecelerateInterpolator())
                    .start();
        }
    }

    private void popRoute(boolean animated) {
        if (!routeStack.isEmpty()) {
            routeStack.pop();
        }
        if (animated && rootContainer.getWidth() > 0) {
            rootContainer.setTranslationX(-rootContainer.getWidth() * 0.06f);
            rootContainer
                    .animate()
                    .translationX(0f)
                    .setDuration(200)
                    .setInterpolator(new DecelerateInterpolator())
                    .start();
        }
    }

    private void presentSheet(String sheetId, float detentFraction, boolean animated) {
        dismissSheet(false);
        FrameLayout overlay = new FrameLayout(activity);
        overlay.setBackgroundColor(Color.argb(110, 0, 0, 0));
        overlay.setTag(sheetId);
        overlay.setOnClickListener(v -> dismissSheet(true));

        int sheetHeightPx =
                Math.max(
                        dpToPx(240f),
                        Math.round(rootContainer.getHeight() * Math.max(0.25f, Math.min(0.95f, detentFraction))));
        FrameLayout card = new FrameLayout(activity);
        GradientDrawable bg = new GradientDrawable();
        bg.setColor(Color.WHITE);
        float r = dpToPx(20f);
        bg.setCornerRadii(new float[] {r, r, r, r, 0f, 0f, 0f, 0f});
        card.setBackground(bg);

        FrameLayout.LayoutParams cardLp =
                new FrameLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT, sheetHeightPx, Gravity.BOTTOM);
        overlay.addView(card, cardLp);
        rootContainer.addView(
                overlay,
                new FrameLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        activeSheetOverlay = overlay;

        if (animated) {
            card.setTranslationY(sheetHeightPx);
            card.animate()
                    .translationY(0f)
                    .setDuration(260)
                    .setInterpolator(new DecelerateInterpolator())
                    .start();
        }
    }

    private void dismissSheet(boolean animated) {
        if (activeSheetOverlay == null) {
            return;
        }
        final FrameLayout overlay = activeSheetOverlay;
        activeSheetOverlay = null;
        if (animated) {
            overlay.animate()
                    .alpha(0f)
                    .setDuration(180)
                    .withEndAction(() -> rootContainer.removeView(overlay))
                    .start();
        } else {
            rootContainer.removeView(overlay);
        }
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
