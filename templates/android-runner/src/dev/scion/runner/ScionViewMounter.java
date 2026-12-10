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
import android.content.Context;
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
import android.graphics.LinearGradient;
import android.graphics.Outline;
import android.view.ViewOutlineProvider;
import android.graphics.Rect;
import android.graphics.RuntimeShader;
import android.graphics.Shader;
import android.os.SystemClock;
import android.os.Build;
import android.text.Editable;
import android.text.InputType;
import android.text.Layout;
import android.text.StaticLayout;
import android.text.TextPaint;
import android.text.TextWatcher;
import android.util.Base64;
import android.util.Log;
import android.util.SparseArray;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.HapticFeedbackConstants;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.SurfaceView;
import android.view.View;
import android.view.ViewGroup;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.animation.AnimationUtils;
import android.view.animation.DecelerateInterpolator;
import android.view.animation.OvershootInterpolator;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputMethodManager;
import android.webkit.CookieManager;
import android.webkit.RenderProcessGoneDetail;
import android.webkit.WebResourceError;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebSettings;
import android.webkit.WebStorage;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.Button;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.HorizontalScrollView;
import android.widget.ImageView;
import android.widget.ProgressBar;
import android.widget.ScrollView;
import android.widget.TextView;
import java.io.ByteArrayInputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.nio.ByteBuffer;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.Objects;

/**
 * Unpacks Project Scion's direct-{@link ByteBuffer} binary frame directly onto authentic Android
 * views in one single JNI call per frame, skipping unchanged frames/properties and supporting
 * native {@link ImageView}, 120fps {@code ViewPropertyAnimator} transitions, TalkBack
 * accessibility labels, {@code LazyList} template view pooling, native sheet overlays, and
 * {@link StaticLayout} text measurement.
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
    private static final int OP_SET_SCROLL_AXIS = 30;
    private static final int OP_LOAD_WEB_VIEW = 31;
    private static final int OP_BIND_PLATFORM_VIEW = 32;
    private static final int OP_UPDATE_PLATFORM_VIEW = 33;
    /** Non-mutation kinetic motion records (see scion-android OP_MOTION); 64+ never collides. */
    private static final int OP_MOTION = 64;

    private static final int KIND_SCREEN = 0;
    private static final int KIND_VIEW = 1;
    private static final int KIND_TEXT = 2;
    private static final int KIND_BUTTON = 3;
    private static final int KIND_TEXT_INPUT = 4;
    private static final int KIND_SCROLL_VIEW = 5;
    private static final int KIND_LAZY_LIST = 6;
    private static final int KIND_METAL_SURFACE = 7;
    private static final int KIND_IMAGE = 8;
    private static final int KIND_PROGRESS_BAR = 9;
    private static final int KIND_WEB_VIEW = 11;
    private static final int KIND_RICH_TEXT_INPUT = 12;
    private static final int KIND_PLATFORM_VIEW = 13;

    private static final int ROLE_BUTTON = 1;
    private static final int ROLE_HEADER = 2;
    private static final int ROLE_IMAGE = 4;
    private static final int ROLE_INPUT = 5;
    private static final int ROLE_LIST = 8;
    private static final int ROLE_ALERT = 9;

    private static final int AXIS_HORIZONTAL = 1;

    private static final int NAVIGATION_STARTED = 0;
    private static final int NAVIGATION_FINISHED = 1;
    private static final int NAVIGATION_FAILED = 2;
    private static final int NAVIGATION_BLOCKED = 3;
    private static final int NAVIGATION_CALLBACK = 4;

    private static final int DECISION_ALLOW = 1;
    private static final int DECISION_CALLBACK = 2;

    private static final int PROGRESS_MAX = 1000;

    private static final int EVENT_TAP = 0;
    private static final int EVENT_TEXT_CHANGED = 1;
    private static final int EVENT_SCROLL = 3;
    private static final int EVENT_SUBMIT = 4;
    private static final int EVENT_SWIPE = 6;
    private static final int EVENT_LONG_PRESS = 5;
    private static final int EVENT_NAVIGATION = 9;

    private static final String TAG = "Scion";
    private static final String BLANK_PAGE = "about:blank";


    private final ScionHost activity;
    private final FrameLayout rootContainer;
    private final HashMap<Long, View> views = new HashMap<>();
    private final HashMap<Long, ViewGroup> childHosts = new HashMap<>();
    private final HashMap<Long, TextWatcher> textWatchers = new HashMap<>();
    private final HashMap<Integer, ArrayDeque<View>> templatePools = new HashMap<>();
    private final HashMap<Long, HashMap<Integer, View>> boundListSlots = new HashMap<>();
    private final ArrayDeque<String> routeStack = new ArrayDeque<>();
    private final HashMap<Long, WebView> webViews = new HashMap<>();
    /** Host views inside platform-view containers: node id -> (slot, view). */
    private final HashMap<Long, Object[]> platformViews = new HashMap<>();
    private final HashMap<Long, Long> navigationHandlers = new HashMap<>();
    private final HashMap<Long, Integer> imagePlaceholders = new HashMap<>();
    private final HashMap<String, Typeface> fonts = new HashMap<>();
    /** Flat binary ByteBuffer decoder and persistent string intern cache. */
    private final ScionWireDecoder wireDecoder = new ScionWireDecoder();
    private final HashMap<Long, AppliedTextStyle> appliedTextStyles = new HashMap<>();
    private final HashMap<Long, AppliedBackground> appliedBackgrounds = new HashMap<>();
    private final HashMap<Long, AppliedAccessibility> appliedAccessibility = new HashMap<>();
    private final TextPaint measurePaint = new TextPaint(TextPaint.ANTI_ALIAS_FLAG);
    private final HashMap<Long, Animator[]> pulses = new HashMap<>();
    private final HashMap<Long, Float> cornerRadii = new HashMap<>();
    /** In-flight shared-element morphs keyed by the flying (destination) node. */
    private final HashMap<Long, HeroFlight> heroFlights = new HashMap<>();

    private FrameLayout activeSheetOverlay = null;
    private float density;
    private float fontScale;
    private boolean rtl = false;
    private boolean updatingTextFromRust = false;

    public ScionViewMounter(
            ScionHost activity, FrameLayout rootContainer, float density, float fontScale) {
        this.activity = activity;
        this.rootContainer = rootContainer;
        this.density = Math.max(density, 1f);
        this.fontScale = fontScale > 0f ? fontScale : 1f;
    }

    public void updateMetrics(float density, float fontScale, boolean rtl) {
        float nextDensity = Math.max(density, 1f);
        float nextFontScale = fontScale > 0f ? fontScale : 1f;
        if (Math.abs(this.density - nextDensity) > 1e-4f
                || Math.abs(this.fontScale - nextFontScale) > 1e-4f) {
            appliedTextStyles.clear();
            appliedBackgrounds.clear();
        }
        this.rtl = rtl;
        this.density = nextDensity;
        this.fontScale = nextFontScale;
    }

    private static final class AppliedTextStyle {
        float sizeDp;
        int colorArgb;
        Typeface typeface;
        boolean tnum;
    }

    private static final class AppliedBackground {
        int fillArgb;
        float cornerRadiusDp;
        float borderWidthDp;
        int borderArgb;
    }

    private static final class AppliedAccessibility {
        String label;
        int roleCode;
        String hint;
        boolean disabled;
        String testId;

        boolean matches(String label, int roleCode, String hint, boolean disabled, String testId) {
            return this.roleCode == roleCode
                    && this.disabled == disabled
                    && Objects.equals(this.label, label)
                    && Objects.equals(this.hint, hint)
                    && Objects.equals(this.testId, testId);
        }
    }

    /** Releases the views that outlive their activity unless told to stop. */
    void release() {
        for (Long id : new ArrayList<>(views.keySet())) {
            destroyView(id);
        }
    }

    /** Handles Android system back gesture/button by dismissing active sheets or popping routes. */
    public boolean handleBackPress() {
        // A visible predictive-back screen commits by delivering its Swipe handler.
        View back = predictiveBackView();
        if (back != null) {
            Long handler = swipeHandlers.get(predictiveBackId);
            resetPredictiveBack(back, true);
            if (handler != null) {
                activity.dispatchSwipe(handler, 1);
                return true;
            }
        }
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

    /** Battery Saver is on: ambient shaders throttle to {@link #LOW_POWER_AMBIENT_HZ}. */
    static volatile boolean powerSave;
    /** The panel's highest refresh rate (from {@code Display.getSupportedModes()}). */
    static volatile float maxHz = 60f;
    /** Mirrors {@code scion_core::display::LOW_POWER_AMBIENT_HZ}. */
    static final float LOW_POWER_AMBIENT_HZ = 30f;
    private static final java.util.WeakHashMap<View, Long> votedUntil = new java.util.WeakHashMap<>();

    static void setDisplayState(float hz, boolean saver) {
        maxHz = Math.max(1f, hz);
        powerSave = saver;
    }

    /**
     * Asks for the panel maximum on {@code v} for {@code ms} while it animates: a per-view
     * {@code REQUESTED_FRAME_RATE_CATEGORY_HIGH} vote on API 35+ (votes do not propagate from a
     * {@code ViewGroup} to its children, so the animating view itself votes), reset to
     * {@code DEFAULT} once the animation has settled; a window-level hold below API 35.
     */
    void pace(View v, long ms) {
        if (v == null) {
            return;
        }
        if (Build.VERSION.SDK_INT >= 35) {
            voteHigh(v, ms);
        } else {
            activity.holdHighRate(ms);
        }
    }

    static void voteHigh(View v, long ms) {
        if (Build.VERSION.SDK_INT < 35) {
            return;
        }
        long until = SystemClock.uptimeMillis() + ms;
        Long current = votedUntil.get(v);
        if (current == null || until > current) {
            votedUntil.put(v, until);
        }
        v.setRequestedFrameRate(View.REQUESTED_FRAME_RATE_CATEGORY_HIGH);
        v.postDelayed(() -> {
            Long at = votedUntil.get(v);
            if (at != null && SystemClock.uptimeMillis() >= at) {
                votedUntil.remove(v);
                v.setRequestedFrameRate(View.REQUESTED_FRAME_RATE_CATEGORY_DEFAULT);
            }
        }, ms + 32);
    }

    /** The mounted view for {@code nodeId}, or {@code null} (DevTools inspection). */
    View viewForNode(long nodeId) {
        return views.get(nodeId);
    }

    /**
     * The node whose visible view is the smallest one containing the screen point
     * ({@code rawX}, {@code rawY}), i.e. the deepest hit; {@code 0} when none (tap-to-inspect).
     */
    long nodeAt(float rawX, float rawY) {
        long best = 0;
        long bestArea = Long.MAX_VALUE;
        int[] at = new int[2];
        for (java.util.Map.Entry<Long, View> entry : views.entrySet()) {
            View v = entry.getValue();
            if (!v.isShown() || v.getWidth() <= 0 || v.getHeight() <= 0) {
                continue;
            }
            v.getLocationOnScreen(at);
            if (rawX >= at[0] && rawX < at[0] + v.getWidth() && rawY >= at[1] && rawY < at[1] + v.getHeight()) {
                long area = (long) v.getWidth() * v.getHeight();
                if (area < bestArea) {
                    bestArea = area;
                    best = entry.getKey();
                }
            }
        }
        return best;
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
        if (strings != null && index >= 0 && index < strings.length) {
            String value = strings[index];
            return value != null ? value : "";
        }
        return "";
    }

    private static String optString(String[] strings, int index) {
        return index < 0 ? null : safeString(strings, index);
    }

    private static int imeAction(int code) {
        switch (code) {
            case 1:
                return EditorInfo.IME_ACTION_NEXT;
            case 2:
                return EditorInfo.IME_ACTION_SEARCH;
            case 3:
                return EditorInfo.IME_ACTION_SEND;
            default:
                return EditorInfo.IME_ACTION_DONE;
        }
    }

    private static int hapticConstant(int code) {
        boolean hasOutcomes = Build.VERSION.SDK_INT >= Build.VERSION_CODES.R;
        switch (code) {
            case 2:
                return HapticFeedbackConstants.LONG_PRESS;
            case 3:
                return HapticFeedbackConstants.CLOCK_TICK;
            case 4:
                return hasOutcomes
                        ? HapticFeedbackConstants.CONFIRM
                        : HapticFeedbackConstants.VIRTUAL_KEY;
            case 5:
                return hasOutcomes
                        ? HapticFeedbackConstants.REJECT
                        : HapticFeedbackConstants.LONG_PRESS;
            default:
                return HapticFeedbackConstants.VIRTUAL_KEY;
        }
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

    /**
     * Decodes and applies an entire frame's binary {@code MutationOp} delta from one direct
     * {@link ByteBuffer} in a single JNI crossing.
     */
    public void applyFrame(ByteBuffer buffer, int length) {
        final ScionWireDecoder.DecodedFrame frame;
        try {
            frame = wireDecoder.decode(buffer, length);
        } catch (IllegalArgumentException e) {
            Log.e(TAG, "dropping malformed frame: " + e.getMessage());
            return;
        }
        if (frame.opcodeCount == 0) {
            return;
        }
        int[] opcodes = frame.opcodes;
        int opcodeCount = frame.opcodeCount;
        float[] floats = frame.floats;
        String[] strings = frame.strings;
        byte[][] blobs = frame.blobs;
        int oi = 0;
        int fi = 0;

        while (oi < opcodeCount) {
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
                    int family = opcodes[oi++];
                    float fontSize = floats[fi++];
                    setTextStyle(id, fontSize, weight, colorRgba, optString(strings, family));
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
                    String label = optString(strings, opcodes[oi++]);
                    int roleCode = opcodes[oi++];
                    String hint = optString(strings, opcodes[oi++]);
                    boolean disabled = opcodes[oi++] != 0;
                    String testId = optString(strings, opcodes[oi++]);
                    setAccessibility(id, label, roleCode, hint, disabled, testId);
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
                    String family = safeString(strings, opcodes[oi++]);
                    int weightCode = opcodes[oi++];
                    int blobIndex = opcodes[oi++];
                    if (blobIndex >= 0 && blobIndex < frame.blobCount) {
                        registerFont(family, weightCode, blobs[blobIndex]);
                    }
                    break;
                }
                case OP_SET_IMAGE_PLACEHOLDER: {
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    int color = rgbaToArgb(opcodes[oi++]);
                    View view = views.get(id);
                    if (view != null) {
                        imagePlaceholders.put(id, color);
                        appliedBackgrounds.remove(id);
                        view.setBackgroundColor(color);
                    }
                    break;
                }
                case OP_SET_FOCUS: {
                    boolean focus = opcodes[oi++] != 0;
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    setFocus(focus ? views.get(id) : null);
                    break;
                }
                case OP_SET_RETURN_KEY_TYPE: {
                    View view = views.get(unpackId(opcodes[oi++], opcodes[oi++]));
                    int action = imeAction(opcodes[oi++]);
                    if (view instanceof EditText) {
                        ((EditText) view).setImeOptions(action);
                    }
                    break;
                }
                case OP_SET_REFRESHING: {
                    // Pull to refresh needs androidx, which this runner does not bundle.
                    oi += 3;
                    break;
                }
                case OP_PRESENT_OVERLAY: {
                    View view = views.get(unpackId(opcodes[oi++], opcodes[oi++]));
                    oi++; // Rust binds its own tap handler to dismiss on a backdrop tap.
                    if (view != null) {
                        view.bringToFront();
                        view.setElevation(dpToPx(24f));
                        if (view instanceof ScionFrameLayout) {
                            ((ScionFrameLayout) view).backdrop = true;
                        }
                    }
                    break;
                }
                case OP_DISMISS_OVERLAY: {
                    oi += 2; // OP_DESTROY_VIEW follows.
                    break;
                }
                case OP_SET_TRANSFORM: {
                    View view = views.get(unpackId(opcodes[oi++], opcodes[oi++]));
                    if (view != null) {
                        view.setTranslationX(floats[fi] * density);
                        view.setTranslationY(floats[fi + 1] * density);
                        view.setScaleX(floats[fi + 2]);
                        view.setScaleY(floats[fi + 3]);
                        view.setRotation((float) Math.toDegrees(floats[fi + 4]));
                        view.setAlpha(Math.max(0f, Math.min(1f, floats[fi + 5])));
                    }
                    fi += 6;
                    break;
                }
                case OP_SET_PROGRESS: {
                    View view = views.get(unpackId(opcodes[oi++], opcodes[oi++]));
                    boolean indeterminate = opcodes[oi++] != 0;
                    float fraction = indeterminate ? 0f : floats[fi++];
                    if (view instanceof ProgressBar) {
                        ProgressBar bar = (ProgressBar) view;
                        bar.setIndeterminate(indeterminate);
                        bar.setProgress(Math.round(fraction * PROGRESS_MAX));
                    }
                    break;
                }
                case OP_PERFORM_HAPTIC: {
                    rootContainer.performHapticFeedback(hapticConstant(opcodes[oi++]));
                    break;
                }
                case OP_SET_SCROLL_AXIS: {
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    setScrollAxis(id, opcodes[oi++]);
                    break;
                }
                case OP_LOAD_WEB_VIEW: {
                    WebView web = webViews.get(unpackId(opcodes[oi++], opcodes[oi++]));
                    String url = safeString(strings, opcodes[oi++]);
                    // Rust keeps the host and callback lists, and applies them in decideNavigation.
                    for (int list = 0; list < 2; list++) {
                        int count = opcodes[oi++];
                        oi += count;
                    }
                    if (web != null) {
                        loadWebView(web, url);
                    }
                    break;
                }
                case OP_BIND_PLATFORM_VIEW: {
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    String slot = safeString(strings, opcodes[oi++]);
                    String params = safeString(strings, opcodes[oi++]);
                    int gestures = opcodes[oi++];
                    bindPlatformView(id, slot, params, gestures);
                    break;
                }
                case OP_UPDATE_PLATFORM_VIEW: {
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    updatePlatformView(id, safeString(strings, opcodes[oi++]));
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
        if (!anchors.isEmpty()) {
            // After layout lands this frame's frames, so anchors measure their final positions.
            rootContainer.post(this::fitAnchors);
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
                ScrollView scroll = new VerticalScroll(activity);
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
            case KIND_PROGRESS_BAR: {
                ProgressBar bar =
                        new ProgressBar(
                                activity, null, android.R.attr.progressBarStyleHorizontal);
                bar.setMax(PROGRESS_MAX);
                view = bar;
                break;
            }
            case KIND_WEB_VIEW: {
                WebView web = newWebView(id);
                webViews.put(id, web);
                view = web;
                break;
            }
            case KIND_RICH_TEXT_INPUT: {
                EditText edit = new EditText(activity);
                edit.setInputType(
                        InputType.TYPE_CLASS_TEXT
                                | InputType.TYPE_TEXT_FLAG_MULTI_LINE
                                | InputType.TYPE_TEXT_FLAG_CAP_SENTENCES);
                edit.setGravity(Gravity.TOP | Gravity.START);
                int inset = dpToPx(8f);
                edit.setPadding(inset, inset, inset, inset);
                view = edit;
                break;
            }
            case KIND_PLATFORM_VIEW: {
                view = new FrameLayout(activity);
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
        if (rtl && view instanceof TextView) {
            // The root is pinned left-to-right for positioning, so text opts back in.
            view.setLayoutDirection(View.LAYOUT_DIRECTION_RTL);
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
                pace(v, 430);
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
                pace(v, 280);
                v.animate().translationY(0f).alpha(1f).setDuration(280)
                        .setInterpolator(new DecelerateInterpolator()).start();
                break;
            }
            case 3: { // shake
                float d = density;
                pace(v, 420);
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
                pace(v, (long) (Math.max(0.05f, f[5]) * 1000f));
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
                pace(v, (long) f[0] + (long) (Math.max(0.05f, f[3]) * 1000f));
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
                    final long scrollId = id;
                    v.setOnScrollChangeListener((sv, x, y, ox, oy) -> {
                        dispatchScroll(scrollId, x, y);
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
                appliedBackgrounds.remove(id);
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
            case 13: { // live shader: raw = {c0, c1, c2, preset}, f = {speed, intensity}
                Drawable base = v.getBackground();
                if (base instanceof ShaderDrawable) {
                    base = ((ShaderDrawable) base).base;
                }
                Float radius = cornerRadii.get(id);
                float radiusPx = radius != null ? radius * density : 0f;
                ShaderDrawable shader = new ShaderDrawable(base, raw[3],
                        new int[] {raw[0], raw[1], raw[2]}, f[0], f[1], density, radiusPx);
                appliedBackgrounds.remove(id);
                v.setBackground(shader);
                v.setClipToOutline(radiusPx > 0f);
                if (v instanceof ScionFrameLayout) {
                    ((ScionFrameLayout) v).ripple = raw[3] == 1 ? shader : null;
                }
                break;
            }
            case 14: { // hero morph from node `aux` on spring (response f[0], damping f[1])
                hero(id, v, aux, f[0], f[1]);
                break;
            }
            case 15: { // touch feedback: raw = {style, color}
                applyTouchFeedback(id, v, raw[0], raw[1]);
                break;
            }
            case 16: { // rubber band: raw[0] = horizontal; f = {limit, response, damping}
                attachRubberBand(v, raw[0] != 0, f[0] * density, f[1], f[2]);
                break;
            }
            case 17: { // predictive back (system gesture progress drives the transform)
                predictiveBackId = id;
                break;
            }
            case 19: { // scroll to: f[0] = y (dp), f[1] = animated
                if (v instanceof android.widget.ScrollView) {
                    android.widget.ScrollView scroll = (android.widget.ScrollView) v;
                    int y = Math.round(f[0] * density);
                    if (f[1] > 0.5f) {
                        scroll.smoothScrollTo(scroll.getScrollX(), y);
                    } else {
                        scroll.scrollTo(scroll.getScrollX(), y);
                    }
                }
                break;
            }
            case 18: { // anchor: aux = anchor node, f[0] = gap
                anchors.put(id, new long[] {aux});
                anchorGaps.put(id, f[0] * density);
                fitAnchor(id);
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

    /**
     * A hero flight: rects are {centerX, centerY, width, radius} in window px. Uses the same
     * closed-form spring as {@code scion_layout::motion::spring_state} (and iOS), so an
     * interrupted flight's live rect and velocity are exact and a reversal carries momentum.
     */
    private static final class HeroFlight {
        long startedMs;
        float[] from;
        float[] to;
        float response;
        float zeta;
        float velocity;
        ValueAnimator animator;

        /** {remaining, dRemaining/dt} at t seconds; mirrors Rust {@code spring_state}. */
        static float[] state(float response, float zeta, float v0, float t) {
            float w0 = (float) (2.0 * Math.PI / Math.max(0.05f, response));
            float z = Math.max(0.05f, Math.min(0.999f, zeta));
            float wd = w0 * (float) Math.sqrt(1.0 - z * z);
            float b = (z * w0 - v0) / wd;
            float decay = (float) Math.exp(-z * w0 * t);
            float sin = (float) Math.sin(wd * t);
            float cos = (float) Math.cos(wd * t);
            float x = decay * (cos + b * sin);
            float dx = decay * (-z * w0 * (cos + b * sin) + wd * (b * cos - sin));
            return new float[] {x, dx};
        }

        /** Last time the motion is outside 0.1% (mirrors Rust {@code spring_settle_time}). */
        static float settle(float response, float zeta) {
            final float dt = 1f / 240f;
            float lastOut = 0f;
            for (float t = 0f; t <= 4f; t += dt) {
                if (Math.abs(state(response, zeta, 0f, t)[0]) >= 1e-3f) {
                    lastOut = t;
                }
            }
            return Math.max(0.1f, Math.min(4f, lastOut + dt));
        }
    }

    private float[] windowRect(long id, View v) {
        int[] loc = new int[2];
        v.getLocationInWindow(loc);
        float w = v.getWidth() * v.getScaleX();
        float h = v.getHeight() * v.getScaleY();
        Float r = cornerRadii.get(id);
        // getLocationInWindow reports the transformed top-left; scaling pivots on the center.
        return new float[] {loc[0] + w / 2f, loc[1] + h / 2f, w, r != null ? r * density : 0f};
    }

    private void hero(final long toId, final View target, long fromId, float response, float zeta) {
        final View source = views.get(fromId);
        if (source == null) {
            return;
        }
        long now = SystemClock.uptimeMillis();
        float[] current = null;
        float[] velocity = {0f, 0f, 0f, 0f};
        HeroFlight prior = heroFlights.remove(fromId);
        if (prior != null) {
            float t = (now - prior.startedMs) / 1000f;
            if (t < HeroFlight.settle(prior.response, prior.zeta)) {
                float[] st = HeroFlight.state(prior.response, prior.zeta, prior.velocity, t);
                current = new float[4];
                for (int i = 0; i < 4; i++) {
                    current[i] = prior.to[i] + st[0] * (prior.from[i] - prior.to[i]);
                    velocity[i] = st[1] * (prior.from[i] - prior.to[i]);
                }
            }
            if (prior.animator != null) {
                prior.animator.cancel();
            }
        }
        if (current == null) {
            current = windowRect(fromId, source);
            // A source that was just hidden (a dismissed overlay) has collapsed to zero size; fly
            // from where its own last flight landed instead.
            if (current[2] < 1f && prior != null) {
                current = prior.to.clone();
            }
        }
        HeroFlight replaced = heroFlights.remove(toId);
        if (replaced != null && replaced.animator != null) {
            replaced.animator.cancel();
        }
        target.setScaleX(1f);
        target.setScaleY(1f);
        target.setTranslationX(0f);
        target.setTranslationY(0f);
        final float[] dest = windowRect(toId, target);
        if (dest[2] < 1f || current[2] < 1f) {
            return;
        }
        float lengthSq = 0f;
        float along = 0f;
        for (int i = 0; i < 3; i++) {
            float d = dest[i] - current[i];
            lengthSq += d * d;
            along += velocity[i] * d;
        }
        final float launch = lengthSq > 1e-3f ? along / lengthSq : 0f;
        final float scale0 = current[2] / dest[2];
        final float tx0 = current[0] - dest[0];
        final float ty0 = current[1] - dest[1];
        final float r0 = current[3];
        final float r1 = dest[3];
        final float settle = HeroFlight.settle(response, zeta);
        final float resp = response;
        final float z = zeta;

        final float sourceAlpha = source.getAlpha();
        source.setAlpha(0f);
        final boolean clipped = target.getClipToOutline();
        final ViewOutlineProvider provider = target.getOutlineProvider();
        final float elevation = target.getTranslationZ();
        final float[] radius = {r0};
        target.setOutlineProvider(new ViewOutlineProvider() {
            @Override
            public void getOutline(View view, Outline outline) {
                // The outline is in unscaled view space; divide so the visible radius is exact.
                float s = Math.max(0.01f, view.getScaleX());
                outline.setRoundRect(0, 0, view.getWidth(), view.getHeight(), radius[0] / s);
            }
        });
        target.setClipToOutline(true);
        target.setTranslationZ(elevation + 1000f);

        HeroFlight flight = new HeroFlight();
        flight.startedMs = now;
        flight.from = current;
        flight.to = dest;
        flight.response = response;
        flight.zeta = zeta;
        flight.velocity = launch;
        ValueAnimator anim = ValueAnimator.ofFloat(0f, 1f);
        anim.setDuration((long) (settle * 1000f));
        anim.setInterpolator(p -> 1f - HeroFlight.state(resp, z, launch, p * settle)[0]);
        anim.addUpdateListener(a -> {
            float p = (float) a.getAnimatedValue();
            float s = scale0 + (1f - scale0) * p;
            target.setScaleX(s);
            target.setScaleY(s);
            target.setTranslationX(tx0 * (1f - p));
            target.setTranslationY(ty0 * (1f - p));
            radius[0] = r0 + (r1 - r0) * p;
            target.invalidateOutline();
        });
        anim.addListener(new android.animation.AnimatorListenerAdapter() {
            @Override
            public void onAnimationEnd(Animator a) {
                source.setAlpha(sourceAlpha);
                target.setScaleX(1f);
                target.setScaleY(1f);
                target.setTranslationX(0f);
                target.setTranslationY(0f);
                target.setOutlineProvider(provider);
                target.setClipToOutline(clipped);
                target.setTranslationZ(elevation);
            }
        });
        flight.animator = anim;
        heroFlights.put(toId, flight);
        pace(target, (long) (settle * 1000f));
        anim.start();
    }

    // ---------------------------------------------------------------------------------------
    // Touch feedback, rubber band, predictive back and anchored surfaces (mirrors
    // scion-ios/src/mounter/feedback.rs and scion_layout::motion).
    // ---------------------------------------------------------------------------------------

    private final HashMap<Long, Long> swipeHandlers = new HashMap<>();
    private final HashMap<Long, long[]> anchors = new HashMap<>();
    private final HashMap<Long, Float> anchorGaps = new HashMap<>();
    private long predictiveBackId;

    /** scion_layout::motion::rubber_band. */
    private static float rubberBand(float overshoot, float limit) {
        if (limit <= 0f) {
            return 0f;
        }
        float x = Math.abs(overshoot);
        float banded = limit * (1f - 1f / (x * 0.55f / limit + 1f));
        return Math.copySign(banded, overshoot);
    }

    /** Ripple = native RippleDrawable from the touch hotspot; compress / bloom = PressDrawable. */
    private void applyTouchFeedback(long id, View v, int style, int rgba) {
        if (Build.VERSION.SDK_INT < 23) {
            return;
        }
        Float r = cornerRadii.get(id);
        float radiusPx = r != null ? r * density : 0f;
        int argb = rgbaToArgb(rgba);
        if (style == 0) {
            GradientDrawable mask = new GradientDrawable();
            mask.setColor(Color.WHITE);
            mask.setCornerRadius(radiusPx);
            v.setForeground(new android.graphics.drawable.RippleDrawable(
                    android.content.res.ColorStateList.valueOf(argb), null, mask));
        } else {
            v.setForeground(new PressDrawable(style, argb, radiusPx, density));
        }
    }

    /**
     * Compress (style 1): 1px active ring + 0.97 scale while pressed. Bloom (style 2): a soft
     * radial highlight at the hotspot. Driven by the View's pressed state and touch hotspot.
     */
    private static final class PressDrawable extends Drawable {
        private final int style;
        private final int argb;
        private final float radius;
        private final float density;
        private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private float hx;
        private float hy;
        private boolean pressed;
        private float level;
        private ValueAnimator anim;

        PressDrawable(int style, int argb, float radius, float density) {
            this.style = style;
            this.argb = argb;
            this.radius = radius;
            this.density = density;
        }

        @Override
        public boolean isStateful() {
            return true;
        }

        @Override
        public void setHotspot(float x, float y) {
            hx = x;
            hy = y;
        }

        @Override
        protected boolean onStateChange(int[] state) {
            boolean now = false;
            for (int s : state) {
                if (s == android.R.attr.state_pressed) {
                    now = true;
                }
            }
            if (now == pressed) {
                return false;
            }
            pressed = now;
            Callback cb = getCallback();
            if (style == 1 && cb instanceof View) {
                ((View) cb).animate().scaleX(now ? 0.97f : 1f).scaleY(now ? 0.97f : 1f)
                        .setDuration(now ? 120 : 260).setInterpolator(springInterpolator(now ? 1f : 0.8f)).start();
            }
            if (anim != null) {
                anim.cancel();
            }
            anim = ValueAnimator.ofFloat(level, now ? 1f : 0f);
            anim.setDuration(now ? 110 : 240);
            anim.addUpdateListener(a -> {
                level = (float) a.getAnimatedValue();
                invalidateSelf();
            });
            anim.start();
            return true;
        }

        @Override
        public void draw(Canvas canvas) {
            if (level <= 0.001f) {
                return;
            }
            android.graphics.Rect b = getBounds();
            int alpha = Math.round(Color.alpha(argb) * level);
            int color = (argb & 0x00FFFFFF) | (alpha << 24);
            if (style == 1) {
                paint.setShader(null);
                paint.setStyle(Paint.Style.STROKE);
                paint.setStrokeWidth(Math.max(1f, density));
                paint.setColor(color);
                float inset = paint.getStrokeWidth() / 2f;
                canvas.drawRoundRect(new RectF(b.left + inset, b.top + inset, b.right - inset, b.bottom - inset),
                        radius, radius, paint);
            } else {
                float reach = Math.max(24f * density, Math.min(b.width(), b.height()) * 0.75f);
                paint.setStyle(Paint.Style.FILL);
                paint.setShader(new android.graphics.RadialGradient(hx, hy, reach,
                        new int[] {color, color & 0x00FFFFFF}, null, Shader.TileMode.CLAMP));
                canvas.save();
                android.graphics.Path clip = new android.graphics.Path();
                clip.addRoundRect(new RectF(b), radius, radius, android.graphics.Path.Direction.CW);
                canvas.clipPath(clip);
                canvas.drawRect(b, paint);
                canvas.restore();
            }
        }

        @Override
        public void setAlpha(int alpha) {
            paint.setAlpha(alpha);
        }

        @Override
        public void setColorFilter(ColorFilter filter) {
            paint.setColorFilter(filter);
        }

        @Override
        public int getOpacity() {
            return PixelFormat.TRANSLUCENT;
        }
    }

    /** One-axis drag with asymptotic resistance past `limitPx`; springs home with velocity. */
    private void attachRubberBand(View v, boolean horizontal, float limitPx, float response, float damping) {
        final float[] start = new float[2];
        final ScionVelocity tracker = new ScionVelocity();
        v.setOnTouchListener((view, e) -> {
            switch (e.getActionMasked()) {
                case MotionEvent.ACTION_DOWN:
                    start[0] = e.getRawX();
                    start[1] = e.getRawY();
                    view.animate().cancel();
                    tracker.reset();
                    tracker.addMovement(e, true);
                    pace(view, 1000);
                    return true;
                case MotionEvent.ACTION_MOVE: {
                    // Every batched digitizer sample, not just the latest.
                    tracker.addMovement(e, true);
                    pace(view, 250);
                    float raw = horizontal ? e.getRawX() - start[0] : e.getRawY() - start[1];
                    float d = Math.abs(raw) <= limitPx ? raw
                            : Math.copySign(limitPx + rubberBand(Math.abs(raw) - limitPx, limitPx), raw);
                    if (horizontal) {
                        view.setTranslationX(d);
                    } else {
                        view.setTranslationY(d);
                    }
                    return true;
                }
                case MotionEvent.ACTION_UP:
                case MotionEvent.ACTION_CANCEL: {
                    float current = horizontal ? view.getTranslationX() : view.getTranslationY();
                    if (e.getActionMasked() == MotionEvent.ACTION_UP) {
                        tracker.addMovement(e, true);
                    }
                    float[] v2 = tracker.velocity();
                    float velocity = horizontal ? v2[0] : v2[1];
                    final float launch = Math.abs(current) > 1f ? -velocity / current : 0f;
                    final float settle = HeroFlight.settle(response, damping);
                    ValueAnimator home = ValueAnimator.ofFloat(0f, 1f);
                    home.setDuration((long) (settle * 1000f));
                    home.setInterpolator(p -> 1f - HeroFlight.state(response, damping, launch, p * settle)[0]);
                    home.addUpdateListener(a -> {
                        float p = (float) a.getAnimatedValue();
                        if (horizontal) {
                            view.setTranslationX(current * (1f - p));
                        } else {
                            view.setTranslationY(current * (1f - p));
                        }
                    });
                    pace(view, (long) (settle * 1000f));
                    home.start();
                    return true;
                }
                default:
                    return false;
            }
        });
    }

    private View predictiveBackView() {
        if (predictiveBackId == 0) {
            return null;
        }
        View v = views.get(predictiveBackId);
        return v != null && v.isShown() ? v : null;
    }

    /** Android 14 system back progress (0..1) applied to the visible predictive-back screen. */
    public void predictiveBackProgress(float progress) {
        View v = predictiveBackView();
        if (v == null) {
            return;
        }
        float p = Math.max(0f, Math.min(1f, progress));
        float eased = 1f - (1f - p) * (1f - p);
        float scale = 1f - 0.10f * eased;
        final float radius = 32f * density * eased;
        v.setScaleX(scale);
        v.setScaleY(scale);
        v.setTranslationX(p * 16f * density);
        v.setOutlineProvider(new android.view.ViewOutlineProvider() {
            @Override
            public void getOutline(View view, Outline outline) {
                outline.setRoundRect(0, 0, view.getWidth(), view.getHeight(), radius);
            }
        });
        v.setClipToOutline(true);
    }

    /** Springs the predictive-back screen home (cancelled gesture, or after committing). */
    public void predictiveBackCancelled() {
        View v = predictiveBackView();
        if (v != null) {
            resetPredictiveBack(v, false);
        }
    }

    private void resetPredictiveBack(View v, boolean committed) {
        v.animate().scaleX(1f).scaleY(1f).translationX(0f)
                .setDuration(committed ? 200 : 380).setInterpolator(springInterpolator(committed ? 1f : 0.8f))
                .withEndAction(() -> {
                    v.setClipToOutline(false);
                    v.setOutlineProvider(android.view.ViewOutlineProvider.BACKGROUND);
                })
                .start();
    }

    /** Positions an anchored overlay surface next to its anchor (scion_layout::place_anchored). */
    private void fitAnchor(long id) {
        View surface = views.get(id);
        long[] a = anchors.get(id);
        View anchor = a == null ? null : views.get(a[0]);
        if (surface == null || anchor == null || !surface.isShown()) {
            return;
        }
        surface.setTranslationX(0f);
        surface.setTranslationY(0f);
        int[] al = new int[2];
        int[] sl = new int[2];
        anchor.getLocationInWindow(al);
        surface.getLocationInWindow(sl);
        View root = surface.getRootView();
        float margin = 8f * density;
        float bx = margin;
        float by = margin;
        float bw = root.getWidth() - 2f * margin;
        float bh = root.getHeight() - 2f * margin;
        if (Build.VERSION.SDK_INT >= 23 && root.getRootWindowInsets() != null) {
            android.view.WindowInsets in = root.getRootWindowInsets();
            by += in.getSystemWindowInsetTop();
            bh -= in.getSystemWindowInsetTop() + in.getSystemWindowInsetBottom();
        }
        float gap = anchorGaps.containsKey(id) ? anchorGaps.get(id) : 0f;
        float w = surface.getWidth();
        float h = surface.getHeight();
        float below = al[1] + anchor.getHeight() + gap;
        float above = al[1] - gap - h;
        boolean fitsBelow = below + h <= by + bh;
        boolean fitsAbove = above >= by;
        float y = (fitsBelow || !fitsAbove) ? Math.max(by, Math.min(below, by + bh - h)) : above;
        float maxX = Math.max(bx, bx + bw - w);
        float x = al[0] + w > bx + bw
                ? Math.max(bx, Math.min(al[0] + anchor.getWidth() - w, maxX))
                : Math.max(bx, Math.min(al[0], maxX));
        surface.setTranslationX(x - sl[0]);
        surface.setTranslationY(y - sl[1]);
    }

    /** Re-fits every anchored surface (called after each batch, once frames are applied). */
    private void fitAnchors() {
        for (Long id : anchors.keySet()) {
            fitAnchor(id);
        }
    }

    /** Shared AGSL prelude: uniforms (sizes in dp) and noise helpers for every shader preset. */
    private static final String AGSL_PRELUDE =
            "uniform float2 size; uniform float time; uniform float intensity; uniform float density;\n"
            + "uniform float4 c0; uniform float4 c1; uniform float4 c2;\n"
            + "uniform float2 touch; uniform float touchAge;\n"
            + "float hash21(float2 p) { p = fract(p * float2(123.34, 456.21)); p += dot(p, p + 45.32);"
            + " return fract(p.x * p.y); }\n"
            + "float vnoise(float2 p) { float2 i = floor(p); float2 f = fract(p);"
            + " float2 w = f * f * (3.0 - 2.0 * f);"
            + " return mix(mix(hash21(i), hash21(i + float2(1.0, 0.0)), w.x),"
            + " mix(hash21(i + float2(0.0, 1.0)), hash21(i + float2(1.0, 1.0)), w.x), w.y); }\n"
            + "float fbm(float2 p) { float v = 0.0; float a = 0.5;"
            + " for (int i = 0; i < 4; i++) { v += a * vnoise(p); p = p * 2.03 + 17.0; a *= 0.5; }"
            + " return v; }\n"
            + "half4 pm(float3 rgb, float a) { return half4(half3(rgb * a), half(a)); }\n"
            + "float sq(float x) { return x * x; }\n";

    /** Fragment bodies per preset code (aurora, ripple, foil, grain); mirror scion-ios's MSL. */
    private static final String[] AGSL_MAIN = {
        "half4 main(float2 fc) { float2 uv = fc / density / size;"
            + " float2 p = uv * float2(size.x / max(size.y, 1.0), 1.0) * 1.6; float t = time * 0.12;"
            + " float2 q = float2(fbm(p + t), fbm(p + float2(5.2, 1.3) - t));"
            + " float n = fbm(p + 2.5 * q + float2(t * 0.7, -t * 0.4)); float m = smoothstep(0.25, 0.85, n);"
            + " float3 col = mix(c0.rgb, c1.rgb, m);"
            + " col = mix(col, c2.rgb, smoothstep(0.5, 0.95, q.x) * intensity);"
            + " return pm(col, mix(c0.a, c1.a, m)); }",
        "half4 main(float2 fc) { float2 uv = fc / density / size;"
            + " float drift = 0.08 * sin(time * 0.6 + uv.x * 3.0);"
            + " float3 col = mix(c0.rgb, c1.rgb, clamp(uv.y * 0.85 + drift, 0.0, 1.0));"
            + " float d = distance(fc / density, touch); float reach = max(size.x, size.y);"
            + " float r = touchAge * reach * 1.4;"
            + " float ring = exp(-sq((d - r) / 22.0)) * exp(-touchAge * 2.4);"
            + " float glow = exp(-sq(d / (reach * 0.35))) * exp(-touchAge * 5.0) * 0.5;"
            + " col = mix(col, c2.rgb, clamp((ring + glow) * intensity, 0.0, 1.0));"
            + " return pm(col, max(c0.a, c1.a)); }",
        "half4 main(float2 fc) { float2 uv = fc / density / size; float3 base = mix(c0.rgb, c1.rgb, uv.y);"
            + " float band = uv.x * 1.3 + uv.y * 0.9 - time * 0.25;"
            + " float3 irid = 0.5 + 0.5 * cos(6.28318 * (band + float3(0.0, 0.33, 0.67)));"
            + " irid = mix(irid, c2.rgb, 0.35); float grain = vnoise(uv * size * 0.025) * 0.12;"
            + " float spec = pow(max(0.0, sin(band * 3.14159)), 24.0);"
            + " float3 col = mix(base, irid, (0.35 + grain) * intensity) + spec * intensity * 0.6;"
            + " return pm(min(col, float3(1.0)), mix(c0.a, c1.a, uv.y)); }",
        "half4 main(float2 fc) { float2 cell = floor(fc / density);"
            + " float n = hash21(cell + floor(time * 24.0) * 17.13) * 2.0 - 1.0;"
            + " float a = abs(n) * intensity * 0.18 * c0.a;"
            + " return pm(n > 0.0 ? float3(1.0) : c0.rgb, a); }",
    };

    /** {@code scion dev} AGSL overrides per preset code (debug builds only push them; null = built-in). */
    private static final String[] AGSL_HOT = new String[AGSL_MAIN.length];

    /** The AGSL {@code main} for {@code preset}: a {@code scion dev} override, else the built-in. */
    static String agslMain(int preset) {
        String hot = AGSL_HOT[preset];
        return hot != null ? hot : AGSL_MAIN[preset];
    }

    private static int shaderPresetIndex(String name) {
        switch (name) {
            case "aurora": return 0;
            case "ripple": return 1;
            case "foil": return 2;
            case "grain": return 3;
            default: return -1;
        }
    }

    /**
     * {@code scion dev}: swaps preset {@code name}'s AGSL {@code main} (aurora, ripple, foil, grain)
     * and rebuilds every live shader using it. Returns null, or the AGSL compiler's message (the
     * running shaders are then untouched).
     */
    public String hotSetShader(String name, String main) {
        int preset = shaderPresetIndex(name);
        if (preset < 0) {
            return "unknown shader preset `" + name + "` (expected aurora, ripple, foil or grain)";
        }
        if (Build.VERSION.SDK_INT >= 33) {
            try {
                new RuntimeShader(AGSL_PRELUDE + main);
            } catch (IllegalArgumentException e) {
                return String.valueOf(e.getMessage());
            }
        }
        AGSL_HOT[preset] = main;
        for (View v : views.values()) {
            Drawable bg = v.getBackground();
            if (bg instanceof ShaderDrawable && ((ShaderDrawable) bg).preset == preset) {
                ShaderDrawable fresh = ((ShaderDrawable) bg).copy();
                v.setBackground(fresh);
                if (v instanceof ScionFrameLayout && ((ScionFrameLayout) v).ripple == bg) {
                    ((ScionFrameLayout) v).ripple = fresh;
                }
            }
        }
        return null;
    }

    private android.widget.TextView hotBanner;

    /**
     * {@code scion dev}: shows a build or reload error in a dismissible banner above the app (on the
     * window's decor view, so the mounted tree is untouched). Tap it to dismiss.
     */
    public void hotShowError(String text) {
        hotHideError();
        android.widget.TextView banner = new android.widget.TextView(activity);
        banner.setText(text + "\n(tap to dismiss)");
        banner.setContentDescription(text);
        banner.setTextColor(Color.WHITE);
        banner.setTypeface(Typeface.MONOSPACE);
        banner.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f);
        int pad = Math.round(12f * density);
        banner.setPadding(pad, pad, pad, pad);
        GradientDrawable bg = new GradientDrawable();
        bg.setColor(0xF2B3261E);
        bg.setCornerRadius(14f * density);
        banner.setBackground(bg);
        banner.setElevation(24f * density);
        ViewGroup decor = (ViewGroup) activity.getWindow().getDecorView();
        int top = pad;
        if (Build.VERSION.SDK_INT >= 23 && decor.getRootWindowInsets() != null) {
            top += decor.getRootWindowInsets().getSystemWindowInsetTop();
        }
        FrameLayout.LayoutParams lp = new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.TOP);
        lp.setMargins(pad, top, pad, 0);
        banner.setOnClickListener(x -> hotHideError());
        decor.addView(banner, lp);
        hotBanner = banner;
    }

    /** {@code scion dev}: removes the error banner, if shown. */
    public void hotHideError() {
        if (hotBanner != null) {
            ViewGroup parent = (ViewGroup) hotBanner.getParent();
            if (parent != null) {
                parent.removeView(hotBanner);
            }
            hotBanner = null;
        }
    }

    /** {@code scion dev}: {x, y} scroll offset (px) of the scroll container {@code id}, or null. */
    public int[] hotScrollOffset(long id) {
        View v = views.get(id);
        return v == null ? null : new int[] {v.getScrollX(), v.getScrollY()};
    }

    /** {@code scion dev}: restores an offset read by {@link #hotScrollOffset} after layout. */
    public void hotSetScrollOffset(long id, int x, int y) {
        View v = views.get(id);
        if (v != null) {
            v.post(() -> v.scrollTo(x, y));
        }
    }

    /**
     * Live GPU shader background: AGSL {@code RuntimeShader} on API 33+ (redrawn every frame while
     * attached and visible, a still frame when animations are disabled), a static two-stop
     * gradient below that. Draws the view's previous background underneath.
     */
    private static final class ShaderDrawable extends Drawable {
        final Drawable base;
        final int preset;
        private final int[] rgba;
        private final float[][] colors = new float[3][];
        private final float speed;
        private final float intensity;
        private final float density;
        private final float radiusPx;
        /** Animation-clock start: {@code AnimationUtils} time is the vsync being drawn. */
        private final long start = AnimationUtils.currentAnimationTimeMillis();
        private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Object runtime;
        private float touchX;
        private float touchY;
        private long touchAt = -1;

        ShaderDrawable(Drawable base, int preset, int[] rgba, float speed, float intensity,
                float density, float radiusPx) {
            this.base = base;
            this.preset = Math.max(0, Math.min(AGSL_MAIN.length - 1, preset));
            this.rgba = rgba.clone();
            for (int i = 0; i < 3; i++) {
                int c = rgba[i];
                colors[i] = new float[] {((c >>> 24) & 0xFF) / 255f, ((c >>> 16) & 0xFF) / 255f,
                        ((c >>> 8) & 0xFF) / 255f, (c & 0xFF) / 255f};
            }
            this.speed = Math.max(0f, speed);
            this.intensity = Math.max(0f, Math.min(1f, intensity));
            this.density = Math.max(0.5f, density);
            this.radiusPx = radiusPx;
            Object shader = null;
            if (Build.VERSION.SDK_INT >= 33) {
                try {
                    RuntimeShader rs = new RuntimeShader(AGSL_PRELUDE + agslMain(this.preset));
                    paint.setShader(rs);
                    shader = rs;
                } catch (IllegalArgumentException e) {
                    Log.w("Scion", "AGSL compile failed; using gradient fallback", e);
                }
            }
            runtime = shader;
        }

        /** The same shader rebuilt from the current AGSL source ({@code scion dev}). */
        ShaderDrawable copy() {
            return new ShaderDrawable(base, preset, rgba, speed, intensity, density, radiusPx);
        }

        void touch(float x, float y) {
            touchX = x;
            touchY = y;
            touchAt = AnimationUtils.currentAnimationTimeMillis();
            invalidateSelf();
        }

        private static void uniform(RuntimeShader s, String name, float... v) {
            try {
                s.setFloatUniform(name, v);
            } catch (IllegalArgumentException ignored) {
                // Uniform optimized out of this preset.
            }
        }

        @Override
        public void draw(Canvas canvas) {
            Rect b = getBounds();
            if (base != null) {
                base.setBounds(b);
                base.draw(canvas);
            }
            if (b.isEmpty()) {
                return;
            }
            if (Build.VERSION.SDK_INT >= 33 && runtime != null) {
                RuntimeShader s = (RuntimeShader) runtime;
                boolean still = !ValueAnimator.areAnimatorsEnabled();
                // The frame time of the vsync being drawn, not wall-clock time: `time` advances by
                // exactly one frame per frame at 60, 120, 144 or 240Hz.
                long now = AnimationUtils.currentAnimationTimeMillis();
                float t = still ? 3f : (now - start) / 1000f * speed + 3f;
                float age = (touchAt < 0 || still) ? 1000f : (now - touchAt) / 1000f;
                uniform(s, "size", b.width() / density, b.height() / density);
                uniform(s, "time", t);
                uniform(s, "intensity", intensity);
                uniform(s, "density", density);
                uniform(s, "c0", colors[0]);
                uniform(s, "c1", colors[1]);
                uniform(s, "c2", colors[2]);
                uniform(s, "touch", touchX / density, touchY / density);
                uniform(s, "touchAge", age);
                canvas.drawRect(b, paint);
                boolean touching = age < 1.6f;
                if (!still && (speed > 0f || touching)) {
                    Callback host = getCallback();
                    if (host instanceof View && (touching || !powerSave)) {
                        // A live touch is interactive; ambient motion asks for the panel maximum
                        // unless Battery Saver is on (then the default vote and a 30Hz redraw).
                        voteHigh((View) host, touching ? 1600 : 250);
                    }
                    if (powerSave && !touching) {
                        // Battery Saver: ambient shaders run at LOW_POWER_AMBIENT_HZ.
                        scheduleSelf(this::invalidateSelf, SystemClock.uptimeMillis() + (long) (1000f / LOW_POWER_AMBIENT_HZ));
                    } else {
                        invalidateSelf();
                    }
                }
            } else if (preset != 3) {
                paint.setShader(new LinearGradient(b.left, b.top, b.right, b.bottom,
                        argb(colors[0]), argb(colors[1]), Shader.TileMode.CLAMP));
                canvas.drawRect(b, paint);
            }
        }

        private static int argb(float[] c) {
            return Color.argb(Math.round(c[3] * 255f), Math.round(c[0] * 255f),
                    Math.round(c[1] * 255f), Math.round(c[2] * 255f));
        }

        @Override
        public void getOutline(Outline outline) {
            outline.setRoundRect(getBounds(), radiusPx);
        }

        @Override
        public void setAlpha(int alpha) {
            paint.setAlpha(alpha);
        }

        @Override
        public void setColorFilter(ColorFilter filter) {
            paint.setColorFilter(filter);
        }

        @Override
        public int getOpacity() {
            return PixelFormat.TRANSLUCENT;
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
        final ScionVelocity velocity = new ScionVelocity();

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
                    velocity.reset();
                    velocity.addMovement(e, false);
                    return false;
                case MotionEvent.ACTION_MOVE: {
                    velocity.addMovement(e, false);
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
                    velocity.addMovement(e, false);
                    pace(content, 250);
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
                    if (e.getActionMasked() == MotionEvent.ACTION_UP) {
                        velocity.addMovement(e, false);
                    }
                    // Same thresholds as iOS, in dp/s.
                    float vx = velocity.velocity()[0] / density;
                    float x = content.getTranslationX();
                    boolean open = (x < -reveal * 0.5f && vx < 400f) || vx < -500f;
                    final float target = open ? -reveal : 0f;
                    // The flick's speed carries into Spring::snappy (distances-to-target per second).
                    final float from = x;
                    final float distance = target - from;
                    final float launch = Math.abs(distance) > 1f ? (vx * density) / distance : 0f;
                    final float response = 0.28f;
                    final float zeta = 0.82f;
                    final float settle = HeroFlight.settle(response, zeta);
                    ValueAnimator release = ValueAnimator.ofFloat(0f, 1f);
                    release.setDuration((long) (settle * 1000f));
                    release.setInterpolator(p -> 1f - HeroFlight.state(response, zeta, launch, p * settle)[0]);
                    release.addUpdateListener(a -> content.setTranslationX(from + distance * (float) a.getAnimatedValue()));
                    pace(content, (long) (settle * 1000f));
                    release.start();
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
        /** Touch-ripple shader fed every touch-down (observed here; never consumed). */
        ShaderDrawable ripple;
        /** Overlay scrim: its tap only dismisses when the touch-down landed on the backdrop. */
        boolean backdrop;
        float downX;
        float downY;

        ScionFrameLayout(android.content.Context context) {
            super(context);
        }

        @Override
        public boolean onInterceptTouchEvent(MotionEvent e) {
            if (e.getActionMasked() == MotionEvent.ACTION_DOWN) {
                downX = e.getX();
                downY = e.getY();
                if (ripple != null) {
                    ripple.touch(e.getX(), e.getY());
                }
            }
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
        unmountPlatformView(id);
        View view = views.remove(id);
        richTexts.remove(id);
        appliedTextStyles.remove(id);
        appliedBackgrounds.remove(id);
        appliedAccessibility.remove(id);
        cornerRadii.remove(id);
        swipeHandlers.remove(id);
        anchors.remove(id);
        anchorGaps.remove(id);
        if (predictiveBackId == id) {
            predictiveBackId = 0;
        }
        wantedImages.remove(id);
        imageTokens.remove(id);
        scrollHandlers.remove(id);
        HeroFlight flight = heroFlights.remove(id);
        if (flight != null && flight.animator != null) {
            flight.animator.cancel();
        }
        navigationHandlers.remove(id);
        imagePlaceholders.remove(id);
        WebView web = webViews.remove(id);
        childHosts.remove(id);
        textWatchers.remove(id);
        boundListSlots.remove(id);
        if (view != null && view.getParent() instanceof ViewGroup) {
            ((ViewGroup) view.getParent()).removeView(view);
        }
        if (web != null) {
            web.stopLoading();
            web.clearCache(true);
            web.destroy();
            if (webViews.isEmpty()) {
                CookieManager.getInstance().removeAllCookies(null);
                WebStorage.getInstance().deleteAllData();
            }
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
        if (view instanceof ImageView) {
            imageFrameChanged(id, (ImageView) view, wPx, hPx);
        }

        int prevX = 0;
        int prevY = 0;
        boolean hadPrev = false;
        FrameLayout.LayoutParams lp = null;
        if (view.getLayoutParams() instanceof FrameLayout.LayoutParams) {
            lp = (FrameLayout.LayoutParams) view.getLayoutParams();
            if (lp.width == wPx
                    && lp.height == hPx
                    && lp.leftMargin == xPx
                    && lp.topMargin == yPx
                    && lp.gravity == (Gravity.TOP | Gravity.START)) {
                return;
            }
            prevX = lp.leftMargin;
            prevY = lp.topMargin;
            hadPrev = lp.width > 0 || lp.height > 0;
            lp.width = wPx;
            lp.height = hPx;
            lp.gravity = Gravity.TOP | Gravity.START;
            lp.leftMargin = xPx;
            lp.topMargin = yPx;
        } else {
            lp = new FrameLayout.LayoutParams(wPx, hPx, Gravity.TOP | Gravity.START);
            lp.leftMargin = xPx;
            lp.topMargin = yPx;
        }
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
        ViewGroup.LayoutParams existing = content.getLayoutParams();
        boolean firstSize = existing == null || existing.width <= 0;
        if (existing instanceof FrameLayout.LayoutParams) {
            FrameLayout.LayoutParams lp = (FrameLayout.LayoutParams) existing;
            if (lp.width == wPx
                    && lp.height == hPx
                    && content.getMinimumWidth() == wPx
                    && content.getMinimumHeight() == hPx) {
                return;
            }
            lp.width = wPx;
            lp.height = hPx;
            lp.gravity = Gravity.TOP | Gravity.START;
            content.setLayoutParams(lp);
        } else {
            FrameLayout.LayoutParams lp =
                    new FrameLayout.LayoutParams(wPx, hPx, Gravity.TOP | Gravity.START);
            content.setLayoutParams(lp);
        }
        // Scroll views ignore the size above along the axis they scroll.
        content.setMinimumWidth(wPx);
        content.setMinimumHeight(hPx);
        if (rtl && firstSize && content.getParent() instanceof HorizontalScrollView) {
            // Right-to-left content starts at its right edge.
            HorizontalScrollView scroll = (HorizontalScrollView) content.getParent();
            scroll.post(() -> scroll.scrollTo(Math.max(0, wPx - scroll.getWidth()), 0));
        }
    }

    /** Encoded rich text last applied per node (scion_layout::rich wire form). */
    private final HashMap<Long, String> richTexts = new HashMap<>();

    /** Scroll event handler per scroll view (dispatched from whichever listener owns the view). */
    private final HashMap<Long, Long> scrollHandlers = new HashMap<>();

    private void dispatchScroll(long id, int xPx, int yPx) {
        Long handler = scrollHandlers.get(id);
        if (handler != null) {
            activity.dispatchScroll(handler, xPx / density, yPx / density);
        }
    }

    /**
     * Decodes scion_layout::rich spans ("\u0001attrs\u0002text" per span) into a Spannable over
     * the TextView's base style: w(weight) c(RRGGBBAA) s(scale) x(strike) u(underline)
     * t(tabular) l(link, rest of attrs). Linked spans deliver a Started navigation event with
     * their target to the node's navigation handler.
     */
    private CharSequence richSpans(final long id, String encoded) {
        android.text.SpannableStringBuilder out = new android.text.SpannableStringBuilder();
        boolean hasLinks = false;
        for (String chunk : encoded.split("\u0001")) {
            if (chunk.isEmpty()) {
                continue;
            }
            int sep = chunk.indexOf('\u0002');
            String attrs = sep >= 0 ? chunk.substring(0, sep) : "";
            String body = sep >= 0 ? chunk.substring(sep + 1) : chunk;
            int start = out.length();
            out.append(body);
            int end = out.length();
            if (end == start) {
                continue;
            }
            int flags = android.text.Spanned.SPAN_EXCLUSIVE_EXCLUSIVE;
            String rest = attrs;
            while (!rest.isEmpty()) {
                if (rest.charAt(0) == 'l') {
                    final String url = rest.substring(1);
                    hasLinks = true;
                    out.setSpan(new android.text.style.ClickableSpan() {
                        @Override
                        public void onClick(View widget) {
                            Long handler = navigationHandlers.get(id);
                            if (handler != null) {
                                activity.dispatchNavigation(handler, 0, url);
                            }
                        }

                        @Override
                        public void updateDrawState(TextPaint ds) {
                            // Keep the span's own color / underline (set by sibling spans).
                        }
                    }, start, end, flags);
                    break;
                }
                int semi = rest.indexOf(';');
                String item = semi >= 0 ? rest.substring(0, semi) : rest;
                rest = semi >= 0 ? rest.substring(semi + 1) : "";
                if (item.isEmpty()) {
                    continue;
                }
                String value = item.substring(1);
                try {
                    switch (item.charAt(0)) {
                        case 'w': {
                            int w = Integer.parseInt(value);
                            if (Build.VERSION.SDK_INT >= 28) {
                                out.setSpan(new android.text.style.TypefaceSpan(
                                        Typeface.create(Typeface.DEFAULT, Math.max(1, Math.min(1000, w)), false)),
                                        start, end, flags);
                            } else if (w >= 600) {
                                out.setSpan(new android.text.style.StyleSpan(Typeface.BOLD), start, end, flags);
                            }
                            break;
                        }
                        case 'c':
                            out.setSpan(new android.text.style.ForegroundColorSpan(
                                    rgbaToArgb((int) Long.parseLong(value, 16))), start, end, flags);
                            break;
                        case 's':
                            out.setSpan(new android.text.style.RelativeSizeSpan(Float.parseFloat(value)),
                                    start, end, flags);
                            break;
                        case 'x':
                            out.setSpan(new android.text.style.StrikethroughSpan(), start, end, flags);
                            break;
                        case 'u':
                            out.setSpan(new android.text.style.UnderlineSpan(), start, end, flags);
                            break;
                        case 't':
                            out.setSpan(new TabularSpan(), start, end, flags);
                            break;
                        default:
                            break;
                    }
                } catch (NumberFormatException ignored) {
                    // Malformed attribute: render the span unstyled.
                }
            }
        }
        View view = views.get(id);
        if (hasLinks && view instanceof TextView) {
            ((TextView) view).setMovementMethod(android.text.method.LinkMovementMethod.getInstance());
            ((TextView) view).setHighlightColor(Color.TRANSPARENT);
        }
        return out;
    }

    /** Tabular (fixed-width) numerals for one span. */
    private static final class TabularSpan extends android.text.style.MetricAffectingSpan {
        @Override
        public void updateMeasureState(TextPaint paint) {
            paint.setFontFeatureSettings("tnum");
        }

        @Override
        public void updateDrawState(TextPaint paint) {
            paint.setFontFeatureSettings("tnum");
        }
    }

    private void setText(long id, String text) {
        View view = views.get(id);
        if (!(view instanceof TextView)) {
            return;
        }
        TextView tv = (TextView) view;
        if (!(tv instanceof EditText) && text.startsWith("\u0001")) {
            if (!text.equals(richTexts.get(id))) {
                richTexts.put(id, text);
                tv.setText(richSpans(id, text));
            }
            return;
        }
        richTexts.remove(id);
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

    private void setTextStyle(
            long id, float fontSize, int weight, int colorRgba, String family) {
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
        float scaledSizeDp = Math.max(1f, fontSize * scale);
        int argb = rgbaToArgb(colorRgba);
        Typeface font = family == null ? null : fonts.get(fontKey(family, weight));
        Typeface targetTypeface = font != null ? font : typefaceForWeight(weight);

        AppliedTextStyle cached = appliedTextStyles.get(id);
        if (cached == null) {
            cached = new AppliedTextStyle();
            cached.sizeDp = scaledSizeDp;
            cached.colorArgb = argb;
            cached.typeface = targetTypeface;
            cached.tnum = tnum;
            appliedTextStyles.put(id, cached);
            tv.setTextSize(TypedValue.COMPLEX_UNIT_DIP, scaledSizeDp);
            tv.setTextColor(argb);
            tv.setTypeface(targetTypeface);
            tv.setFontFeatureSettings(tnum ? "tnum" : null);
            return;
        }
        if (Math.abs(cached.sizeDp - scaledSizeDp) > 1e-4f) {
            cached.sizeDp = scaledSizeDp;
            tv.setTextSize(TypedValue.COMPLEX_UNIT_DIP, scaledSizeDp);
        }
        if (cached.colorArgb != argb) {
            cached.colorArgb = argb;
            tv.setTextColor(argb);
        }
        if (!Objects.equals(cached.typeface, targetTypeface)) {
            cached.typeface = targetTypeface;
            tv.setTypeface(targetTypeface);
        }
        if (cached.tnum != tnum) {
            cached.tnum = tnum;
            tv.setFontFeatureSettings(tnum ? "tnum" : null);
        }
    }

    private static String fontKey(String family, int weight) {
        int bucket = weight >= 700 ? 700 : weight >= 600 ? 600 : weight >= 500 ? 500 : 400;
        return family + "/" + bucket;
    }

    private void registerFont(String family, int weightCode, byte[] bytes) {
        File file = null;
        try {
            file = File.createTempFile("scion-font", ".ttf", activity.getCacheDir());
            try (FileOutputStream out = new FileOutputStream(file)) {
                out.write(bytes);
            }
            fonts.put(fontKey(family, 400 + weightCode * 100), Typeface.createFromFile(file));
        } catch (IOException | RuntimeException e) {
            Log.w(TAG, "cannot load font " + family, e);
        } finally {
            if (file != null) {
                file.delete();
            }
        }
    }

    private void setFocus(View view) {
        InputMethodManager ime =
                (InputMethodManager) activity.getSystemService(Context.INPUT_METHOD_SERVICE);
        if (view != null) {
            view.requestFocus();
            ime.showSoftInput(view, InputMethodManager.SHOW_IMPLICIT);
        } else {
            View focused = activity.getCurrentFocus();
            if (focused != null) {
                focused.clearFocus();
            }
            ime.hideSoftInputFromWindow(rootContainer.getWindowToken(), 0);
        }
    }

    /** Swaps in a horizontal scroll view. Rust sends this before the view has a parent or children. */
    private void setScrollAxis(long id, int axis) {
        if (axis != AXIS_HORIZONTAL) {
            return;
        }
        HorizontalScrollView scroll = new HorizontalScrollView(activity);
        FrameLayout content = new FrameLayout(activity);
        content.setClipChildren(false);
        scroll.addView(
                content,
                new FrameLayout.LayoutParams(
                        ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.MATCH_PARENT));
        childHosts.put(id, content);
        views.put(id, scroll);
    }

    /**
     * Vertical scroll view that leaves mostly sideways drags to a horizontal one inside it. Android's
     * own {@link ScrollView} steals any drag that moves far enough vertically. Same rule as {@code
     * scion_core::ScrollAxisLock}.
     */
    private static final class VerticalScroll extends ScrollView {
        private float downX;
        private float downY;

        VerticalScroll(Context context) {
            super(context);
        }

        @Override
        public boolean onInterceptTouchEvent(MotionEvent event) {
            if (event.getActionMasked() == MotionEvent.ACTION_DOWN) {
                downX = event.getX();
                downY = event.getY();
            } else if (event.getActionMasked() == MotionEvent.ACTION_MOVE
                    && Math.abs(event.getX() - downX) > Math.abs(event.getY() - downY)) {
                return false;
            }
            return super.onInterceptTouchEvent(event);
        }
    }

    /**
     * Mounts the host view registered for {@code slot} into the node's container: it fills the
     * container (which clips to the frame Rust set and sits in z-order where the node sits).
     * With host-first gestures ({@code gestures == 1}) a touch that begins on it asks every
     * ancestor not to intercept, so a pan on a live map never scrolls the page.
     */
    private void bindPlatformView(long id, String slot, String params, int gestures) {
        unmountPlatformView(id);
        View container = views.get(id);
        View view = activity.createPlatformView(slot, params);
        if (!(container instanceof FrameLayout) || view == null) {
            Log.w(TAG, "no platform view registered for slot '" + slot + "'");
            return;
        }
        ((FrameLayout) container)
                .addView(
                        view,
                        new FrameLayout.LayoutParams(
                                ViewGroup.LayoutParams.MATCH_PARENT,
                                ViewGroup.LayoutParams.MATCH_PARENT));
        if (gestures == 1) {
            container.setOnTouchListener(
                    (v, event) -> {
                        if (event.getActionMasked() == MotionEvent.ACTION_DOWN
                                && v.getParent() != null) {
                            v.getParent().requestDisallowInterceptTouchEvent(true);
                        }
                        return false;
                    });
        }
        platformViews.put(id, new Object[] {slot, view});
    }

    private void updatePlatformView(long id, String params) {
        Object[] mounted = platformViews.get(id);
        if (mounted != null) {
            activity.updatePlatformView((View) mounted[1], (String) mounted[0], params);
        }
    }

    private void unmountPlatformView(long id) {
        Object[] mounted = platformViews.remove(id);
        if (mounted == null) {
            return;
        }
        View view = (View) mounted[1];
        activity.unmountPlatformView(view, (String) mounted[0]);
        if (view.getParent() instanceof ViewGroup) {
            ((ViewGroup) view.getParent()).removeView(view);
        }
    }

    private WebView newWebView(long id) {
        WebView web = new WebView(activity);
        WebSettings settings = web.getSettings();
        settings.setJavaScriptEnabled(true); // Sign-in and 3-D Secure pages need it.
        settings.setDomStorageEnabled(true);
        settings.setAllowFileAccess(false);
        settings.setAllowContentAccess(false);
        settings.setGeolocationEnabled(false);
        settings.setSupportMultipleWindows(false);
        settings.setMixedContentMode(WebSettings.MIXED_CONTENT_NEVER_ALLOW);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            settings.setSafeBrowsingEnabled(true);
        }
        web.setWebViewClient(
                new WebViewClient() {
                    private String failedUrl;

                    @Override
                    public WebResourceResponse shouldInterceptRequest(
                            WebView view, WebResourceRequest req) {
                        // Runs off the UI thread. Catches what shouldOverrideUrlLoading is never
                        // asked about, such as form posts, before anything is sent.
                        String url = req.getUrl().toString();
                        if (req.isForMainFrame()
                                && activity.decideNavigation(id, url) != DECISION_ALLOW) {
                            return new WebResourceResponse(
                                    "text/plain", "utf-8", new ByteArrayInputStream(new byte[0]));
                        }
                        return null;
                    }

                    @Override
                    public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest req) {
                        if (req.isForMainFrame()) {
                            return !allowNavigation(id, req.getUrl().toString());
                        }
                        // The allowlist governs where the page itself can go. Frames inside an
                        // allowed page only need a secure scheme.
                        String scheme = req.getUrl().getScheme();
                        return !"https".equals(scheme) && !"about".equals(scheme);
                    }

                    @Override
                    public void onPageStarted(WebView view, String url, Bitmap favicon) {
                        if (BLANK_PAGE.equals(url)) {
                            return;
                        }
                        if (!url.equals(failedUrl)) {
                            failedUrl = null;
                        }
                        // A server can redirect a form post without any other callback. By now the
                        // page may be showing, so replace it.
                        if (allowNavigation(id, url)) {
                            emitNavigation(id, NAVIGATION_STARTED, url);
                        } else {
                            view.stopLoading();
                            view.loadUrl(BLANK_PAGE);
                        }
                    }

                    @Override
                    public void onPageFinished(WebView view, String url) {
                        // Also called for a page that failed to load.
                        boolean failed = url.equals(failedUrl);
                        failedUrl = null;
                        if (!failed && activity.decideNavigation(id, url) == DECISION_ALLOW) {
                            emitNavigation(id, NAVIGATION_FINISHED, url);
                        }
                    }

                    @Override
                    public void onReceivedError(
                            WebView view, WebResourceRequest req, WebResourceError error) {
                        if (req.isForMainFrame()) {
                            failedUrl = req.getUrl().toString();
                            emitNavigation(id, NAVIGATION_FAILED, failedUrl);
                        }
                    }

                    @Override
                    public boolean onRenderProcessGone(
                            WebView view, RenderProcessGoneDetail detail) {
                        // Without this, Android kills the app along with the page.
                        String url = view.getUrl();
                        webViews.remove(id);
                        views.remove(id);
                        if (view.getParent() instanceof ViewGroup) {
                            ((ViewGroup) view.getParent()).removeView(view);
                        }
                        view.destroy();
                        emitNavigation(id, NAVIGATION_FAILED, url == null ? "" : url);
                        return true;
                    }
                });
        return web;
    }

    /**
     * Loads {@code url}, first clearing what an earlier session left behind. Android keeps cookies
     * for the whole app and across launches, and nothing else in it uses them.
     */
    private void loadWebView(WebView web, String url) {
        if (webViews.size() > 1 || web.getUrl() != null) {
            web.loadUrl(url);
            return;
        }
        WebStorage.getInstance().deleteAllData();
        CookieManager.getInstance()
                .removeAllCookies(
                        done -> {
                            if (webViews.containsValue(web)) {
                                web.loadUrl(url);
                            }
                        });
    }

    /** Returns whether a web view may load {@code url}, telling Rust about the ones it may not. */
    private boolean allowNavigation(long id, String url) {
        int decision = activity.decideNavigation(id, url);
        if (decision == DECISION_ALLOW) {
            return true;
        }
        boolean callback = decision == DECISION_CALLBACK;
        emitNavigation(id, callback ? NAVIGATION_CALLBACK : NAVIGATION_BLOCKED, url);
        return false;
    }

    private void emitNavigation(long id, int phase, String url) {
        Long handler = navigationHandlers.get(id);
        if (handler != null) {
            activity.dispatchNavigation(handler, phase, url);
        }
    }

    private void setBackground(
            long id, int colorRgba, float cornerRadiusDp, float borderWidthDp, int borderRgba) {
        View view = views.get(id);
        if (view == null) {
            return;
        }
        cornerRadii.put(id, cornerRadiusDp);
        int fill = rgbaToArgb(colorRgba);
        if (Color.alpha(fill) == 0 && imagePlaceholders.containsKey(id)) {
            fill = imagePlaceholders.get(id);
        }
        int borderArgb = borderWidthDp > 0f ? rgbaToArgb(borderRgba) : 0;
        boolean clip = cornerRadiusDp > 0f;

        AppliedBackground cached = appliedBackgrounds.get(id);
        android.graphics.drawable.Drawable currentBg = view.getBackground();
        boolean canReuse = cached != null && currentBg instanceof GradientDrawable;
        if (canReuse
                && cached.fillArgb == fill
                && Math.abs(cached.cornerRadiusDp - cornerRadiusDp) < 1e-4f
                && Math.abs(cached.borderWidthDp - borderWidthDp) < 1e-4f
                && cached.borderArgb == borderArgb) {
            return;
        }
        if (cached == null) {
            cached = new AppliedBackground();
            appliedBackgrounds.put(id, cached);
        }
        cached.fillArgb = fill;
        cached.cornerRadiusDp = cornerRadiusDp;
        cached.borderWidthDp = borderWidthDp;
        cached.borderArgb = borderArgb;

        if (canReuse) {
            GradientDrawable drawable = (GradientDrawable) currentBg;
            drawable.setColor(fill);
            drawable.setCornerRadius(clip ? cornerRadiusDp * density : 0f);
            drawable.setStroke(
                    borderWidthDp > 0f ? Math.max(1, dpToPx(borderWidthDp)) : 0, borderArgb);
        } else {
            GradientDrawable drawable = new GradientDrawable();
            drawable.setShape(GradientDrawable.RECTANGLE);
            drawable.setColor(fill);
            if (clip) {
                drawable.setCornerRadius(cornerRadiusDp * density);
            }
            if (borderWidthDp > 0f) {
                drawable.setStroke(Math.max(1, dpToPx(borderWidthDp)), borderArgb);
            }
            view.setBackground(drawable);
        }
        if (view.getClipToOutline() != clip) {
            view.setClipToOutline(clip);
        }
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
            int nextVis = hidden ? View.INVISIBLE : View.VISIBLE;
            if (view.getVisibility() != nextVis) {
                view.setVisibility(nextVis);
            }
            if (Math.abs(view.getAlpha() - clampedAlpha) > 1e-4f) {
                view.setAlpha(clampedAlpha);
            }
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

        if ((srcKind == 0 || srcKind == 2) && !payload.isEmpty()) {
            // Encoded bytes and URLs: off-main decode, downsampled to this node's frame.
            WantedImage prev = wantedImages.get(id);
            if (prev == null || prev.kind != srcKind || prev.mode != contentMode
                    || !prev.payload.equals(payload)) {
                wantedImages.put(id, new WantedImage(srcKind, payload, contentMode));
                imageFrameChanged(id, img, img.getWidth(), img.getHeight());
            }
            return;
        }
        wantedImages.remove(id);
        if (srcKind == 1 && !payload.isEmpty()) {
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

    // ---------------------------------------------------------------------------------------
    // Image pipeline: off-main decode + downsample to the exact frame, memory LRU + disk cache,
    // per-view tokens (recycled cells never show a stale image), and a fade-in for loads that
    // were not already in memory. Mirrors scion-ios/src/images.rs.
    // ---------------------------------------------------------------------------------------

    private static final java.util.concurrent.ExecutorService IMAGE_POOL =
            java.util.concurrent.Executors.newFixedThreadPool(3);
    private static final long DISK_BUDGET_BYTES = 128L * 1024 * 1024;

    private static final class WantedImage {
        final int kind;
        final String payload;
        final int mode;
        int reqW;
        int reqH;

        WantedImage(int kind, String payload, int mode) {
            this.kind = kind;
            this.payload = payload;
            this.mode = mode;
        }
    }

    private final HashMap<Long, WantedImage> wantedImages = new HashMap<>();
    private final HashMap<Long, Long> imageTokens = new HashMap<>();
    private long nextImageToken;
    private boolean prunedImageDisk;
    private final android.os.Handler mainHandler = new android.os.Handler(android.os.Looper.getMainLooper());
    private final android.util.LruCache<String, Bitmap> imageMemory =
            new android.util.LruCache<String, Bitmap>(
                    (int) Math.min(48L * 1024 * 1024, Runtime.getRuntime().maxMemory() / 8)) {
                @Override
                protected int sizeOf(String key, Bitmap value) {
                    return value.getByteCount();
                }
            };

    /** Starts the load once the view has a frame; re-requests if it grew by more than 10%. */
    private void imageFrameChanged(long id, ImageView view, int wPx, int hPx) {
        WantedImage wanted = wantedImages.get(id);
        if (wanted == null || wPx < 1 || hPx < 1) {
            return;
        }
        boolean grew = wanted.reqW == 0 || wPx * 10 > wanted.reqW * 11 || hPx * 10 > wanted.reqH * 11;
        if (!grew) {
            return;
        }
        wanted.reqW = wPx;
        wanted.reqH = hPx;
        final String key = (wanted.kind == 2 ? wanted.payload : "b" + wanted.payload.hashCode())
                + "|" + wPx + "x" + hPx + "|" + wanted.mode;
        Bitmap hit = imageMemory.get(key);
        if (hit != null) {
            imageTokens.remove(id);
            view.setImageBitmap(hit);
            return;
        }
        final long token = ++nextImageToken;
        imageTokens.put(id, token);
        view.setImageDrawable(null);
        final int kind = wanted.kind;
        final String payload = wanted.payload;
        final int mode = wanted.mode;
        final int tw = wPx;
        final int th = hPx;
        final File cacheDir = new File(activity.getCacheDir(), "scion-images");
        final boolean prune = !prunedImageDisk;
        prunedImageDisk = true;
        final java.lang.ref.WeakReference<ImageView> weakView = new java.lang.ref.WeakReference<>(view);
        IMAGE_POOL.execute(() -> {
            if (prune) {
                pruneImageDisk(cacheDir);
            }
            byte[] bytes = kind == 0 ? decodeBase64(payload) : readImageSource(payload, cacheDir);
            final Bitmap bmp = bytes == null ? null : decodeSampled(bytes, tw, th, mode);
            mainHandler.post(() -> {
                Long current = imageTokens.get(id);
                if (bmp != null) {
                    imageMemory.put(key, bmp);
                }
                if (current == null || current != token) {
                    return;
                }
                imageTokens.remove(id);
                ImageView target = weakView.get();
                if (target != null && bmp != null) {
                    target.setAlpha(0f);
                    target.setImageBitmap(bmp);
                    target.animate().alpha(1f).setDuration(220).start();
                }
            });
        });
    }

    private static byte[] decodeBase64(String payload) {
        try {
            return Base64.decode(payload, Base64.DEFAULT);
        } catch (IllegalArgumentException e) {
            return null;
        }
    }

    /** Reads `file://` paths directly; fetches http(s) through a size-bounded disk cache. */
    private static byte[] readImageSource(String url, File cacheDir) {
        try {
            if (url.startsWith("file://")) {
                return readAll(new java.io.FileInputStream(url.substring(7)));
            }
            File cached = new File(cacheDir, Long.toHexString(fnv(url)));
            if (cached.exists()) {
                cached.setLastModified(System.currentTimeMillis());
                return readAll(new java.io.FileInputStream(cached));
            }
            java.net.HttpURLConnection conn =
                    (java.net.HttpURLConnection) new java.net.URL(url).openConnection();
            conn.setConnectTimeout(15000);
            conn.setReadTimeout(20000);
            try {
                int status = conn.getResponseCode();
                if (status < 200 || status >= 300) {
                    return null;
                }
                byte[] body = readAll(conn.getInputStream());
                cacheDir.mkdirs();
                try (FileOutputStream out = new FileOutputStream(cached)) {
                    out.write(body);
                }
                return body;
            } finally {
                conn.disconnect();
            }
        } catch (IOException | RuntimeException e) {
            return null;
        }
    }

    private static byte[] readAll(InputStream in) throws IOException {
        try (InputStream is = in; java.io.ByteArrayOutputStream out = new java.io.ByteArrayOutputStream()) {
            byte[] buf = new byte[16 * 1024];
            int n;
            while ((n = is.read(buf)) > 0) {
                out.write(buf, 0, n);
            }
            return out.toByteArray();
        }
    }

    private static long fnv(String s) {
        long h = 0xcbf29ce484222325L;
        for (byte b : s.getBytes(java.nio.charset.StandardCharsets.UTF_8)) {
            h = (h ^ (b & 0xff)) * 0x100000001b3L;
        }
        return h;
    }

    /** Power-of-two subsample while decoding, then an exact scale to the fitted pixel size. */
    private static Bitmap decodeSampled(byte[] bytes, int tw, int th, int mode) {
        BitmapFactory.Options bounds = new BitmapFactory.Options();
        bounds.inJustDecodeBounds = true;
        BitmapFactory.decodeByteArray(bytes, 0, bytes.length, bounds);
        int iw = Math.max(1, bounds.outWidth);
        int ih = Math.max(1, bounds.outHeight);
        if (bounds.outWidth <= 0 || bounds.outHeight <= 0) {
            return null;
        }
        double scale;
        int ow;
        int oh;
        if (mode == 2) { // fill: exact frame, never upscaled
            ow = Math.min(tw, iw);
            oh = Math.min(th, ih);
        } else {
            scale = mode == 1
                    ? Math.min((double) tw / iw, (double) th / ih)
                    : Math.max((double) tw / iw, (double) th / ih);
            scale = Math.min(1.0, scale);
            ow = (int) Math.max(1, Math.round(iw * scale));
            oh = (int) Math.max(1, Math.round(ih * scale));
        }
        int sample = 1;
        while (iw / (sample * 2) >= ow && ih / (sample * 2) >= oh) {
            sample *= 2;
        }
        BitmapFactory.Options opts = new BitmapFactory.Options();
        opts.inSampleSize = sample;
        Bitmap decoded = BitmapFactory.decodeByteArray(bytes, 0, bytes.length, opts);
        if (decoded == null) {
            return null;
        }
        if (decoded.getWidth() == ow && decoded.getHeight() == oh) {
            return decoded;
        }
        Bitmap exact = Bitmap.createScaledBitmap(decoded, ow, oh, true);
        if (exact != decoded) {
            decoded.recycle();
        }
        return exact;
    }

    private static void pruneImageDisk(File dir) {
        File[] files = dir.listFiles();
        if (files == null) {
            return;
        }
        long total = 0;
        for (File f : files) {
            total += f.length();
        }
        java.util.Arrays.sort(files, (a, b) -> Long.compare(a.lastModified(), b.lastModified()));
        for (File f : files) {
            if (total <= DISK_BUDGET_BYTES) {
                break;
            }
            long len = f.length();
            if (f.delete()) {
                total -= len;
            }
        }
    }

    private static String accessibilityClass(int roleCode) {
        switch (roleCode) {
            case ROLE_BUTTON:
                return "android.widget.Button";
            case ROLE_IMAGE:
                return "android.widget.ImageView";
            case ROLE_INPUT:
                return "android.widget.EditText";
            case ROLE_LIST:
                return "android.widget.ListView";
            default:
                return null;
        }
    }

    private void setAccessibility(
            long id, String label, int roleCode, String hint, boolean disabled, String testId) {
        View view = views.get(id);
        if (view == null) {
            return;
        }
        AppliedAccessibility cached = appliedAccessibility.get(id);
        if (cached != null && cached.matches(label, roleCode, hint, disabled, testId)) {
            return;
        }
        if (cached == null) {
            cached = new AppliedAccessibility();
            appliedAccessibility.put(id, cached);
        }
        cached.label = label;
        cached.roleCode = roleCode;
        cached.hint = hint;
        cached.disabled = disabled;
        cached.testId = testId;
        if (label != null) {
            view.setContentDescription(label);
            view.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_YES);
        }
        // UI tests find the view by its test id: Espresso `withTagValue`, and
        // `resource-id` for UiAutomator / Maestro (`<package>:id/<testId>`) through the node
        // info below. The spoken label stays what `contentDescription` says.
        final String resourceName = testId == null ? null : activity.getPackageName() + ":id/" + testId;
        if (testId != null) {
            view.setTag(testId);
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            view.setAccessibilityHeading(roleCode == ROLE_HEADER);
        }
        view.setAccessibilityLiveRegion(
                roleCode == ROLE_ALERT
                        ? View.ACCESSIBILITY_LIVE_REGION_ASSERTIVE
                        : View.ACCESSIBILITY_LIVE_REGION_NONE);
        view.setAccessibilityDelegate(
                new View.AccessibilityDelegate() {
                    @Override
                    public void onInitializeAccessibilityNodeInfo(
                            View host, AccessibilityNodeInfo info) {
                        super.onInitializeAccessibilityNodeInfo(host, info);
                        if (resourceName != null) {
                            info.setViewIdResourceName(resourceName);
                        }
                        String className = accessibilityClass(roleCode);
                        if (className != null) {
                            info.setClassName(className);
                        }
                        if (disabled) {
                            info.setEnabled(false);
                        }
                        if (hint == null) {
                            return;
                        }
                        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                            info.setHintText(hint);
                        }
                        if (host.isClickable()) {
                            // TalkBack reads this as "double tap to <hint>".
                            info.addAction(
                                    new AccessibilityNodeInfo.AccessibilityAction(
                                            AccessibilityNodeInfo.ACTION_CLICK, hint));
                        }
                    }
                });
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

    /**
     * Whether a touch at ({@code x}, {@code y}) in {@code group}'s space reaches the scrim: no
     * visible view with a painted background lies under it (mirrors iOS's backdrop delegate).
     */
    private static boolean isBackdrop(ViewGroup group, float x, float y) {
        for (int i = group.getChildCount() - 1; i >= 0; i--) {
            View child = group.getChildAt(i);
            if (child.getVisibility() != View.VISIBLE
                    || x < child.getLeft() || x >= child.getRight()
                    || y < child.getTop() || y >= child.getBottom()) {
                continue;
            }
            android.graphics.drawable.Drawable bg = child.getBackground();
            boolean painted = bg != null
                    && !(bg instanceof android.graphics.drawable.ColorDrawable
                            && Color.alpha(((android.graphics.drawable.ColorDrawable) bg).getColor()) == 0);
            if (painted) {
                return false;
            }
            if (child instanceof ViewGroup
                    && !isBackdrop((ViewGroup) child, x - child.getLeft(), y - child.getTop())) {
                return false;
            }
        }
        return true;
    }

    private void bindEvent(long id, int eventKind, long handlerId) {
        View view = views.get(id);
        if (view == null) {
            return;
        }
        if (eventKind == EVENT_TAP) {
            view.setClickable(true);
            view.setOnClickListener(v -> {
                if (v instanceof ScionFrameLayout && ((ScionFrameLayout) v).backdrop) {
                    ScionFrameLayout overlay = (ScionFrameLayout) v;
                    if (!isBackdrop(overlay, overlay.downX, overlay.downY)) {
                        return;
                    }
                }
                activity.dispatchClick(handlerId);
            });
        } else if (eventKind == EVENT_SCROLL && Build.VERSION.SDK_INT >= 23) {
            // Every scroll change (recyclers rebind as rows cross the window), in dp. A parallax
            // header attached later shares this listener via `scrollHandlers`.
            scrollHandlers.put(id, handlerId);
            view.setOnScrollChangeListener((v, x, y, ox, oy) -> dispatchScroll(id, x, y));
        } else if (eventKind == EVENT_SWIPE) {
            // Delivered by predictive back (handleBackPress) for the bound screen.
            swipeHandlers.put(id, handlerId);
        } else if (eventKind == EVENT_LONG_PRESS) {
            view.setOnLongClickListener(
                    v -> {
                        activity.dispatchSimple(handlerId);
                        return true;
                    });
        } else if (eventKind == EVENT_NAVIGATION) {
            navigationHandlers.put(id, handlerId);
        } else if (eventKind == EVENT_SUBMIT && view instanceof EditText) {
            ((EditText) view)
                    .setOnEditorActionListener(
                            (v, action, key) -> {
                                // A hardware Enter key reports both its press and its release.
                                if (key == null
                                        || (key.getAction() == KeyEvent.ACTION_DOWN
                                                && key.getRepeatCount() == 0)) {
                                    activity.dispatchSimple(handlerId);
                                }
                                return true;
                            });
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
