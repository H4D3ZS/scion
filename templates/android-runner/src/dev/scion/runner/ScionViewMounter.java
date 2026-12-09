package dev.scion.runner;

import android.animation.Animator;
import android.animation.ObjectAnimator;
import android.animation.TimeInterpolator;
import android.animation.ValueAnimator;
import android.view.HapticFeedbackConstants;
import android.view.MotionEvent;
import android.view.ViewConfiguration;
import android.view.inputmethod.EditorInfo;
import android.widget.ProgressBar;
import android.graphics.Bitmap;
import android.graphics.drawable.Drawable;
import android.graphics.RectF;
import android.graphics.PixelFormat;
import android.graphics.Path;
import android.graphics.Paint;
import android.graphics.ColorFilter;
import android.graphics.Canvas;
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
    private static final int OP_REGISTER_FONT = 20;
    private static final int OP_SET_IMAGE_PLACEHOLDER = 21;
    private static final int OP_SET_FOCUS = 22;
    private static final int OP_SET_RETURN_KEY_TYPE = 23;
    private static final int OP_SET_REFRESHING = 24;
    private static final int OP_PRESENT_OVERLAY = 25;
    private static final int OP_DISMISS_OVERLAY = 26;
    private static final int OP_SET_TRANSFORM = 27;
    private static final int OP_SET_PROGRESS = 28;
    private static final int OP_PERFORM_HAPTIC = 29;
    private static final int OP_MOTION = 30;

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
    private final HashMap<Long, Animator[]> pulses = new HashMap<>();
    private final HashMap<Long, Float> cornerRadii = new HashMap<>();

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
                case OP_REGISTER_FONT: {
                    oi += 3; // family, weight, blob — bundled fonts are iOS-only for now.
                    break;
                }
                case OP_SET_IMAGE_PLACEHOLDER: {
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    int rgba = opcodes[oi++];
                    View v = views.get(id);
                    if (v instanceof ImageView) {
                        v.setBackgroundColor(rgbaToArgb(rgba));
                    }
                    break;
                }
                case OP_SET_FOCUS: {
                    boolean has = opcodes[oi++] != 0;
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    View v = has ? views.get(id) : null;
                    if (v != null) {
                        v.requestFocus();
                    } else if (activity.getCurrentFocus() != null) {
                        activity.getCurrentFocus().clearFocus();
                    }
                    break;
                }
                case OP_SET_RETURN_KEY_TYPE: {
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    int code = opcodes[oi++];
                    View v = views.get(id);
                    if (v instanceof EditText) {
                        int[] actions = {
                            EditorInfo.IME_ACTION_DONE, EditorInfo.IME_ACTION_NEXT,
                            EditorInfo.IME_ACTION_SEARCH, EditorInfo.IME_ACTION_SEND
                        };
                        ((EditText) v).setImeOptions(
                                code >= 0 && code < actions.length ? actions[code] : EditorInfo.IME_ACTION_DONE);
                    }
                    break;
                }
                case OP_SET_REFRESHING: {
                    oi += 3; // id + flag: platform ScrollView has no refresh control (no AndroidX).
                    break;
                }
                case OP_PRESENT_OVERLAY: {
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    oi++; // dismiss-on-backdrop is handled by the overlay's own tap binding.
                    View v = views.get(id);
                    if (v != null) {
                        v.bringToFront();
                    }
                    break;
                }
                case OP_DISMISS_OVERLAY: {
                    oi += 2;
                    break;
                }
                case OP_SET_TRANSFORM: {
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    float tx = floats[fi++];
                    float ty = floats[fi++];
                    float sx = floats[fi++];
                    float sy = floats[fi++];
                    float rot = floats[fi++];
                    float alpha = floats[fi++];
                    View v = views.get(id);
                    if (v != null) {
                        v.setTranslationX(tx * density);
                        v.setTranslationY(ty * density);
                        v.setScaleX(sx);
                        v.setScaleY(sy);
                        v.setRotation((float) Math.toDegrees(rot));
                        v.setAlpha(Math.max(0f, Math.min(1f, alpha)));
                    }
                    break;
                }
                case OP_SET_PROGRESS: {
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    boolean indeterminate = opcodes[oi++] != 0;
                    float fraction = indeterminate ? 0f : floats[fi++];
                    View v = views.get(id);
                    if (v instanceof ProgressBar) {
                        ProgressBar bar = (ProgressBar) v;
                        bar.setIndeterminate(indeterminate);
                        bar.setMax(1000);
                        bar.setProgress(Math.round(fraction * 1000f));
                    }
                    break;
                }
                case OP_PERFORM_HAPTIC: {
                    performHaptic(opcodes[oi++]);
                    break;
                }
                case OP_MOTION: {
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    int kind = opcodes[oi++];
                    int haptic = opcodes[oi++];
                    int[] raw = {opcodes[oi++], opcodes[oi++], opcodes[oi++], opcodes[oi++]};
                    long aux = unpackId(raw[0], raw[1]);
                    long aux2 = unpackId(raw[2], raw[3]);
                    float[] f = new float[7];
                    for (int k = 0; k < 7; k++) {
                        f[k] = floats[fi++];
                    }
                    float[] tail = new float[kind == 11 ? 2 * Math.max(0, raw[0]) : 0];
                    for (int k = 0; k < tail.length; k++) {
                        tail[k] = floats[fi++];
                    }
                    if (haptic >= 0) {
                        performHaptic(haptic);
                    }
                    playMotion(id, kind, aux, aux2, f, raw, tail);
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
                FrameLayout frame = new ScionFrameLayout(activity);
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

    private void performHaptic(int code) {
        int[] constants = {
            HapticFeedbackConstants.CLOCK_TICK, HapticFeedbackConstants.VIRTUAL_KEY,
            HapticFeedbackConstants.LONG_PRESS, HapticFeedbackConstants.CLOCK_TICK,
            HapticFeedbackConstants.CONFIRM, HapticFeedbackConstants.REJECT
        };
        int c = code >= 0 && code < constants.length ? constants[code] : HapticFeedbackConstants.CLOCK_TICK;
        if (Build.VERSION.SDK_INT < 30 && (code == 4 || code == 5)) {
            c = HapticFeedbackConstants.VIRTUAL_KEY;
        }
        rootContainer.performHapticFeedback(c);
    }

    private static TimeInterpolator springInterpolator(float damping) {
        return damping >= 0.95f
                ? new DecelerateInterpolator(1.6f)
                : new OvershootInterpolator(Math.max(0.3f, (1f - damping) * 4f));
    }

    /** Plays one kinetic motion record (see scion-android OP_MOTION). */
    private void playMotion(long id, int kind, long aux, long aux2, float[] f, int[] raw, float[] tail) {
        final View v = views.get(id);
        if (v == null) {
            return;
        }
        switch (kind) {
            case 1: { // pop
                final float peak = f[0];
                v.animate().cancel();
                v.animate().scaleX(peak).scaleY(peak).setDuration(130)
                        .setInterpolator(new DecelerateInterpolator())
                        .withEndAction(() -> v.animate().scaleX(1f).scaleY(1f).setDuration(300)
                                .setInterpolator(new OvershootInterpolator(2.2f)).start())
                        .start();
                break;
            }
            case 2: { // roll text
                float h = Math.max(v.getHeight(), dpToPx(16f));
                v.setTranslationY(f[0] > 0.5f ? h * 0.6f : -h * 0.6f);
                v.setAlpha(0f);
                v.animate().translationY(0f).alpha(1f).setDuration(280)
                        .setInterpolator(new DecelerateInterpolator()).start();
                break;
            }
            case 3: { // shake
                float d = density;
                ObjectAnimator.ofFloat(v, "translationX", 0f, -9f * d, 8f * d, -6f * d, 5f * d, -2f * d, 0f)
                        .setDuration(420).start();
                break;
            }
            case 4: { // pulse
                stopPulse(id);
                long half = Math.max(60L, (long) (f[0] / 2f));
                ObjectAnimator alpha = ObjectAnimator.ofFloat(v, "alpha", 1f, Math.max(0f, Math.min(1f, f[2])));
                ObjectAnimator sx = ObjectAnimator.ofFloat(v, "scaleX", 1f, 0.82f);
                ObjectAnimator sy = ObjectAnimator.ofFloat(v, "scaleY", 1f, 0.82f);
                Animator[] set = {alpha, sx, sy};
                for (Animator a : set) {
                    ObjectAnimator o = (ObjectAnimator) a;
                    o.setDuration(half);
                    o.setStartDelay((long) f[1]);
                    o.setRepeatCount(ValueAnimator.INFINITE);
                    o.setRepeatMode(ValueAnimator.REVERSE);
                    o.start();
                }
                pulses.put(id, set);
                break;
            }
            case 5: { // stop pulse
                stopPulse(id);
                v.setAlpha(1f);
                v.setScaleX(1f);
                v.setScaleY(1f);
                break;
            }
            case 6: { // animate transform
                v.animate().cancel();
                v.animate().translationX(f[0] * density).translationY(f[1] * density)
                        .scaleX(f[2]).scaleY(f[2]).rotation((float) Math.toDegrees(f[3]))
                        .alpha(Math.max(0f, Math.min(1f, f[4])))
                        .setDuration((long) (Math.max(0.05f, f[5]) * 1000f))
                        .setInterpolator(springInterpolator(f[6])).start();
                break;
            }
            case 7: { // entrance
                final float target = v.getAlpha() > 0f ? v.getAlpha() : 1f;
                v.setAlpha(0f);
                v.setTranslationY(f[1] * density);
                v.setScaleX(f[2]);
                v.setScaleY(f[2]);
                v.animate().alpha(target).translationY(0f).scaleX(1f).scaleY(1f)
                        .setStartDelay((long) f[0])
                        .setDuration((long) (Math.max(0.05f, f[3]) * 1000f))
                        .setInterpolator(springInterpolator(f[4])).start();
                break;
            }
            case 8: { // attach swipe row
                View content = views.get(aux);
                if (v instanceof ScionFrameLayout && content != null) {
                    ((ScionFrameLayout) v).swipe = new SwipeTracker(content, f[0] * density);
                }
                break;
            }
            case 9: { // attach parallax (scroll offset driven; Android has no pull-down overscroll)
                final View header = views.get(aux);
                final View title = f[1] > 0.5f ? views.get(aux2) : null;
                final float hPx = Math.max(1f, f[0] * density);
                if (v instanceof ScrollView && header != null && Build.VERSION.SDK_INT >= 23) {
                    v.setOnScrollChangeListener((sv, x, y, ox, oy) -> {
                        header.setTranslationY(y * 0.45f);
                        if (title != null) {
                            float a = (y - hPx * 0.55f) / (hPx * 0.3f);
                            title.setAlpha(Math.max(0f, Math.min(1f, a)));
                        }
                    });
                }
                break;
            }
            case 10: { // gradient fill
                int[] colors = {rgbaToArgb(raw[0]), rgbaToArgb(raw[1])};
                GradientDrawable.Orientation[] dirs = {
                    GradientDrawable.Orientation.LEFT_RIGHT, GradientDrawable.Orientation.TL_BR,
                    GradientDrawable.Orientation.TOP_BOTTOM, GradientDrawable.Orientation.TR_BL,
                    GradientDrawable.Orientation.RIGHT_LEFT, GradientDrawable.Orientation.BR_TL,
                    GradientDrawable.Orientation.BOTTOM_TOP, GradientDrawable.Orientation.BL_TR
                };
                int octant = Math.floorMod(Math.round(f[0] / 45f), 8);
                GradientDrawable g = new GradientDrawable(dirs[octant], colors);
                Float radius = cornerRadii.get(id);
                if (radius != null && radius > 0f) {
                    g.setCornerRadius(radius * density);
                }
                v.setBackground(g);
                v.setClipToOutline(radius != null && radius > 0f);
                break;
            }
            case 11: { // vector path (sparkline)
                if (Build.VERSION.SDK_INT >= 23) {
                    v.setForeground(new PathDrawable(tail, rgbaToArgb(raw[1]), raw[3] != 0 ? rgbaToArgb(raw[2]) : 0,
                            f[0] * density, raw[3] != 0));
                }
                break;
            }
            case 12: { // progress arc
                if (Build.VERSION.SDK_INT < 23) {
                    break;
                }
                ArcDrawable arc = v.getForeground() instanceof ArcDrawable
                        ? (ArcDrawable) v.getForeground()
                        : new ArcDrawable(rgbaToArgb(raw[0]), rgbaToArgb(raw[1]), f[1] * density);
                v.setForeground(arc);
                ValueAnimator anim = ValueAnimator.ofFloat(arc.progress, Math.max(0f, Math.min(1f, f[0])));
                anim.setDuration(600);
                anim.setInterpolator(new DecelerateInterpolator());
                anim.addUpdateListener(a -> {
                    arc.progress = (float) a.getAnimatedValue();
                    arc.invalidateSelf();
                });
                anim.start();
                break;
            }
            default:
                break;
        }
    }

    /** Smooth vector polyline through normalized points, with an optional area fill. */
    private static final class PathDrawable extends Drawable {
        private final float[] pts;
        private final Paint stroke = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint fill = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final boolean hasFill;
        private final float inset;

        PathDrawable(float[] pts, int strokeArgb, int fillArgb, float widthPx, boolean hasFill) {
            this.pts = pts;
            this.hasFill = hasFill;
            this.inset = widthPx;
            stroke.setStyle(Paint.Style.STROKE);
            stroke.setStrokeWidth(widthPx);
            stroke.setStrokeCap(Paint.Cap.ROUND);
            stroke.setStrokeJoin(Paint.Join.ROUND);
            stroke.setColor(strokeArgb);
            fill.setStyle(Paint.Style.FILL);
            fill.setColor(fillArgb);
        }

        private Path build(boolean closed) {
            android.graphics.Rect b = getBounds();
            float w = b.width() - 2 * inset;
            float h = b.height() - 2 * inset;
            Path path = new Path();
            for (int i = 0; i + 1 < pts.length; i += 2) {
                float x = b.left + inset + pts[i] * w;
                float y = b.top + inset + pts[i + 1] * h;
                if (i == 0) {
                    path.moveTo(x, y);
                } else {
                    float px = b.left + inset + pts[i - 2] * w;
                    float py = b.top + inset + pts[i - 1] * h;
                    float mx = (px + x) / 2f;
                    path.cubicTo(mx, py, mx, y, x, y);
                }
            }
            if (closed && pts.length >= 4) {
                path.lineTo(b.left + inset + pts[pts.length - 2] * w, b.bottom);
                path.lineTo(b.left + inset + pts[0] * w, b.bottom);
                path.close();
            }
            return path;
        }

        @Override
        public void draw(Canvas canvas) {
            if (hasFill) {
                canvas.drawPath(build(true), fill);
            }
            canvas.drawPath(build(false), stroke);
        }

        @Override
        public void setAlpha(int alpha) {}

        @Override
        public void setColorFilter(ColorFilter cf) {}

        @Override
        public int getOpacity() {
            return PixelFormat.TRANSLUCENT;
        }
    }

    /** Circular progress arc: full track plus a progress sweep from 12 o'clock. */
    private static final class ArcDrawable extends Drawable {
        private final Paint track = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint bar = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final float width;
        float progress;

        ArcDrawable(int trackArgb, int barArgb, float widthPx) {
            this.width = widthPx;
            for (Paint p : new Paint[] {track, bar}) {
                p.setStyle(Paint.Style.STROKE);
                p.setStrokeWidth(widthPx);
                p.setStrokeCap(Paint.Cap.ROUND);
            }
            track.setColor(trackArgb);
            bar.setColor(barArgb);
        }

        @Override
        public void draw(Canvas canvas) {
            android.graphics.Rect b = getBounds();
            float size = Math.min(b.width(), b.height()) - width;
            RectF oval = new RectF(b.centerX() - size / 2f, b.centerY() - size / 2f,
                    b.centerX() + size / 2f, b.centerY() + size / 2f);
            canvas.drawArc(oval, 0f, 360f, false, track);
            canvas.drawArc(oval, -90f, 360f * progress, false, bar);
        }

        @Override
        public void setAlpha(int alpha) {}

        @Override
        public void setColorFilter(ColorFilter cf) {}

        @Override
        public int getOpacity() {
            return PixelFormat.TRANSLUCENT;
        }
    }

    private void stopPulse(long id) {
        Animator[] running = pulses.remove(id);
        if (running != null) {
            for (Animator a : running) {
                a.cancel();
            }
        }
    }

    /** Native swipe-to-reveal tracking with rubber-band resistance and a haptic detent. */
    private final class SwipeTracker {
        final View content;
        final float reveal;
        final int slop;
        float downX;
        float downY;
        float startTranslation;
        boolean dragging;
        boolean pastDetent;

        SwipeTracker(View content, float reveal) {
            this.content = content;
            this.reveal = Math.max(1f, reveal);
            this.slop = ViewConfiguration.get(activity).getScaledTouchSlop();
        }

        boolean intercept(ViewGroup row, MotionEvent e) {
            switch (e.getActionMasked()) {
                case MotionEvent.ACTION_DOWN:
                    downX = e.getX();
                    downY = e.getY();
                    startTranslation = content.getTranslationX();
                    pastDetent = startTranslation <= -reveal;
                    dragging = false;
                    return false;
                case MotionEvent.ACTION_MOVE: {
                    float dx = e.getX() - downX;
                    float dy = e.getY() - downY;
                    if (!dragging && Math.abs(dx) > slop && Math.abs(dx) > Math.abs(dy)) {
                        dragging = true;
                        row.getParent().requestDisallowInterceptTouchEvent(true);
                    }
                    return dragging;
                }
                default:
                    return false;
            }
        }

        private float rubber(float over) {
            return over * 0.55f / (1f + over / (180f * density));
        }

        boolean touch(MotionEvent e) {
            switch (e.getActionMasked()) {
                case MotionEvent.ACTION_MOVE: {
                    float raw = startTranslation + (e.getX() - downX);
                    float x = raw > 0f ? rubber(raw) : raw < -reveal ? -reveal - rubber(-reveal - raw) : raw;
                    content.setTranslationX(x);
                    boolean past = x <= -reveal;
                    if (past != pastDetent) {
                        pastDetent = past;
                        if (past) {
                            content.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY);
                        }
                    }
                    return true;
                }
                case MotionEvent.ACTION_UP:
                case MotionEvent.ACTION_CANCEL: {
                    boolean open = content.getTranslationX() < -reveal * 0.5f;
                    content.animate().translationX(open ? -reveal : 0f).setDuration(280)
                            .setInterpolator(new OvershootInterpolator(0.8f)).start();
                    dragging = false;
                    return true;
                }
                default:
                    return dragging;
            }
        }
    }

    /** Container that can host a native swipe-row gesture. */
    private final class ScionFrameLayout extends FrameLayout {
        SwipeTracker swipe;

        ScionFrameLayout(android.content.Context context) {
            super(context);
        }

        @Override
        public boolean onInterceptTouchEvent(MotionEvent e) {
            return (swipe != null && swipe.intercept(this, e)) || super.onInterceptTouchEvent(e);
        }

        @Override
        public boolean onTouchEvent(MotionEvent e) {
            if (swipe != null && swipe.dragging) {
                return swipe.touch(e);
            }
            return super.onTouchEvent(e);
        }
    }

    private void destroyView(long id) {
        stopPulse(id);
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
        cornerRadii.put(id, cornerRadiusDp);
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
