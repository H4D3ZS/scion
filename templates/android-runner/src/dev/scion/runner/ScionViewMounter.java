package dev.scion.runner;

import android.content.Context;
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
import java.util.ArrayDeque;
import java.util.ArrayList;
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
    private static final int OP_SET_SCROLL_AXIS = 30;
    private static final int OP_LOAD_WEB_VIEW = 31;
    private static final int OP_BIND_PLATFORM_VIEW = 32;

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
    private static final int EVENT_SUBMIT = 4;
    private static final int EVENT_LONG_PRESS = 5;
    private static final int EVENT_NAVIGATION = 9;

    private static final String TAG = "Scion";
    private static final String BLANK_PAGE = "about:blank";


    private final ScionActivity activity;
    private final FrameLayout rootContainer;
    private final HashMap<Long, View> views = new HashMap<>();
    private final HashMap<Long, ViewGroup> childHosts = new HashMap<>();
    private final HashMap<Long, TextWatcher> textWatchers = new HashMap<>();
    private final HashMap<Integer, ArrayDeque<View>> templatePools = new HashMap<>();
    private final HashMap<Long, HashMap<Integer, View>> boundListSlots = new HashMap<>();
    private final ArrayDeque<String> routeStack = new ArrayDeque<>();
    private final HashMap<Long, WebView> webViews = new HashMap<>();
    private final HashMap<Long, Long> navigationHandlers = new HashMap<>();
    private final HashMap<Long, Integer> imagePlaceholders = new HashMap<>();
    private final HashMap<String, Typeface> fonts = new HashMap<>();
    /** Strings already sent by Rust, by the id its {@code StringInterner} gave them. */
    private final SparseArray<String> internedStrings = new SparseArray<>();
    private final TextPaint measurePaint = new TextPaint(TextPaint.ANTI_ALIAS_FLAG);

    private FrameLayout activeSheetOverlay = null;
    private float density;
    private float fontScale;
    private boolean rtl = false;
    private boolean updatingTextFromRust = false;

    public ScionViewMounter(
            ScionActivity activity, FrameLayout rootContainer, float density, float fontScale) {
        this.activity = activity;
        this.rootContainer = rootContainer;
        this.density = Math.max(density, 1f);
        this.fontScale = fontScale > 0f ? fontScale : 1f;
    }

    public void updateMetrics(float density, float fontScale, boolean rtl) {
        this.rtl = rtl;
        this.density = Math.max(density, 1f);
        this.fontScale = fontScale > 0f ? fontScale : 1f;
    }

    /** Releases the views that outlive their activity unless told to stop. */
    void release() {
        for (Long id : new ArrayList<>(views.keySet())) {
            destroyView(id);
        }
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
     * Resolves this frame's string table. A slot with a non-negative id carries a new string to
     * remember under that id; {@code -(id + 1)} refers to one sent in an earlier frame.
     */
    private String[] resolveStrings(int[] stringIds, String[] values) {
        String[] resolved = new String[values.length];
        for (int i = 0; i < values.length; i++) {
            int id = stringIds[i];
            if (id >= 0) {
                internedStrings.put(id, values[i]);
                resolved[i] = values[i];
            } else {
                resolved[i] = internedStrings.get(-(id + 1));
            }
        }
        return resolved;
    }

    /** Applies an entire frame's packed {@code MutationOp} delta in a single JNI crossing. */
    public void applyBatch(
            int[] opcodes, float[] floats, int[] stringIds, String[] newStrings, byte[][] blobs) {
        if (opcodes == null || opcodes.length == 0) {
            return;
        }
        String[] strings = resolveStrings(stringIds, newStrings);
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
                    setAccessibility(id, label, roleCode, hint, disabled);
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
                    registerFont(family, weightCode, blobs[opcodes[oi++]]);
                    break;
                }
                case OP_SET_IMAGE_PLACEHOLDER: {
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    int color = rgbaToArgb(opcodes[oi++]);
                    View view = views.get(id);
                    if (view != null) {
                        imagePlaceholders.put(id, color);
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
                    bindPlatformView(id, safeString(strings, opcodes[oi++]));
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

    private void destroyView(long id) {
        View view = views.remove(id);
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
        boolean firstSize = content.getLayoutParams().width <= 0;
        content.setLayoutParams(lp);
        // Scroll views ignore the size above along the axis they scroll.
        content.setMinimumWidth(wPx);
        content.setMinimumHeight(hPx);
        if (rtl && firstSize && content.getParent() instanceof HorizontalScrollView) {
            // Right-to-left content starts at its right edge.
            HorizontalScrollView scroll = (HorizontalScrollView) content.getParent();
            scroll.post(() -> scroll.scrollTo(Math.max(0, wPx - scroll.getWidth()), 0));
        }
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

    private void setTextStyle(
            long id, float fontSize, int weight, int colorRgba, String family) {
        View view = views.get(id);
        if (!(view instanceof TextView)) {
            return;
        }
        TextView tv = (TextView) view;
        tv.setTextSize(TypedValue.COMPLEX_UNIT_DIP, Math.max(1f, fontSize * fontScale));
        tv.setTextColor(rgbaToArgb(colorRgba));
        Typeface font = family == null ? null : fonts.get(fontKey(family, weight));
        tv.setTypeface(font != null ? font : typefaceForWeight(weight));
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

    private void bindPlatformView(long id, String slot) {
        View container = views.get(id);
        View view = activity.createPlatformView(slot);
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
        GradientDrawable drawable = new GradientDrawable();
        drawable.setShape(GradientDrawable.RECTANGLE);
        int fill = rgbaToArgb(colorRgba);
        if (Color.alpha(fill) == 0 && imagePlaceholders.containsKey(id)) {
            fill = imagePlaceholders.get(id);
        }
        drawable.setColor(fill);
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
            long id, String label, int roleCode, String hint, boolean disabled) {
        View view = views.get(id);
        if (view == null) {
            return;
        }
        if (label != null) {
            view.setContentDescription(label);
            view.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_YES);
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

    private void bindEvent(long id, int eventKind, long handlerId) {
        View view = views.get(id);
        if (view == null) {
            return;
        }
        if (eventKind == EVENT_TAP) {
            view.setClickable(true);
            view.setOnClickListener(v -> activity.dispatchClick(handlerId));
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
