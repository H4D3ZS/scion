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
import android.graphics.drawable.LayerDrawable;
import android.graphics.LinearGradient;
import android.graphics.Matrix;
import android.graphics.Outline;
import android.view.ViewOutlineProvider;
import android.view.ViewPropertyAnimator;
import android.graphics.Rect;
import android.graphics.RuntimeShader;
import android.graphics.Shader;
import android.os.SystemClock;
import android.os.Build;
import android.os.Bundle;
import android.text.Editable;
import android.text.InputType;
import android.text.Layout;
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
import android.view.accessibility.AccessibilityEvent;
import android.view.accessibility.AccessibilityManager;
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
import java.nio.ByteOrder;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.Map;
import java.util.Objects;

/**
 * Unpacks Project Scion's direct-{@link ByteBuffer} binary frame directly onto authentic Android
 * views in one single JNI call per frame, skipping unchanged frames/properties and supporting
 * native {@link ImageView}, 120fps {@code ViewPropertyAnimator} transitions, TalkBack
 * accessibility labels, {@code LazyList} template view pooling, and
 * text measurement ({@link ScionText}).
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
    private static final int OP_RETAIN_GHOST = 34;
    private static final int OP_SET_PLACEHOLDER = 35;
    private static final int OP_SET_TEXT_INSETS = 36;
    private static final int OP_SET_SURFACE = 37;
    private static final int OP_SET_CONTROL = 38;
    private static final int OP_SET_A11Y_STATE = 39;
    private static final int OP_SET_A11Y_TREE = 40;
    private static final int OP_ANNOUNCE_SCREEN = 41;
    private static final int A11Y_TREE_AUTO = 0;
    private static final int A11Y_TREE_GROUP = 1;
    private static final int A11Y_TREE_MODAL = 2;
    private static final int A11Y_TREE_HIDDEN = 3;
    /** Non-mutation kinetic motion records (see scion-android OP_MOTION); 64+ never collides. */
    private static final int OP_MOTION = 64;
    /** A new view's semantic tag, right behind its {@link #OP_CREATE_VIEW}. */
    private static final int OP_SET_TAG = 65;
    /** What a {@code scion:native:*} node shows (see {@link ScionNative}). */
    private static final int OP_NATIVE = 66;
    /** What is typed in a text field, and whether it is a secret (see scion-android {@code entry.rs}). */
    private static final int OP_ENTRY = 67;

    // --- scion_android::motion_wire protocol (one Choreographer frame of Rust physics) ---
    /** {@code "SCNM"} little-endian, the motion frame magic. */
    private static final int MOTION_MAGIC =
            ('S') | ('C' << 8) | ('N' << 16) | ('M' << 24);
    /** Motion protocol version this decoder speaks. */
    private static final int MOTION_VERSION = 1;
    /** Fixed motion header size in bytes. */
    private static final int MOTION_HEADER_BYTES = 16;
    /** Fixed per-node motion record size in bytes. */
    private static final int MOTION_FRAME_BYTES = 44;
    /** Fixed per-ghost motion record size in bytes. */
    private static final int MOTION_GHOST_BYTES = 8;
    private static final int MOTION_CH_TRANSLATE_X = 1;
    private static final int MOTION_CH_TRANSLATE_Y = 1 << 1;
    private static final int MOTION_CH_SCALE_X = 1 << 2;
    private static final int MOTION_CH_SCALE_Y = 1 << 3;
    private static final int MOTION_CH_ROTATE = 1 << 4;
    private static final int MOTION_CH_OPACITY = 1 << 5;
    private static final int MOTION_CH_CORNER_RADIUS = 1 << 6;
    private static final int MOTION_CH_COLOR = 1 << 7;

    /** The null node id: attaching to it puts a view in {@link #rootContainer}. */
    private static final long ROOT_PARENT = 0x1FFFFFFFFL;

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
    private static final int KIND_SHIMMER = 10;
    private static final int KIND_WEB_VIEW = 11;
    private static final int KIND_RICH_TEXT_INPUT = 12;
    private static final int KIND_PLATFORM_VIEW = 13;
    private static final int KIND_SLIDER = 14;
    private static final int KIND_SWITCH = 15;
    private static final int KIND_SPINNER = 16;

    private static final int ROLE_BUTTON = 1;
    private static final int ROLE_HEADER = 2;
    private static final int ROLE_TEXT = 3;
    private static final int ROLE_IMAGE = 4;
    private static final int ROLE_INPUT = 5;
    private static final int ROLE_LINK = 6;
    private static final int ROLE_TAB = 7;
    private static final int ROLE_LIST = 8;
    private static final int ROLE_ALERT = 9;
    private static final int ROLE_SWITCH = 10;
    private static final int ROLE_CHECKBOX = 11;
    private static final int ROLE_RADIO = 12;
    private static final int ROLE_SLIDER = 13;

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
    private static final int EVENT_FOCUS_CHANGED = 2;
    private static final int EVENT_SCROLL = 3;
    private static final int EVENT_SUBMIT = 4;
    private static final int EVENT_SWIPE = 6;
    private static final int EVENT_LONG_PRESS = 5;
    private static final int EVENT_NAVIGATION = 9;
    private static final int EVENT_VALUE_CHANGED = 10;

    private static final String TAG = "Scion";
    private static final String BLANK_PAGE = "about:blank";


    private final ScionHost activity;
    private final FrameLayout rootContainer;
    private final HashMap<Long, View> views = new HashMap<>();
    private final HashMap<Long, ViewGroup> childHosts = new HashMap<>();
    private final HashMap<Long, TextWatcher> textWatchers = new HashMap<>();
    private final HashMap<Long, WebView> webViews = new HashMap<>();
    /** Host views inside platform-view containers: node id -> (slot, view). */
    private final HashMap<Long, Object[]> platformViews = new HashMap<>();
    private final HashMap<Long, Long> navigationHandlers = new HashMap<>();
    private final HashMap<Long, Integer> imagePlaceholders = new HashMap<>();
    private final ScionText texts;
    /** Flat binary ByteBuffer decoder and persistent string intern cache. */
    private final ScionWireDecoder wireDecoder = new ScionWireDecoder();
    private final HashMap<Long, AppliedTextStyle> appliedTextStyles = new HashMap<>();
    private final HashMap<Long, AppliedBackground> appliedBackgrounds = new HashMap<>();
    private final HashMap<Long, AppliedAccessibility> appliedAccessibility = new HashMap<>();
    private final HashMap<Long, Animator[]> pulses = new HashMap<>();
    /** Nodes whose visibility fade is still running. */
    private final java.util.HashSet<Long> fading = new java.util.HashSet<>();
    private final HashMap<Long, Float> cornerRadii = new HashMap<>();
    /** In-flight shared-element morphs keyed by the flying (destination) node. */
    private final HashMap<Long, HeroFlight> heroFlights = new HashMap<>();
    /** Scroll containers whose offset is reported to the Rust motion engine. */
    private final HashSet<Long> motionScrolls = new HashSet<>();
    /** Containers already carrying an {@code OnScrollChangeListener} that funnels through
     * {@link #dispatchScroll}, so a motion binding never clobbers an event or parallax listener. */
    private final HashSet<Long> scrollListening = new HashSet<>();

    /** Semantic tags the mounter acts on (see {@link ScionChrome}), by node. */
    private final HashMap<Long, String> tags = new HashMap<>();
    /** Nodes tagged {@link ScionChrome#GLASS}, with the background their author gave them. */
    private final HashMap<Long, Glass> glass = new HashMap<>();

    private final ScionNative natives;
    /** What is typed in each text field. */
    private final HashMap<Long, Typed> typed = new HashMap<>();

    private float density;
    private float fontScale;
    private boolean rtl = false;
    private boolean updatingTextFromRust = false;

    public ScionViewMounter(
            ScionHost activity, FrameLayout rootContainer, float density, float fontScale) {
        this.activity = activity;
        this.texts = new ScionText(activity);
        this.rootContainer = rootContainer;
        this.natives = new ScionNative(activity, this, rootContainer);
        childHosts.put(ROOT_PARENT, rootContainer);
        this.density = Math.max(density, 1f);
        this.fontScale = fontScale > 0f ? fontScale : 1f;
    }

    /** Views whose background an effect drew: the background Rust sends again must not replace it. */
    private final HashSet<Long> effectBackgrounds = new HashSet<>();
    /** Nodes marked {@link #A11Y_TREE_MODAL} whose visibility traps TalkBack inside them. */
    private final HashSet<Long> modalIds = new HashSet<>();
    /** Saved importance for siblings hidden behind an active modal overlay. */
    private final HashMap<View, Integer> modalSuppressedImportance = new HashMap<>();
    /** Saved importance for children hidden inside an {@link #A11Y_TREE_GROUP} container. */
    private final HashMap<View, Integer> groupSuppressedImportance = new HashMap<>();

    /** Call once Rust has answered the metrics given to {@link #updateMetrics}. */
    void metricsApplied() {
        effectBackgrounds.clear();
        // Night mode moves the colour of glass that has none of its own, and Rust has nothing to resend.
        for (Map.Entry<Long, Glass> entry : glass.entrySet()) {
            Glass own = entry.getValue();
            setBackground(entry.getKey(), own.colorRgba, own.radiusDp, own.borderDp, own.borderRgba);
        }
    }

    public void updateMetrics(float density, float fontScale, boolean rtl) {
        float nextDensity = Math.max(density, 1f);
        if (Math.abs(this.density - nextDensity) > 1e-4f) {
            for (Map.Entry<Long, View> entry : views.entrySet()) {
                ScionControls.rescale(entry.getValue(), nextDensity);
                if (entry.getValue().getBackground() != null && !appliedBackgrounds.containsKey(entry.getKey())) {
                    effectBackgrounds.add(entry.getKey());
                }
            }
        }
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
        /** As Rust sent it, to apply again once its font arrives. */
        float fontSize;
        int weight;
        int colorRgba;
        String family;

        float sizeDp;
        int colorArgb;
        Typeface typeface;
        ScionText.Traits traits;
        int lineHeightPx;
    }

    /** How a text field takes what is typed, as it was last told. */
    private static final class Typed {
        /** The type that {@code setInputType} was given: it decides the mask and the number of lines. */
        int base;
        /** What the keyboard is told. */
        int type;
        boolean multiline;
        /** It has been masked once, and stays a password when its text is shown. */
        boolean secret;
    }

    private static final class AppliedBackground {
        int fillArgb;
        float cornerRadiusDp;
        float borderWidthDp;
        int borderArgb;
    }

    /** The background a glass node was given, before {@link ScionChrome#glassFill}. */
    private static final class Glass {
        int colorRgba;
        float radiusDp;
        float borderDp;
        int borderRgba;
        /** Its author gave it a shadow, which stands instead of ours. */
        boolean shadowed;
    }

    /** What Rust said about a view to accessibility services, and the delegate that tells them. */
    private static final class AppliedAccessibility extends View.AccessibilityDelegate {
        String label;
        int roleCode;
        String hint;
        boolean disabled;
        String testId;
        String resourceName;
        /** {@code A11yState::flags}: checked, selected and expanded, two bits each. */
        int state;
        String value;
        /** What zooms the view, if fingers do. */
        ScionZoom zoom;
        /** {@code A11yTree::code}: auto, group, modal or hidden. */
        int tree = A11Y_TREE_AUTO;

        boolean matches(String label, int roleCode, String hint, boolean disabled, String testId) {
            return this.roleCode == roleCode
                    && this.disabled == disabled
                    && Objects.equals(this.label, label)
                    && Objects.equals(this.hint, hint)
                    && Objects.equals(this.testId, testId);
        }

        /** 0 when Rust did not say, 1 for no and 2 for yes. */
        private int said(int shift) {
            return state >> shift & 3;
        }

        @Override
        public void onInitializeAccessibilityNodeInfo(View host, AccessibilityNodeInfo info) {
            super.onInitializeAccessibilityNodeInfo(host, info);
            if (resourceName != null) {
                info.setViewIdResourceName(resourceName);
            }
            String className = accessibilityClass(roleCode);
            if (className != null) {
                info.setClassName(className);
            }
            if (zoom != null) {
                zoom.offer(info);
            }
            if (disabled) {
                info.setEnabled(false);
            }
            if (said(0) != 0) {
                info.setCheckable(true);
                info.setChecked(said(0) == 2);
            }
            if (said(2) != 0) {
                info.setSelected(said(2) == 2);
            }
            if (said(4) != 0) {
                // TalkBack says "collapsed" or "expanded" from which of the two is on offer.
                info.addAction(
                        said(4) == 2
                                ? AccessibilityNodeInfo.AccessibilityAction.ACTION_COLLAPSE
                                : AccessibilityNodeInfo.AccessibilityAction.ACTION_EXPAND);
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

        @Override
        public void onInitializeAccessibilityEvent(View host, AccessibilityEvent event) {
            super.onInitializeAccessibilityEvent(host, event);
            if (said(0) != 0) {
                event.setChecked(said(0) == 2);
            }
        }

        @Override
        public boolean performAccessibilityAction(View host, int action, Bundle arguments) {
            boolean toggles =
                    action == AccessibilityNodeInfo.ACTION_EXPAND
                            || action == AccessibilityNodeInfo.ACTION_COLLAPSE;
            if (toggles && said(4) != 0) {
                return host.performClick();
            }
            if (zoom != null && zoom.act(action)) {
                return true;
            }
            return super.performAccessibilityAction(host, action, arguments);
        }
    }

    /** Releases the views that outlive their activity unless told to stop. */
    void release() {
        natives.release();
        for (Long id : new ArrayList<>(views.keySet())) {
            destroyView(id);
        }
    }

    /** Whether pressing or swiping Back stays inside the app (false lets Android preview home). */
    public boolean canHandleBack() {
        return overlays.front(backView()) != null || predictiveBackView() != null;
    }

    /**
     * Handles the system's Back. What is open over the page has it first, and the page stays. It does what a tap beside it does,
     * which may be more than to close: a picture flies back. Where no tap closes it, Back does by itself. With neither of them it
     * wants an answer, and nothing happens.
     */
    public boolean handleBackPress() {
        Long front = overlays.front(backView());
        if (front != null) {
            View view = views.get(front);
            Long tap = view instanceof ScionFrameLayout ? ((ScionFrameLayout) view).tap : null;
            Long back = swipeHandlers.get(front);
            if (tap != null) {
                activity.dispatchClick(tap);
            } else if (back != null) {
                activity.dispatchSwipe(back, 1);
            }
            return true;
        }
        // A visible predictive-back screen commits by delivering its Swipe handler.
        View back = predictiveBackView();
        if (back != null) {
            final long id = predictiveBackId;
            Long handler = swipeHandlers.get(id);
            final ScionPage page = pages.get(id);
            backTold = false;
            if (page == null) {
                resetPredictiveBack(back, true);
            } else {
                page.letGo();
            }
            if (handler != null) {
                activity.dispatchSwipe(handler, 1);
                if (page != null) {
                    // The app may have stayed where it is: then nothing has sent the page on its way.
                    back.postDelayed(() -> {
                        if (pages.get(id) == page && !page.isFlying() && !page.isHeld()) {
                            page.settle(PAGE_RESPONSE, PAGE_DAMPING);
                        }
                    }, 100);
                }
                return true;
            }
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

    /** The view that shows the text of {@code id}: in a search view, the field inside it. */
    private View fieldOf(long id) {
        View view = views.get(id);
        return view instanceof ScionSearch ? ((ScionSearch) view).field : view;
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

    /**
     * Applies one {@code Choreographer} frame of Rust-computed motion
     * ({@code scion_android::motion_wire}): fixed-stride per-node records read straight out of the
     * direct {@link ByteBuffer}, with no intermediate arrays and one JNI crossing per frame rather
     * than one per animated property.
     *
     * <p>Only the channels flagged in each record's mask are touched; every other property keeps
     * its last-applied value, because the Rust engine owns a layer's transform only while a track
     * on that channel is live. Values arrive pre-converted (colors already {@code ColorInt}), so
     * this method does no arithmetic on frame data beyond the density scale that turns Scion's
     * device-independent points into Android pixels.
     */
    public void applyMotion(ByteBuffer buffer, int length) {
        if (length < MOTION_HEADER_BYTES) {
            return;
        }
        // Duplicate so the caller's byte order / position / limit are untouched.
        ByteBuffer view = buffer.duplicate();
        view.order(ByteOrder.LITTLE_ENDIAN);
        view.position(0);

        int magic = view.getInt();
        if (magic != MOTION_MAGIC) {
            Log.e(TAG, "dropping motion frame: bad magic " + Integer.toHexString(magic));
            return;
        }
        int versionAndFlags = view.getInt();
        int version = versionAndFlags & 0xFFFF;
        if (version != MOTION_VERSION) {
            Log.e(TAG, "dropping motion frame: unsupported version " + version);
            return;
        }
        long frameCountL = view.getInt() & 0xFFFFFFFFL;
        long ghostCountL = view.getInt() & 0xFFFFFFFFL;
        long needed =
                (long) MOTION_HEADER_BYTES
                        + frameCountL * MOTION_FRAME_BYTES
                        + ghostCountL * MOTION_GHOST_BYTES;
        if (needed > length) {
            Log.e(TAG, "dropping truncated motion frame: needs " + needed + ", has " + length);
            return;
        }
        int frameCount = (int) frameCountL;
        int ghostCount = (int) ghostCountL;

        for (int i = 0; i < frameCount; i++) {
            long id = unpackId(view.getInt(), view.getInt());
            int changed = view.getInt();
            float translateX = view.getFloat();
            float translateY = view.getFloat();
            float scaleX = view.getFloat();
            float scaleY = view.getFloat();
            float rotateDeg = view.getFloat();
            float opacity = view.getFloat();
            float cornerRadius = view.getFloat();
            // Canonical 0xRRGGBBAA on the wire, like every other colour Rust sends.
            int colorArgb = rgbaToArgb(view.getInt());
            View target = views.get(id);
            if (target == null) {
                continue;
            }
            if ((changed & MOTION_CH_TRANSLATE_X) != 0) {
                target.setTranslationX(translateX * density);
            }
            if ((changed & MOTION_CH_TRANSLATE_Y) != 0) {
                target.setTranslationY(translateY * density);
            }
            if ((changed & MOTION_CH_SCALE_X) != 0) {
                target.setScaleX(scaleX);
            }
            if ((changed & MOTION_CH_SCALE_Y) != 0) {
                target.setScaleY(scaleY);
            }
            if ((changed & MOTION_CH_ROTATE) != 0) {
                target.setRotation(rotateDeg);
            }
            if ((changed & MOTION_CH_OPACITY) != 0) {
                target.setAlpha(Math.max(0f, Math.min(1f, opacity)));
            }
            if ((changed & (MOTION_CH_CORNER_RADIUS | MOTION_CH_COLOR)) != 0) {
                applyMotionBackground(id, target, changed, cornerRadius, colorArgb);
            }
        }

        for (int i = 0; i < ghostCount; i++) {
            releaseGhost(unpackId(view.getInt(), view.getInt()));
        }
    }

    /**
     * Animates corner radius and background color by mutating the view's existing
     * {@link GradientDrawable} in place, so a per-frame color or radius track allocates nothing.
     * Falls back to a plain background color when the view has no gradient background to mutate.
     */
    private void applyMotionBackground(
            long id, View target, int changed, float cornerRadius, int colorArgb) {
        android.graphics.drawable.Drawable current = target.getBackground();
        if (!(current instanceof GradientDrawable)) {
            if ((changed & MOTION_CH_COLOR) != 0) {
                target.setBackgroundColor(colorArgb);
            }
            return;
        }
        GradientDrawable drawable = (GradientDrawable) current;
        if (glass.containsKey(id)) {
            colorArgb = glassFill(id, colorArgb);
        }
        if ((changed & MOTION_CH_COLOR) != 0) {
            drawable.setColor(colorArgb);
        }
        if ((changed & MOTION_CH_CORNER_RADIUS) != 0) {
            drawable.setCornerRadius(cornerRadius * density);
            clipToCorners(target, cornerRadius);
            cornerRadii.put(id, cornerRadius);
        }
        // Keep the background cache honest so the next structural SetBackground does not skip a
        // write believing the drawable still holds the pre-animation values.
        AppliedBackground cached = appliedBackgrounds.get(id);
        if (cached != null) {
            if ((changed & MOTION_CH_COLOR) != 0) {
                cached.fillArgb = colorArgb;
            }
            if ((changed & MOTION_CH_CORNER_RADIUS) != 0) {
                cached.cornerRadiusDp = cornerRadius;
            }
        }
    }

    /**
     * Hands {@code id}'s view to an exit that outlives the tree: everything else known about
     * {@code id} is dropped, because the next tree reissues it. The view stays where it is, deaf
     * to touches and hidden from TalkBack, until {@link #releaseGhost} frees it as {@code ghost}.
     */
    private void retainGhost(long id, long ghost) {
        View view = views.remove(id);
        WebView web = webViews.remove(id);
        Object[] platformView = platformViews.remove(id);
        TextWatcher watcher = textWatchers.get(id);
        destroyView(id);
        if (view == null) {
            return;
        }
        view.animate().cancel();
        view.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS);
        view.setOnTouchListener(null);
        view.setOnScrollChangeListener(null);
        View field = view instanceof ScionSearch ? ((ScionSearch) view).field : view;
        if (field instanceof TextView) {
            if (watcher != null) {
                ((TextView) field).removeTextChangedListener(watcher);
            }
            ((TextView) field).setOnEditorActionListener(null);
        }
        field.setOnFocusChangeListener(null);
        view.setOnFocusChangeListener(null);
        view.clearFocus();
        view.setFocusable(false);
        view.setOnClickListener(null);
        view.setOnLongClickListener(null);
        view.setClickable(false);
        view.setLongClickable(false);
        if (view instanceof ScionFrameLayout) {
            ((ScionFrameLayout) view).ghost = true;
        } else if (view instanceof VerticalScroll) {
            ((VerticalScroll) view).ghost = true;
        } else if (view instanceof HorizontalScroll) {
            ((HorizontalScroll) view).ghost = true;
        } else if (view instanceof ScionSearch) {
            ((ScionSearch) view).ghost = true;
        }
        ScionControls.silence(view);
        views.put(ghost, view);
        if (web != null) {
            // Its navigation policy left with the node, so it may not go anywhere either.
            web.stopLoading();
            web.getSettings().setJavaScriptEnabled(false);
            webViews.put(ghost, web);
        }
        if (platformView != null) {
            platformViews.put(ghost, platformView);
        }
    }

    /**
     * Releases a ghost whose exit animation finished, removing its view for real.
     *
     * <p>A node leaving the Rust tree with an exit preset is never sent as {@code DestroyView}: its
     * view stays in {@link #views} while the engine animates it, and is destroyed here, once.
     */
    void releaseGhost(long id) {
        View view = views.get(id);
        if (view == null) {
            return;
        }
        // Reset the properties the engine drove so a recycled view never inherits a ghost's pose.
        view.setTranslationX(0f);
        view.setTranslationY(0f);
        view.setScaleX(1f);
        view.setScaleY(1f);
        view.setRotation(0f);
        view.setAlpha(1f);
        destroyView(id);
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

    /** {@code EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING}, of API 26. An older keyboard does not read it. */
    private static final int NO_LEARNING = 0x1000000;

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
            String text, float scaledFontSizeDp, int weight, float maxWidthDp, String family) {
        return texts.measure(text, scaledFontSizeDp, weight, maxWidthDp, family, density);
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
                case OP_SET_TAG: {
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    setTag(id, safeString(strings, opcodes[oi++]));
                    break;
                }
                case OP_NATIVE: {
                    ScionNative.Request request = new ScionNative.Request();
                    request.id = unpackId(opcodes[oi++], opcodes[oi++]);
                    request.component = opcodes[oi++];
                    request.flags = opcodes[oi++];
                    request.open = opcodes[oi++];
                    request.openHandler = unpackId(opcodes[oi++], opcodes[oi++]);
                    request.valueHandler = unpackId(opcodes[oi++], opcodes[oi++]);
                    request.tintArgb = rgbaToArgb(opcodes[oi++]);
                    request.tag = safeString(strings, opcodes[oi++]);
                    request.label = optString(strings, opcodes[oi++]);
                    request.hint = optString(strings, opcodes[oi++]);
                    request.title = optString(strings, opcodes[oi++]);
                    request.message = optString(strings, opcodes[oi++]);
                    request.anchor = unpackId(opcodes[oi++], opcodes[oi++]);
                    request.items = new ScionNative.Item[opcodes[oi++]];
                    for (int i = 0; i < request.items.length; i++) {
                        ScionNative.Item item = new ScionNative.Item();
                        item.label = safeString(strings, opcodes[oi++]);
                        item.spoken = safeString(strings, opcodes[oi++]);
                        item.symbol = optString(strings, opcodes[oi++]);
                        item.flags = opcodes[oi++];
                        item.tap = unpackId(opcodes[oi++], opcodes[oi++]);
                        request.items[i] = item;
                    }
                    if ((request.flags & ScionNative.FLAG_VALUE) != 0) {
                        request.value = floats[fi++];
                        request.min = floats[fi++];
                        request.max = floats[fi++];
                        fi++; // step: every picker here moves by one
                    }
                    natives.apply(request);
                    View asked = views.get(request.id);
                    if (natives.holds(request.id) && asked instanceof ScionFrameLayout) {
                        ((ScionFrameLayout) asked).holdsControl = true;
                        makeRoom(asked);
                    }
                    break;
                }
                case OP_ENTRY: {
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    int inputType = opcodes[oi++];
                    boolean secret = opcodes[oi++] != 0;
                    setEntry(id, inputType, secret, optString(strings, opcodes[oi++]));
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
                    oi += 4; // node id, template, item count
                    Log.w(TAG, "a lazy_list is empty on every host: use virtual_list");
                    break;
                }
                case OP_UPDATE_LIST_ITEM: {
                    oi += 5; // Of a list whose rows no host has; see OP_BIND_LIST_TEMPLATE.
                    break;
                }
                case OP_PUSH_ROUTE: {
                    oi++; // The route's id, which is the router's business.
                    boolean hasTitle = opcodes[oi++] != 0;
                    int titleIdx = opcodes[oi++];
                    boolean animated = opcodes[oi++] != 0;
                    String title = hasTitle ? safeString(strings, titleIdx) : null;
                    pushRoute(title, animated);
                    break;
                }
                case OP_POP_ROUTE: {
                    boolean animated = opcodes[oi++] != 0;
                    popRoute(animated);
                    break;
                }
                case OP_PRESENT_SHEET: {
                    // The op names a sheet but carries no content or handler, so a native card
                    // would be empty and its dismissal unknown to the router. Rust owns the sheet.
                    String sheetId = safeString(strings, opcodes[oi++]);
                    oi++; // animated
                    fi += opcodes[oi++]; // detents
                    Log.d(TAG, "no native sheet for \"" + sheetId
                            + "\": render it from the router's active sheet");
                    break;
                }
                case OP_DISMISS_SHEET: {
                    oi++; // Nothing native to dismiss; see OP_PRESENT_SHEET.
                    break;
                }
                case OP_REGISTER_FONT: {
                    String family = safeString(strings, opcodes[oi++]);
                    int weightCode = opcodes[oi++];
                    int blobIndex = opcodes[oi++];
                    if (blobIndex >= 0 && blobIndex < frame.blobCount) {
                        registerFont(family, 400 + weightCode * 100, blobs[blobIndex]);
                    }
                    break;
                }
                case OP_SET_IMAGE_PLACEHOLDER: {
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    int color = rgbaToArgb(opcodes[oi++]);
                    View view = fieldOf(id);
                    if (view instanceof EditText) {
                        ((EditText) view).setHintTextColor(color);
                    } else if (view != null) {
                        imagePlaceholders.put(id, color);
                        appliedBackgrounds.remove(id);
                        view.setBackgroundColor(color);
                    }
                    break;
                }
                case OP_SET_FOCUS: {
                    boolean focus = opcodes[oi++] != 0;
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    setFocus(focus ? fieldOf(id) : null);
                    break;
                }
                case OP_SET_RETURN_KEY_TYPE: {
                    View view = fieldOf(unpackId(opcodes[oi++], opcodes[oi++]));
                    int action = imeAction(opcodes[oi++]);
                    if (view instanceof EditText) {
                        int learns = ((EditText) view).getImeOptions() & NO_LEARNING;
                        ((EditText) view).setImeOptions(action | learns);
                    }
                    break;
                }
                case OP_SET_REFRESHING: {
                    // Pull to refresh needs androidx, which this runner does not bundle.
                    oi += 3;
                    Log.d(TAG, "set_refreshing ignored: no pull-to-refresh control on Android");
                    break;
                }
                case OP_PRESENT_OVERLAY: {
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    oi++; // Whether a tap beside its content closes it: then a tap is bound to it.
                    View view = views.get(id);
                    if (view != null) {
                        overlays.present(id, view);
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
                case OP_RETAIN_GHOST: {
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    long ghost = unpackId(opcodes[oi++], opcodes[oi++]);
                    retainGhost(id, ghost);
                    break;
                }
                case OP_SET_PLACEHOLDER: {
                    View view = fieldOf(unpackId(opcodes[oi++], opcodes[oi++]));
                    String text = optString(strings, opcodes[oi++]);
                    if (view instanceof EditText) {
                        ((EditText) view).setHint(text);
                    }
                    break;
                }
                case OP_SET_TEXT_INSETS: {
                    View view = views.get(unpackId(opcodes[oi++], opcodes[oi++]));
                    // Rounded down, so that they never take a pixel the text was measured to need.
                    int top = (int) (floats[fi++] * density);
                    int bottom = (int) (floats[fi++] * density);
                    int left = (int) (floats[fi++] * density);
                    int right = (int) (floats[fi++] * density);
                    if (view != null) {
                        view.setPadding(left, top, right, bottom);
                    }
                    break;
                }
                case OP_SET_SURFACE: {
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    View view = views.get(id);
                    int corners = opcodes[oi++];
                    boolean hasShadow = opcodes[oi++] != 0;
                    int stops = opcodes[oi++];
                    int shadow = 0;
                    float x = 0f;
                    float y = 0f;
                    float blur = 0f;
                    float spread = 0f;
                    if (hasShadow) {
                        shadow = rgbaToArgb(opcodes[oi++]);
                        x = floats[fi++] * density;
                        y = floats[fi++] * density;
                        blur = floats[fi++] * density;
                        spread = floats[fi++] * density;
                    }
                    boolean radial = false;
                    float[] at = null;
                    int[] colors = null;
                    float[] positions = null;
                    if (stops > 0) {
                        radial = opcodes[oi++] == 1;
                        at = new float[radial ? 3 : 1];
                        for (int i = 0; i < at.length; i++) {
                            at[i] = floats[fi++];
                        }
                        colors = new int[stops];
                        positions = new float[stops];
                        for (int i = 0; i < stops; i++) {
                            colors[i] = rgbaToArgb(opcodes[oi++]);
                            positions[i] = floats[fi++];
                        }
                    }
                    // A shader effect is painted over whatever its node asks for.
                    if (view == null || view.getBackground() instanceof ShaderDrawable) {
                        break;
                    }
                    ScionSurface surface = surfaceOf(id, view);
                    surface.setCorners(corners);
                    surface.setShadow(mayCastShadow(id, view) ? shadow : 0, x, y, blur, spread);
                    surface.setGradient(radial, at, colors, positions);
                    if (glass.containsKey(id)) {
                        glass.get(id).shadowed = hasShadow;
                        raiseGlass(id, view);
                    }
                    Float radius = cornerRadii.get(id);
                    clipToCorners(view, radius != null ? radius : 0f);
                    view.invalidateOutline();
                    break;
                }
                case OP_SET_CONTROL: {
                    View view = views.get(unpackId(opcodes[oi++], opcodes[oi++]));
                    boolean enabled = opcodes[oi++] != 0;
                    int active = rgbaToArgb(opcodes[oi++]);
                    int track = rgbaToArgb(opcodes[oi++]);
                    int thumb = rgbaToArgb(opcodes[oi++]);
                    float value = floats[fi++];
                    float min = floats[fi++];
                    float max = floats[fi++];
                    float step = floats[fi++];
                    if (view != null) {
                        ScionControls.apply(
                                view, enabled, active, track, thumb, value, min, max, step);
                    }
                    break;
                }
                case OP_SET_A11Y_STATE: {
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    int state = opcodes[oi++];
                    setAccessibilityState(id, state, optString(strings, opcodes[oi++]));
                    break;
                }
                case OP_SET_A11Y_TREE: {
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    setAccessibilityTree(id, opcodes[oi++]);
                    break;
                }
                case OP_ANNOUNCE_SCREEN: {
                    long id = unpackId(opcodes[oi++], opcodes[oi++]);
                    announceScreen(id);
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
        if (rootContainer.isInLayout()) {
            // The first frame is built while the window is laid out, and Android forgets what asks for a layout then. A
            // page that does not move stayed empty until something else asked.
            rootContainer.post(rootContainer::requestLayout);
        }
        activity.syncBackCallback();
        if (!rootContainer.isAttachedToWindow()) {
            rootContainer.post(activity::syncBackCallback);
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
                view = new TextView(activity);
                break;
            }
            case KIND_BUTTON: {
                Button btn = new Button(activity);
                btn.setAllCaps(false);
                // The theme's grey slab: a button looks as its node says, as on iOS.
                btn.setBackground(null);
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
                edit.setSaveEnabled(false); // See ScionHost: Rust keeps what is typed.
                // The theme's underline: the app paints the field, or the row it is in, as on iOS.
                edit.setBackground(null);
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
                ProgressBar bar = new Bar(activity);
                bar.setMax(PROGRESS_MAX);
                view = bar;
                break;
            }
            case KIND_SHIMMER: {
                FrameLayout shimmer = new FrameLayout(activity);
                childHosts.put(id, shimmer);
                // Only the foreground pulses: SetVisibility and the motion engine own view alpha.
                android.graphics.drawable.ColorDrawable tint =
                        new android.graphics.drawable.ColorDrawable(Color.GRAY);
                tint.setAlpha(24);
                shimmer.setForeground(tint);
                ObjectAnimator glow = ObjectAnimator.ofInt(tint, "alpha", 24, 80);
                glow.setDuration(700);
                glow.setRepeatCount(ValueAnimator.INFINITE);
                glow.setRepeatMode(ValueAnimator.REVERSE);
                glow.start();
                pulses.put(id, new Animator[] {glow});
                view = shimmer;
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
                edit.setSaveEnabled(false); // See ScionHost: Rust keeps what is typed.
                edit.setInputType(
                        InputType.TYPE_CLASS_TEXT
                                | InputType.TYPE_TEXT_FLAG_MULTI_LINE
                                | InputType.TYPE_TEXT_FLAG_CAP_SENTENCES);
                edit.setBackground(null);
                edit.setGravity(Gravity.TOP | Gravity.START);
                int inset = dpToPx(8f);
                edit.setPadding(inset, inset, inset, inset);
                view = edit;
                break;
            }
            case KIND_PLATFORM_VIEW: {
                view = new ScionFrameLayout(activity);
                break;
            }
            case KIND_SLIDER: {
                view = ScionControls.slider(activity, density);
                break;
            }
            case KIND_SWITCH: {
                view = ScionControls.toggle(activity, density);
                break;
            }
            case KIND_SPINNER: {
                view = ScionControls.spinner(activity);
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
        if (view instanceof TextView) {
            ScionText.prepare((TextView) view);
        }
        if (rtl && (view instanceof TextView || view instanceof ProgressBar)) {
            // The root is pinned left-to-right for positioning, so text, bars and sliders opt back in.
            view.setLayoutDirection(View.LAYOUT_DIRECTION_RTL);
        }
        views.put(id, view);
    }

    /**
     * Makes the view just created what its tag asks for. A tag is known only here: Rust sends it
     * behind the view's creation, before anything styles or frames the view.
     */
    private void setTag(long id, String tag) {
        View view = views.get(id);
        if (view == null) {
            return;
        }
        tags.put(id, tag);
        if (ScionChrome.SEARCH.equals(tag)) {
            mountSearch(id);
            return;
        }
        if (!(view instanceof ScionFrameLayout)) {
            return;
        }
        if (ScionChrome.CLIP.equals(tag)) {
            ((ScionFrameLayout) view).clip = true;
        } else if (ScionChrome.glassAlpha(tag) != 0) {
            glass.put(id, new Glass());
            // Rust sends no background for a node without one, and glass is never nothing.
            setBackground(id, 0, 0f, 0f, 0);
        }
    }

    /** Puts the platform's search field in the place of the plain one just created. */
    private void mountSearch(long id) {
        ScionSearch search = new ScionSearch(activity);
        if (search.field == null) {
            Log.w(TAG, "this phone's SearchView has no text field: a plain one is shown");
            return;
        }
        ScionText.prepare(search.field);
        search.setLayoutDirection(rtl ? View.LAYOUT_DIRECTION_RTL : View.LAYOUT_DIRECTION_LTR);
        views.put(id, search);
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
    /**
     * The view's shared animator without the start delay an earlier entrance left on it: a view has
     * one {@code ViewPropertyAnimator} for life, and it keeps every setting between uses.
     */
    private static ViewPropertyAnimator animate(View v) {
        return v.animate().setStartDelay(0);
    }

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
                animate(v).scaleX(peak).scaleY(peak).setDuration(130)
                        .setInterpolator(new DecelerateInterpolator())
                        .withEndAction(() -> animate(v).scaleX(1f).scaleY(1f).setDuration(300)
                                .setInterpolator(new OvershootInterpolator(2.2f)).start())
                        .start();
                break;
            }
            case 2: { // roll text
                float h = Math.max(v.getHeight(), dpToPx(16f));
                v.setTranslationY(f[0] > 0.5f ? h * 0.6f : -h * 0.6f);
                v.setAlpha(0f);
                pace(v, 280);
                animate(v).translationY(0f).alpha(1f).setDuration(280)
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
                v.animate().cancel();
                if (pages.containsKey(id)) {
                    pages.get(id).finish();
                }
                if (f[5] <= 0f) {
                    v.setTranslationX(f[0] * density);
                    v.setTranslationY(f[1] * density);
                    v.setScaleX(f[2]);
                    v.setScaleY(f[2]);
                    v.setRotation((float) Math.toDegrees(f[3]));
                    v.setAlpha(Math.max(0f, Math.min(1f, f[4])));
                } else {
                    pace(v, (long) (Math.max(0.05f, f[5]) * 1000f));
                    animate(v).translationX(f[0] * density).translationY(f[1] * density)
                            .scaleX(f[2]).scaleY(f[2]).rotation((float) Math.toDegrees(f[3]))
                            .alpha(Math.max(0f, Math.min(1f, f[4])))
                            .setDuration((long) (Math.max(0.05f, f[5]) * 1000f))
                            .setInterpolator(springInterpolator(f[6])).start();
                }
                break;
            }
            case 7: { // entrance
                final float target = v.getAlpha() > 0f ? v.getAlpha() : 1f;
                v.setAlpha(0f);
                v.setTranslationY(f[1] * density);
                v.setScaleX(f[2]);
                v.setScaleY(f[2]);
                pace(v, (long) f[0] + (long) (Math.max(0.05f, f[3]) * 1000f));
                animate(v).alpha(target).translationY(0f).scaleX(1f).scaleY(1f)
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
                    scrollListening.add(id);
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
                surfaceOf(id, v).setGradient(false, new float[] {f[0]},
                        new int[] {rgbaToArgb(raw[0]), rgbaToArgb(raw[1])}, new float[] {0f, 1f});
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
            case 23: { // page out of card `aux`, which shows the page's picture `aux2`; f = {response, damping}
                View card = views.get(aux);
                if (card == null) {
                    break;
                }
                Float corners = cornerRadii.get(aux);
                float radius = corners != null ? corners * density : 0f;
                ScionPage before = pages.remove(id);
                if (before != null) {
                    before.detach();
                }
                ScionPage page = new ScionPage(this, v, card, views.get(aux2), radius, density);
                pages.put(id, page);
                page.openOut(f[0], f[1]);
                break;
            }
            case 24: { // the page goes back into its card
                ScionPage page = pages.get(id);
                if (page != null) {
                    page.close(f[0], f[1]);
                }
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
                backTells = raw[0] != 0;
                break;
            }
            case 20: { // end back gesture
                if (predictiveBackId == id) {
                    predictiveBackId = 0;
                }
                break;
            }
            case 22: { // card dismiss gesture: a UIKit idiom; here the system back gesture dismisses
                break;
            }
            case 19: { // scroll to: f[0] = y (dp), f[1] = animated
                if (v instanceof android.widget.ScrollView) {
                    android.widget.ScrollView scroll = (android.widget.ScrollView) v;
                    int y = Math.round(f[0] * density);
                    if (f[1] > 0.5f) {
                        scroll.smoothScrollTo(scroll.getScrollX(), y);
                    } else {
                        scrollOnceLaidOut(scroll, () -> scroll.scrollTo(scroll.getScrollX(), y));
                    }
                }
                break;
            }
            case 21: { // scroll to x: f[0] = x (dp), f[1] = animated
                if (v instanceof HorizontalScrollView) {
                    HorizontalScrollView scroll = (HorizontalScrollView) v;
                    int x = Math.round(f[0] * density);
                    if (f[1] > 0.5f) {
                        scroll.smoothScrollTo(x, scroll.getScrollY());
                    } else {
                        scrollOnceLaidOut(scroll, () -> scroll.scrollTo(x, scroll.getScrollY()));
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
    static final class HeroFlight {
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
    private final ScionOverlays overlays = new ScionOverlays();
    private final HashMap<Long, long[]> anchors = new HashMap<>();
    private final HashMap<Long, Float> anchorGaps = new HashMap<>();
    private long predictiveBackId;
    /** Whether the screen is the top of a stack, and hears that a finger takes it back; and whether it has heard. */
    private boolean backTells;
    private boolean backTold;
    private float backFromX;
    private float backFromY;
    /** The pages that grew out of a card. */
    private final HashMap<Long, ScionPage> pages = new HashMap<>();
    /** scion_layout::motion::page::PAGE_SPRING. */
    private static final float PAGE_RESPONSE = 0.40f;
    private static final float PAGE_DAMPING = 0.92f;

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
            if (v.getBackground() instanceof ScionSurface) {
                mask.setCornerRadii(((ScionSurface) v.getBackground()).cornerRadii(radiusPx));
            } else {
                mask.setCornerRadius(radiusPx);
            }
            v.setForeground(new android.graphics.drawable.RippleDrawable(
                    android.content.res.ColorStateList.valueOf(argb), null, mask));
        } else {
            v.setForeground(new PressDrawable(style, argb, radiusPx, density, () -> preparePicturesIn(v)));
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

        /** Runs each time a finger is put on the view. */
        private final Runnable onPress;

        PressDrawable(int style, int argb, float radius, float density, Runnable onPress) {
            this.onPress = onPress;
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
            if (now) {
                onPress.run();
            }
            Callback cb = getCallback();
            if (style == 1 && cb instanceof View) {
                animate((View) cb).scaleX(now ? 0.97f : 1f).scaleY(now ? 0.97f : 1f)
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
        final float[] baseOffset = new float[1];
        final ValueAnimator[] homeAnim = new ValueAnimator[1];
        final ScionVelocity tracker = new ScionVelocity();
        v.setOnTouchListener((view, e) -> {
            switch (e.getActionMasked()) {
                case MotionEvent.ACTION_DOWN:
                    if (homeAnim[0] != null) {
                        homeAnim[0].cancel();
                        homeAnim[0] = null;
                    }
                    view.animate().cancel();
                    start[0] = e.getRawX();
                    start[1] = e.getRawY();
                    baseOffset[0] = horizontal ? view.getTranslationX() : view.getTranslationY();
                    tracker.reset();
                    tracker.addMovement(e, true);
                    pace(view, 1000);
                    return true;
                case MotionEvent.ACTION_MOVE: {
                    // Every batched digitizer sample, not just the latest.
                    tracker.addMovement(e, true);
                    pace(view, 250);
                    float raw = baseOffset[0] + (horizontal ? e.getRawX() - start[0] : e.getRawY() - start[1]);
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
                    boolean cancelled = e.getActionMasked() == MotionEvent.ACTION_CANCEL;
                    if (!cancelled) {
                        tracker.addMovement(e, true);
                    }
                    float[] v2 = tracker.velocity();
                    float velocity = cancelled ? 0f : (horizontal ? v2[0] : v2[1]);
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
                    homeAnim[0] = home;
                    pace(view, (long) (settle * 1000f));
                    home.start();
                    return true;
                }
                default:
                    return false;
            }
        });
    }

    /** The page that a Back gesture moves. None while something is open over it: that closes, and the page stays. */
    private View predictiveBackView() {
        return overlays.front(backView()) == null ? backView() : null;
    }

    private View backView() {
        if (predictiveBackId == 0) {
            return null;
        }
        View v = views.get(predictiveBackId);
        return v != null && v.isShown() ? v : null;
    }

    /** A finger takes the screen at a point of the window. */
    public void predictiveBackStarted(float x, float y) {
        backFromX = x;
        backFromY = y;
        backTold = false;
    }

    /** Has the screen show the one beneath it, once for each gesture. */
    private void tellBackStarted() {
        Long handler = swipeHandlers.get(predictiveBackId);
        if (backTells && !backTold && handler != null) {
            backTold = true;
            activity.dispatchPan(handler, 0);
        }
    }

    /** Android 14 system back progress (0..1) applied to the visible predictive-back screen. */
    public void predictiveBackProgress(float progress, float x, float y) {
        View v = predictiveBackView();
        if (v == null) {
            return;
        }
        tellBackStarted();
        ScionPage page = pages.get(predictiveBackId);
        // A back button has a progress too, but no finger.
        if (page != null && !Float.isNaN(x) && !Float.isNaN(y)) {
            if (!page.isHeld()) {
                page.take(backFromX, backFromY);
            }
            page.drag(x, y, x - backFromX, y - backFromY);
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
        // A page that is held is let go, also when something has opened over it since.
        View v = backView();
        if (v == null) {
            return;
        }
        ScionPage page = pages.get(predictiveBackId);
        if (page != null && page.isHeld()) {
            page.letGo();
            page.settle(PAGE_RESPONSE, PAGE_DAMPING);
        } else {
            resetPredictiveBack(v, false);
        }
        Long handler = swipeHandlers.get(predictiveBackId);
        if (backTold && handler != null) {
            backTold = false;
            activity.dispatchPan(handler, 2);
        }
    }

    private void resetPredictiveBack(View v, boolean committed) {
        animate(v).scaleX(1f).scaleY(1f).translationX(0f)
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

    /** {x, y} scroll offset (px) of the scroll container {@code id}, or null: saved with the screen, and kept by {@code scion dev}. */
    public int[] hotScrollOffset(long id) {
        View v = views.get(id);
        return v == null ? null : new int[] {v.getScrollX(), v.getScrollY()};
    }

    /**
     * Runs {@code to} now, or after the layout that {@code scroll} waits for. Before it the content has no height, nothing can be
     * scrolled, and a page that came back after the system had ended the app stayed at its start.
     */
    static void scrollOnceLaidOut(View scroll, Runnable to) {
        if (scroll.isLaidOut() && !scroll.isLayoutRequested()) {
            to.run();
        } else {
            scroll.post(to);
        }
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
        ValueAnimator releaseAnim;
        final ScionVelocity velocity = new ScionVelocity();

        SwipeTracker(View content, float reveal) {
            this.content = content;
            this.reveal = Math.max(1f, reveal);
            this.slop = ViewConfiguration.get(activity).getScaledTouchSlop();
        }

        boolean intercept(ViewGroup row, MotionEvent e) {
            switch (e.getActionMasked()) {
                case MotionEvent.ACTION_DOWN:
                    if (releaseAnim != null) {
                        releaseAnim.cancel();
                        releaseAnim = null;
                    }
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
                    releaseAnim = release;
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

    /** The horizontal {@link ProgressBar}, whose colours are a node's text and background colours. */
    private static final class Bar extends ProgressBar {
        Bar(Context context) {
            super(context, null, android.R.attr.progressBarStyleHorizontal);
        }

        /** As high as its frame. The theme's layers are 4 dp, whatever the view is. */
        @Override
        protected void onSizeChanged(int width, int height, int oldWidth, int oldHeight) {
            Drawable drawn = getProgressDrawable();
            if (drawn instanceof LayerDrawable) {
                LayerDrawable layers = (LayerDrawable) drawn;
                for (int i = 0; i < layers.getNumberOfLayers(); i++) {
                    layers.setLayerHeight(i, height);
                }
            }
            // This gives the drawable its bounds, which is when it places its layers.
            super.onSizeChanged(width, height, oldWidth, oldHeight);
        }

        /** Rounds the ends of the whole bar; before Android 16 the theme's are square. */
        void round(float radiusPx) {
            setOutlineProvider(new ViewOutlineProvider() {
                @Override
                public void getOutline(View view, Outline outline) {
                    outline.setRoundRect(0, 0, view.getWidth(), view.getHeight(), radiusPx);
                }
            });
            setClipToOutline(radiusPx > 0f);
        }
    }

    /** Container that can host a native swipe-row gesture. */
    private final class ScionFrameLayout extends FrameLayout {
        SwipeTracker swipe;
        /** What drags this view once a finger has rested on it, also on a button in it. */
        MotionPanTracker lift;
        /** Touch-ripple shader fed every touch-down (observed here; never consumed). */
        ShaderDrawable ripple;
        /** Overlay scrim: its tap only dismisses when the touch-down landed on the backdrop. */
        boolean backdrop;
        /** What a tap on it tells Rust, or null. */
        Long tap;
        /** Leaving content: touches fall through to what is behind it. */
        boolean ghost;
        /** Holds a native view that keeps every touch that begins on it. */
        boolean hostFirst;
        /** Holds a control of {@link ScionNative}, which fills it. */
        boolean holdsControl;
        /** Tagged {@link ScionChrome#CLIP}: the parents around it clip nothing, so it clips itself. */
        boolean clip;
        private ValueAnimator reveal;
        float downX;
        float downY;

        ScionFrameLayout(android.content.Context context) {
            super(context);
        }

        @Override
        protected void onSizeChanged(int width, int height, int oldWidth, int oldHeight) {
            super.onSizeChanged(width, height, oldWidth, oldHeight);
            if (clip && reveal == null) {
                keepInside(this, width, height);
            }
        }

        /**
         * Uncovers a clipping container from {@code from} to its new {@code height}. The frame itself
         * is already the new one, and the views below it slide there: with the same time and curve,
         * the edge of what shows stays on top of them.
         */
        void reveal(int width, int from, int height, long ms, TimeInterpolator curve) {
            if (reveal != null) {
                Rect shown = getClipBounds();
                from = shown != null ? shown.bottom : from;
                reveal.cancel();
            }
            keepInside(this, width, from);
            ValueAnimator edge = ValueAnimator.ofInt(from, height);
            edge.setDuration(ms);
            edge.setInterpolator(curve);
            edge.addUpdateListener(a -> keepInside(this, width, (int) a.getAnimatedValue()));
            edge.addListener(new android.animation.AnimatorListenerAdapter() {
                @Override
                public void onAnimationEnd(Animator done) {
                    reveal = null;
                    keepInside(ScionFrameLayout.this, width, height);
                }
            });
            reveal = edge;
            edge.start();
        }

        /** A fading view drawn through a layer of its own size would lose its shadow meanwhile. */
        @Override
        public boolean hasOverlappingRendering() {
            Drawable background = getBackground();
            return !(background instanceof ScionSurface && ((ScionSurface) background).hasShadow());
        }

        @Override
        public boolean dispatchTouchEvent(MotionEvent e) {
            if (ghost) {
                return false;
            }
            // Asked before the native view gets the touch: one that handles it never calls back here.
            if (hostFirst && e.getActionMasked() == MotionEvent.ACTION_DOWN && getParent() != null) {
                getParent().requestDisallowInterceptTouchEvent(true);
            }
            return super.dispatchTouchEvent(e) || hostFirst;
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
            if (lift != null && lift.intercept(this, e)) {
                return true;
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
        boolean wasModal = modalIds.remove(id);
        if (view != null) {
            modalSuppressedImportance.remove(view);
            groupSuppressedImportance.remove(view);
        }
        cornerRadii.remove(id);
        tags.remove(id);
        glass.remove(id);
        natives.forget(id);
        overlays.forget(id);
        typed.remove(id);
        swipeHandlers.remove(id);
        ScionPage page = pages.remove(id);
        if (page != null) {
            page.detach();
        }
        anchors.remove(id);
        anchorGaps.remove(id);
        if (predictiveBackId == id) {
            predictiveBackId = 0;
        }
        wantedImages.remove(id);
        symbols.remove(id);
        fading.remove(id);
        imageTokens.remove(id);
        scrollHandlers.remove(id);
        // Gesture bindings die with the view; Rust re-binds if a recycled node wants one again.
        motionScrolls.remove(id);
        scrollListening.remove(id);
        if (view != null) {
            view.animate().cancel();
            view.setOnTouchListener(null);
        }
        HeroFlight flight = heroFlights.remove(id);
        if (flight != null && flight.animator != null) {
            flight.animator.cancel();
        }
        navigationHandlers.remove(id);
        imagePlaceholders.remove(id);
        WebView web = webViews.remove(id);
        childHosts.remove(id);
        textWatchers.remove(id);
        if (view != null && view.getParent() instanceof ViewGroup) {
            ((ViewGroup) view.getParent()).removeView(view);
        }
        if (wasModal) {
            syncModals();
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
        makeRoom(child);
        AppliedAccessibility parentA11y = appliedAccessibility.get(parentId);
        if (parentA11y != null && parentA11y.tree == A11Y_TREE_GROUP) {
            suppressGroupChild(child, true);
        }
        if (modalIds.contains(childId)) {
            syncModals();
        }
    }

    private void detachChild(long parentId, long childId) {
        ViewGroup host = childHosts.get(parentId);
        View child = views.get(childId);
        if (host != null && child != null && child.getParent() == host) {
            host.removeView(child);
            suppressGroupChild(child, false);
            if (modalIds.contains(childId)) {
                syncModals();
            }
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
            keepImageInsideItsFrame((ImageView) view, wPx, hPx);
            imageFrameChanged(id, (ImageView) view, wPx, hPx);
        }

        int prevX = 0;
        int prevY = 0;
        int prevH = 0;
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
            prevH = lp.height;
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

        if (transitionMode == 0 || durationMs <= 0 || !hadPrev) {
            return;
        }
        TimeInterpolator curve =
                transitionMode == 2
                        ? new OvershootInterpolator(Math.max(0.2f, 1.4f - damping))
                        : new DecelerateInterpolator();
        if (prevH != hPx && view instanceof ScionFrameLayout && ((ScionFrameLayout) view).clip) {
            ((ScionFrameLayout) view).reveal(wPx, prevH, hPx, durationMs, curve);
        }
        if (prevX != xPx || prevY != yPx) {
            view.animate().cancel();
            view.setTranslationX(prevX - xPx);
            view.setTranslationY(prevY - yPx);
            animate(view)
                    .translationX(0f)
                    .translationY(0f)
                    .setDuration(durationMs)
                    .setInterpolator(curve)
                    .start();
        }
    }

    /** Whether {@code view} is a control that may be lower than a finger. */
    private static boolean isSmall(View view) {
        return view instanceof ScionFrameLayout ? ((ScionFrameLayout) view).holdsControl : ScionControls.isSwitch(view);
    }

    /** Lets a finger beside {@code view} hit it. Its frame stays the one Rust gave it. */
    private static void makeRoom(View view) {
        if (isSmall(view) && view.getParent() instanceof ViewGroup) {
            ScionTouchRoom.make((ViewGroup) view.getParent(), ScionViewMounter::isSmall);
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
        if (motionScrolls.contains(id)) {
            activity.dispatchScrollMotion(id, xPx / density, yPx / density);
        }
    }

    /**
     * Attaches a drag recognizer whose only job is to report samples to the Rust motion engine.
     *
     * <p>It reads touch slop and velocity from the platform, converts both to logical points, and
     * forwards them. It never moves the view, never decides whether a flick opened something, and
     * holds no physics: the engine writes the resulting translation back through
     * {@link #applyMotion}. {@code axis} is 0 (X), 1 (Y) or 2 (both), and is used only to decide
     * which direction claims the gesture from a scrolling ancestor. With {@code lifted} the drag
     * starts when a finger has rested on the view, and until then a move is the ancestor's.
     */
    void bindPanMotion(final long id, final int axis, final boolean lifted) {
        View view = views.get(id);
        if (view == null) {
            return;
        }
        MotionPanTracker tracker = new MotionPanTracker(id, axis, lifted);
        view.setOnTouchListener(tracker);
        if (view instanceof ScionFrameLayout) {
            ((ScionFrameLayout) view).lift = lifted ? tracker : null;
        }
    }

    /** Draws {@code view} over the views beside it, also on its way back over them. */
    private static void raise(View view) {
        if (view.getParent() instanceof ViewGroup) {
            ViewGroup parent = (ViewGroup) view.getParent();
            for (int i = 0; i < parent.getChildCount(); i++) {
                parent.getChildAt(i).setTranslationZ(0f);
            }
        }
        view.setTranslationZ(1f);
    }

    /** Attaches the recognizer of a node with {@code .on_zoom_motion(..)}. */
    void bindZoomMotion(
            final long id, final boolean turns, final boolean doubleTap, String closer, String further) {
        View view = views.get(id);
        if (view == null) {
            return;
        }
        ScionZoom zoom = new ScionZoom(view, turns, doubleTap, closer, further, density,
                (phase, x, y, dx, dy, scaleBy, turnBy, vx, vy) -> {
                    pace(view, 250);
                    activity.dispatchZoomMotion(id, phase, x, y, dx, dy, scaleBy, turnBy, vx, vy);
                });
        view.setOnTouchListener(zoom);
        accessibilityOf(id, view).zoom = zoom;
    }

    /**
     * Watches a scroll container's offset for a {@code .on_scroll_motion(..)} binding. Re-uses the
     * listener an event handler or parallax header already installed when there is one, because a
     * {@code View} holds exactly one {@code OnScrollChangeListener}.
     */
    void bindScrollMotion(final long id) {
        motionScrolls.add(id);
        View view = views.get(id);
        if (view == null || Build.VERSION.SDK_INT < 23 || !scrollListening.add(id)) {
            return;
        }
        view.setOnScrollChangeListener((v, x, y, ox, oy) -> dispatchScroll(id, x, y));
    }

    /**
     * Pure reporter for one node's drag. Tracks the gesture far enough to know when it started and
     * how fast it ended, in logical points, and forwards each phase to Rust. Until the drag starts
     * the view handles the touch too, so a tap or a long press still reaches its listeners.
     */
    private final class MotionPanTracker implements View.OnTouchListener {
        /** It lifted while another one stayed: nothing drags until the next touch. */
        private static final int GONE = -1;
        private final long id;
        private final int axis;
        private final int slop;
        private final ScionVelocity velocity = new ScionVelocity();
        /** Whether only a finger that rested on the view drags it. */
        private final boolean lifted;
        private Runnable lift;
        private float downX;
        private float downY;
        private boolean dragging;
        /** The finger that came down first. Another one does not move the view. */
        private int finger = GONE;
        private float x;
        private float y;

        MotionPanTracker(long id, int axis, boolean lifted) {
            this.id = id;
            this.axis = axis;
            this.lifted = lifted;
            this.slop = ViewConfiguration.get(activity).getScaledTouchSlop();
        }

        private void report(int phase, float dxPx, float dyPx, float vxPx, float vyPx) {
            activity.dispatchPanMotion(
                    id, phase, dxPx / density, dyPx / density, vxPx / density, vyPx / density);
        }

        /** Notes where the finger is on the screen: the view goes with it, and in its space it would hardly move. */
        private void follow(MotionEvent e) {
            int index = e.findPointerIndex(finger);
            if (index < 0) {
                return;
            }
            x = e.getX(index) + e.getRawX() - e.getX();
            y = e.getY(index) + e.getRawY() - e.getY();
            velocity.addMovement(e, true, index);
        }

        /** Whether the finger that drags is the one that lifts here. */
        private boolean lifts(MotionEvent e) {
            return e.getPointerId(e.getActionIndex()) == finger;
        }

        /** Neither a tap nor the page's any more. */
        private void take(View v) {
            dragging = true;
            long now = android.os.SystemClock.uptimeMillis();
            MotionEvent cancel = MotionEvent.obtain(now, now, MotionEvent.ACTION_CANCEL, 0f, 0f, 0);
            v.onTouchEvent(cancel);
            cancel.recycle();
            if (v.getParent() != null) {
                v.getParent().requestDisallowInterceptTouchEvent(true);
            }
            // Began carries no translation: the engine reads it as "catch this view".
            report(0, 0f, 0f, 0f, 0f);
        }

        /**
         * Hears a finger on something in the view that wants its touches, a button in a row: the view itself
         * is told nothing of it. Resting there lifts the view all the same, and what is in it is let go of.
         */
        boolean intercept(View v, MotionEvent e) {
            switch (e.getActionMasked()) {
                case MotionEvent.ACTION_DOWN:
                    watch(v, e);
                    return false;
                case MotionEvent.ACTION_MOVE:
                    follow(e);
                    if (finger != GONE && !dragging && Math.hypot(x - downX, y - downY) > slop) {
                        dropLift(v);
                    }
                    return dragging;
                case MotionEvent.ACTION_POINTER_UP:
                    if (!lifts(e)) {
                        return dragging;
                    }
                    if (!dragging) {
                        dropLift(v);
                        finger = GONE;
                        return false;
                    }
                    // Falls through: the finger that held it is gone.
                case MotionEvent.ACTION_UP:
                case MotionEvent.ACTION_CANCEL:
                    if (dragging) {
                        // Taking it here ends the touch for the button, and nothing more comes to the view.
                        onTouch(v, e);
                        return true;
                    }
                    dropLift(v);
                    return false;
                default:
                    return dragging;
            }
        }

        /** Notes where a finger came down, and lifts the view if it rests there. */
        private void watch(View v, MotionEvent e) {
            finger = e.getPointerId(0);
            velocity.reset();
            follow(e);
            downX = x;
            downY = y;
            dropLift(v);
            if (lifted) {
                lift = () -> {
                    lift = null;
                    v.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS);
                    raise(v);
                    take(v);
                };
                v.postDelayed(lift, ViewConfiguration.getLongPressTimeout());
            }
            dragging = false;
        }

        private void dropLift(View v) {
            if (lift != null) {
                v.removeCallbacks(lift);
                lift = null;
            }
        }

        @Override
        public boolean onTouch(View v, MotionEvent e) {
            switch (e.getActionMasked()) {
                case MotionEvent.ACTION_DOWN:
                    watch(v, e);
                    // Claim the touch so ACTION_MOVE still arrives; the gesture only becomes a
                    // drag once it clears slop.
                    v.onTouchEvent(e);
                    return true;
                case MotionEvent.ACTION_MOVE: {
                    if (finger == GONE) {
                        return true;
                    }
                    follow(e);
                    float dx = x - downX;
                    float dy = y - downY;
                    if (!dragging) {
                        if (lifted) {
                            if (Math.hypot(dx, dy) > slop) {
                                dropLift(v);
                            }
                            v.onTouchEvent(e);
                            return true;
                        }
                        boolean past =
                                axis == 0
                                        ? Math.abs(dx) > slop && Math.abs(dx) > Math.abs(dy)
                                        : axis == 1
                                                ? Math.abs(dy) > slop && Math.abs(dy) > Math.abs(dx)
                                                : Math.abs(dx) > slop || Math.abs(dy) > slop;
                        if (!past) {
                            v.onTouchEvent(e);
                            return true;
                        }
                        take(v);
                    }
                    pace(v, 250);
                    report(1, dx, dy, 0f, 0f);
                    return true;
                }
                case MotionEvent.ACTION_POINTER_UP:
                    if (!lifts(e)) {
                        return true;
                    }
                    if (!dragging) {
                        dropLift(v);
                        finger = GONE;
                        return true;
                    }
                    // Falls through: what it held is let go of, and does not jump to the other finger.
                case MotionEvent.ACTION_UP:
                case MotionEvent.ACTION_CANCEL: {
                    boolean cancelled = e.getActionMasked() == MotionEvent.ACTION_CANCEL;
                    dropLift(v);
                    if (!cancelled) {
                        follow(e);
                    }
                    if (dragging) {
                        float[] vel = cancelled ? new float[] {0f, 0f} : velocity.velocity();
                        report(
                                cancelled ? 3 : 2,
                                x - downX,
                                y - downY,
                                vel[0],
                                vel[1]);
                    } else {
                        v.onTouchEvent(e);
                    }
                    dragging = false;
                    finger = GONE;
                    return true;
                }
                default:
                    return dragging;
            }
        }
    }

    /** What the text or button {@code id} shows for {@code text}; tapped links reach its navigation handler. */
    private void showText(long id, TextView tv, String text) {
        AppliedTextStyle style = appliedTextStyles.get(id);
        ScionText.Traits traits = style != null ? style.traits : texts.traits(null);
        CharSequence content = texts.content(text, traits, style != null ? style.lineHeightPx : 0, url -> {
            Long handler = navigationHandlers.get(id);
            if (handler != null) {
                activity.dispatchNavigation(handler, 0, url);
            }
        });
        if (content instanceof android.text.Spanned) {
            android.text.Spanned spanned = (android.text.Spanned) content;
            if (spanned.getSpans(0, spanned.length(), android.text.style.ClickableSpan.class).length > 0) {
                tv.setMovementMethod(android.text.method.LinkMovementMethod.getInstance());
                tv.setHighlightColor(Color.TRANSPARENT);
            }
        }
        tv.setText(content);
    }

    private void setText(long id, String text) {
        View view = fieldOf(id);
        if (!(view instanceof TextView)) {
            return;
        }
        TextView tv = (TextView) view;
        if (!(tv instanceof EditText)) {
            boolean rich = ScionText.isRich(text);
            String previous = rich ? richTexts.put(id, text) : richTexts.remove(id);
            boolean shown = rich
                    ? text.equals(previous)
                    : previous == null && text.contentEquals(tv.getText());
            if (!shown) {
                showText(id, tv, text);
            }
            return;
        }
        if (text.contentEquals(tv.getText())) {
            return;
        }
        updatingTextFromRust = true;
        try {
            tv.setText(text);
            ((EditText) tv).setSelection(tv.length());
        } finally {
            updatingTextFromRust = false;
        }
    }

    private void setTextStyle(
            long id, float fontSize, int weight, int colorRgba, String family) {
        View view = fieldOf(id);
        if (view instanceof ImageView) {
            symbol(id).style(rgbaToArgb(colorRgba), weight);
            return;
        }
        if (view instanceof Bar && (colorRgba & 0xFF) != 0) {
            ((ProgressBar) view).setProgressTintList(
                    android.content.res.ColorStateList.valueOf(rgbaToArgb(colorRgba)));
            return;
        }
        if (!(view instanceof TextView)) {
            return;
        }
        TextView tv = (TextView) view;
        ScionText.Traits traits = texts.traits(family);
        if (tv instanceof EditText) {
            setMask(id, (EditText) tv, traits.secure, traits.multiline);
        }
        float sizeDp = Math.max(1f, fontSize * traits.fontScale(fontScale));
        int argb = rgbaToArgb(colorRgba);
        Typeface typeface = texts.typeface(traits.family, weight);
        // A text field keeps the font's own spacing, as on iOS.
        int lineHeightPx = tv instanceof EditText ? 0 : traits.lineHeightPx(sizeDp * density);

        AppliedTextStyle applied = appliedTextStyles.get(id);
        boolean fresh = applied == null;
        if (fresh) {
            applied = new AppliedTextStyle();
            appliedTextStyles.put(id, applied);
        }
        applied.fontSize = fontSize;
        applied.weight = weight;
        applied.colorRgba = colorRgba;
        applied.family = family;
        if (fresh || Math.abs(applied.sizeDp - sizeDp) > 1e-4f) {
            applied.sizeDp = sizeDp;
            tv.setTextSize(TypedValue.COMPLEX_UNIT_DIP, sizeDp);
        }
        if (fresh || applied.colorArgb != argb) {
            applied.colorArgb = argb;
            tv.setTextColor(argb);
            if (views.get(id) instanceof ScionSearch) {
                ((ScionSearch) views.get(id)).ink(argb, appliedBackgrounds.containsKey(id));
            }
        }
        boolean newTypeface = fresh || !Objects.equals(applied.typeface, typeface);
        if (newTypeface) {
            applied.typeface = typeface;
            tv.setTypeface(typeface);
        }
        if (fresh || applied.traits != traits) {
            applied.traits = traits;
            tv.setFontFeatureSettings(traits.features());
            if (tv instanceof EditText) {
                tv.setGravity(traits.align | (tv.getGravity() & Gravity.VERTICAL_GRAVITY_MASK));
            } else {
                tv.setLetterSpacing(traits.letterSpacing);
                tv.setMaxLines(traits.maxLines > 0 ? traits.maxLines : Integer.MAX_VALUE);
                tv.setEllipsize(traits.maxLines > 0 ? android.text.TextUtils.TruncateAt.END : null);
                if (!(tv instanceof Button)) {
                    tv.setGravity(traits.align | Gravity.TOP);
                }
            }
        }
        String rich = richTexts.get(id);
        boolean respaced = applied.lineHeightPx != lineHeightPx;
        applied.lineHeightPx = lineHeightPx;
        // The weights inside rich text and the line height are spans over the text itself.
        if (respaced || (rich != null && newTypeface)) {
            showText(id, tv, rich != null ? rich : tv.getText().toString());
        }
    }

    /** Masks a field or shows it again, and gives it lines. {@link #setEntry} follows with what the keyboard is told. */
    private void setMask(long id, EditText field, boolean secure, boolean multiline) {
        Typed now = typedIn(id, field);
        int base = now.base;
        if (secure) {
            if (!now.secret && Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                field.setAutofillHints(View.AUTOFILL_HINT_PASSWORD);
            }
            now.secret = true;
            base = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD;
        } else if (now.secret) {
            // Shown, and a password all the same: the keyboard must not suggest or learn it.
            base = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD;
        } else if (multiline && !now.multiline) {
            // This input type also turns single-line mode off.
            now.multiline = true;
            base = InputType.TYPE_CLASS_TEXT
                    | InputType.TYPE_TEXT_FLAG_MULTI_LINE
                    | InputType.TYPE_TEXT_FLAG_CAP_SENTENCES;
            field.setGravity(Gravity.TOP | Gravity.START);
            int padV = dpToPx(8f);
            field.setPadding(field.getPaddingLeft(), padV, field.getPaddingRight(), padV);
        }
        if (base != now.base) {
            now.base = now.type = base;
            int from = field.getSelectionStart();
            int to = field.getSelectionEnd();
            field.setInputType(base);
            if (from >= 0 && to >= 0 && Math.max(from, to) <= field.length()) {
                // The mask gives the text anew, and the cursor would go to its start while the user types.
                field.setSelection(from, to);
            }
            // Changing to or from a password field also changes its typeface.
            appliedTextStyles.remove(id);
        }
    }

    private Typed typedIn(long id, EditText field) {
        Typed now = typed.get(id);
        if (now == null) {
            now = new Typed();
            now.base = now.type = field.getInputType();
            now.multiline = (now.base & InputType.TYPE_TEXT_FLAG_MULTI_LINE) != 0;
            typed.put(id, now);
        }
        return now;
    }

    /**
     * Tells the keyboard what the field is for, and the system what it may fill in. Only told: with {@code setInputType}
     * a number field would also drop every other character, and with it the spaces an app puts in the number of a card.
     */
    private void setEntry(long id, int inputType, boolean secret, String hint) {
        if (!(fieldOf(id) instanceof EditText)) {
            return;
        }
        EditText field = (EditText) fieldOf(id);
        Typed now = typedIn(id, field);
        int options = field.getImeOptions();
        int wanted = secret ? options | NO_LEARNING : options & ~NO_LEARNING;
        boolean changed = wanted != options || inputType != now.type;
        if (changed) {
            now.type = inputType;
            field.setImeOptions(wanted);
            field.setRawInputType(inputType);
        }
        if (changed && field.isFocused()) {
            // The keyboard that is up was made for what the field was.
            ((InputMethodManager) activity.getSystemService(Context.INPUT_METHOD_SERVICE)).restartInput(field);
        }
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) {
            return;
        }
        if (hint != null) {
            field.setAutofillHints(hint);
        } else if (secret && !now.secret) {
            // Private, and not a password that is shown: no service is to read it, or offer to keep it.
            field.setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_NO);
        }
    }

    /** Also called by Rust before layout, so that the frame's text is measured in its own font. */
    public void registerFont(String family, int weight, byte[] bytes) {
        if (!texts.register(family, weight, bytes)) {
            return;
        }
        for (Map.Entry<Long, AppliedTextStyle> entry : new ArrayList<>(appliedTextStyles.entrySet())) {
            AppliedTextStyle style = entry.getValue();
            if (family.equals(style.traits.family)) {
                setTextStyle(entry.getKey(), style.fontSize, style.weight, style.colorRgba, style.family);
            }
        }
    }

    boolean isRightToLeft() {
        return rtl;
    }

    /** Takes focus and the keyboard away, before a window opens over the page. */
    void dropFocus() {
        setFocus(null);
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
        HorizontalScroll scroll = new HorizontalScroll(activity);
        scroll.paged = ScionChrome.PAGED.equals(tags.get(id));
        scroll.fromRight = rtl;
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
        /** See {@link ScionFrameLayout#ghost}. */
        boolean ghost;
        private float downX;
        private float downY;

        VerticalScroll(Context context) {
            super(context);
            // Off by default, and then a scroll view around this one takes every drag.
            setNestedScrollingEnabled(true);
        }

        @Override
        protected void onSizeChanged(int width, int height, int oldWidth, int oldHeight) {
            super.onSizeChanged(width, height, oldWidth, oldHeight);
            keepInside(this, width, height);
        }

        @Override
        public boolean dispatchTouchEvent(MotionEvent event) {
            return !ghost && super.dispatchTouchEvent(event);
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
     * Cuts off what scrolls out of {@code scroller}, as iOS and browsers do. The views around it do not
     * clip their children, so that shadows show.
     */
    private static void keepInside(View scroller, int width, int height) {
        scroller.setClipBounds(new Rect(0, 0, width, height));
    }

    /** Horizontal scroll view that touches pass through once it is leaving and snaps when paged. */
    private static final class HorizontalScroll extends HorizontalScrollView {
        /** See {@link ScionFrameLayout#ghost}. */
        boolean ghost;
        /** Tagged {@link ScionChrome#PAGED}: comes to rest on whole slides. */
        boolean paged;
        /** Right-to-left content starts at its right edge. */
        boolean fromRight;
        private boolean flung;

        HorizontalScroll(Context context) {
            super(context);
        }

        /** Settles on the slide {@code direction} leads to, or on the nearest one for 0. */
        private void snap(int direction) {
            if (!(getChildAt(0) instanceof ViewGroup)) {
                return;
            }
            ViewGroup content = (ViewGroup) getChildAt(0);
            int end = Math.max(0, content.getWidth() - getWidth());
            int[] slides = new int[content.getChildCount()];
            for (int i = 0; i < slides.length; i++) {
                View slide = content.getChildAt(i);
                slides[i] = fromRight ? content.getWidth() - slide.getRight() : slide.getLeft();
            }
            java.util.Arrays.sort(slides);
            int from = fromRight ? end - getScrollX() : getScrollX();
            int rest = ScionChrome.restingOffset(from, fromRight ? -direction : direction, getWidth(), end, slides);
            smoothScrollTo(fromRight ? end - rest : rest, 0);
        }

        @Override
        public void fling(int velocityX) {
            if (paged && getWidth() > 0) {
                flung = true;
                snap(Math.abs(velocityX) > 400 ? (velocityX > 0 ? 1 : -1) : 0);
                return;
            }
            super.fling(velocityX);
        }

        @Override
        public boolean onTouchEvent(MotionEvent ev) {
            if (paged) {
                int action = ev.getActionMasked();
                boolean handled = super.onTouchEvent(ev);
                if ((action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) && !flung) {
                    post(() -> snap(0));
                }
                return handled;
            }
            return super.onTouchEvent(ev);
        }

        @Override
        protected void onSizeChanged(int width, int height, int oldWidth, int oldHeight) {
            super.onSizeChanged(width, height, oldWidth, oldHeight);
            keepInside(this, width, height);
        }

        @Override
        public boolean dispatchTouchEvent(MotionEvent event) {
            if (event.getActionMasked() == MotionEvent.ACTION_DOWN) {
                // Here and not in onTouchEvent: a slide that takes taps gets the touch-down.
                flung = false;
            }
            return !ghost && super.dispatchTouchEvent(event);
        }
    }

    /**
     * Mounts the host view registered for {@code slot} into the node's container: it fills the
     * container (which clips to the frame Rust set and sits in z-order where the node sits).
     * With host-first gestures ({@code gestures == 1}) a touch that begins on it stays with
     * it, so a pan on a live map never scrolls the page.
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
        if (container instanceof ScionFrameLayout) {
            ((ScionFrameLayout) container).hostFirst = gestures == 1;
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
        if (view instanceof Bar) {
            // The bar's own track, in its own shape, and not a box behind it.
            ((Bar) view).setProgressBackgroundTintList(
                    (colorRgba & 0xFF) == 0
                            ? null
                            : android.content.res.ColorStateList.valueOf(rgbaToArgb(colorRgba)));
            ((Bar) view).round(cornerRadiusDp * density);
            return;
        }
        cornerRadii.put(id, cornerRadiusDp);
        Glass own = glass.get(id);
        if (own != null) {
            own.colorRgba = colorRgba;
            own.radiusDp = cornerRadiusDp;
            own.borderDp = borderWidthDp;
            own.borderRgba = borderRgba;
        }
        if (effectBackgrounds.remove(id)) {
            if (view.getBackground() instanceof GradientDrawable) {
                ((GradientDrawable) view.getBackground()).setCornerRadius(cornerRadiusDp * density);
            }
            return;
        }
        int fill = rgbaToArgb(colorRgba);
        if (Color.alpha(fill) == 0 && imagePlaceholders.containsKey(id)) {
            fill = imagePlaceholders.get(id);
        }
        int borderArgb = borderWidthDp > 0f ? rgbaToArgb(borderRgba) : 0;
        boolean clip = cornerRadiusDp > 0f;
        if (own != null) {
            fill = glassFill(id, fill);
            if (clip && borderWidthDp <= 0f) {
                // Rounded glass clips its content, so it cannot cast a shadow: a hairline sets it apart.
                borderWidthDp = 1f / density;
                borderArgb = ScionChrome.isDark(fill) ? 0x24FFFFFF : 0x14000000;
            }
        }

        AppliedBackground cached = appliedBackgrounds.get(id);
        android.graphics.drawable.Drawable currentBg = view.getBackground();
        boolean canReuse = currentBg instanceof ScionSurface
                || (cached != null && currentBg instanceof GradientDrawable);
        if (canReuse
                && cached != null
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
        if (own != null) {
            raiseGlass(id, view);
        }
        clipToCorners(view, cornerRadiusDp);
    }

    /** What a glass node is filled with instead of {@code authoredArgb}. */
    private int glassFill(long id, int authoredArgb) {
        return ScionChrome.glassFill(tags.get(id), authoredArgb, neutralSurface(), prefersContrast());
    }

    /**
     * The surface of a glass node that names no colour. From API 31 it is the wallpaper's neutral, as
     * in the system's own bars. Dynamic colour goes no further than this: a node that has a colour
     * keeps it, because its text was chosen to be read on it.
     */
    private int neutralSurface() {
        boolean night = ScionHost.isDarkMode(activity.getResources().getConfiguration());
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            return activity.getColor(
                    night ? android.R.color.system_neutral1_900 : android.R.color.system_neutral1_50);
        }
        return night ? ScionChrome.NEUTRAL_DARK : ScionChrome.NEUTRAL_LIGHT;
    }

    /** Whether the user raised the system's contrast (API 34), which translucency works against. */
    private boolean prefersContrast() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            return false;
        }
        android.app.UiModeManager modes =
                (android.app.UiModeManager) activity.getSystemService(Context.UI_MODE_SERVICE);
        return modes != null && modes.getContrast() > 0f;
    }

    /**
     * Lifts an edge-to-edge glass bar off the page with a soft shadow all around. It is the surface's
     * own shadow, not {@link View#setElevation}: elevation would also draw the bar over siblings that
     * come after it, such as a toast, and shows its shadow through a translucent fill.
     */
    private void raiseGlass(long id, View view) {
        Glass own = glass.get(id);
        if (own.shadowed || !mayCastShadow(id, view)) {
            return;
        }
        boolean bar = own.radiusDp <= 0f;
        if (bar || view.getBackground() instanceof ScionSurface) {
            surfaceOf(id, view).setShadow(bar ? 0x29000000 : 0, 0f, 0f, 8f * density, 0f);
        }
    }

    /** Clips to rounded corners, unless the view casts a shadow, which clipping would cut off. */
    private static void clipToCorners(View view, float radius) {
        Drawable background = view.getBackground();
        boolean clip = radius > 0f
                && !(background instanceof ScionSurface && ((ScionSurface) background).hasShadow());
        if (view.getClipToOutline() != clip) {
            view.setClipToOutline(clip);
        }
    }

    /** The view's background as a surface, replacing a plain one by its equal. */
    private ScionSurface surfaceOf(long id, View view) {
        if (view.getBackground() instanceof ScionSurface) {
            return (ScionSurface) view.getBackground();
        }
        ScionSurface surface = new ScionSurface();
        AppliedBackground applied = appliedBackgrounds.get(id);
        if (applied == null) {
            applied = new AppliedBackground();
            appliedBackgrounds.put(id, applied);
        }
        surface.setColor(applied.fillArgb);
        surface.setCornerRadius(applied.cornerRadiusDp * density);
        if (applied.borderWidthDp > 0f) {
            surface.setStroke(Math.max(1, dpToPx(applied.borderWidthDp)), applied.borderArgb);
        }
        view.setBackground(surface);
        return surface;
    }

    /** Whether the view may draw a shadow outside its bounds; one that holds its content by clipping cannot. */
    private boolean mayCastShadow(long id, View view) {
        return view instanceof TextView
                || (view instanceof ScionFrameLayout && childHosts.get(id) == view);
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
        boolean isModal = modalIds.contains(id);
        boolean wasVisible = view.getVisibility() == View.VISIBLE;
        float clampedAlpha = Math.max(0f, Math.min(1f, opacity));
        if (!hidden && ScionChrome.SCROLL_RESET.equals(tags.get(id))) {
            scrollToStart(view);
            if (clampedAlpha > 0.999f) {
                // Rust re-sends visibility by moving the opacity to 0.9999 and back. Applied, it would
                // have the whole scroller drawn through a layer.
                clampedAlpha = 1f;
            }
        }
        if (transitionMode != 0 && durationMs > 0) {
            if (!hidden) {
                view.setVisibility(View.VISIBLE);
                if (isModal && !wasVisible) {
                    syncModals();
                    announceModal(view);
                }
            }
            view.animate().cancel();
            fading.add(id);
            animate(view)
                    .alpha(hidden ? 0f : clampedAlpha)
                    .setDuration(durationMs)
                    .setInterpolator(
                            transitionMode == 2
                                    ? new OvershootInterpolator(Math.max(0.2f, 1.4f - damping))
                                    : new DecelerateInterpolator())
                    .withEndAction(
                            () -> {
                                fading.remove(id);
                                if (hidden) {
                                    view.setVisibility(View.INVISIBLE);
                                    if (isModal) {
                                        syncModals();
                                    }
                                }
                            })
                    .start();
        } else {
            if (fading.remove(id)) {
                // A fade still running would hide the view, or move its alpha, after this.
                view.animate().cancel();
            }
            int nextVis = hidden ? View.INVISIBLE : View.VISIBLE;
            if (view.getVisibility() != nextVis) {
                view.setVisibility(nextVis);
                if (isModal) {
                    syncModals();
                    if (!hidden) {
                        announceModal(view);
                    }
                }
            }
            if (Math.abs(view.getAlpha() - clampedAlpha) > 1e-4f) {
                view.setAlpha(clampedAlpha);
            }
        }
    }

    /**
     * Puts {@code view} and every scroller inside it back at the start, ending a fling that would
     * carry it on from there.
     */
    private void scrollToStart(View view) {
        if (view instanceof ScrollView) {
            view.scrollTo(0, 0);
            ((ScrollView) view).smoothScrollBy(0, 0);
        } else if (view instanceof HorizontalScrollView) {
            HorizontalScrollView scroll = (HorizontalScrollView) view;
            View content = scroll.getChildAt(0);
            scroll.scrollTo(rtl && content != null ? Math.max(0, content.getWidth() - scroll.getWidth()) : 0, 0);
            scroll.smoothScrollBy(0, 0);
        }
        if (view instanceof ViewGroup) {
            ViewGroup group = (ViewGroup) view;
            for (int i = 0; i < group.getChildCount(); i++) {
                scrollToStart(group.getChildAt(i));
            }
        }
    }

    /** The symbol an image view shows, or would show: its colour may arrive before its name. */
    private ScionSymbol symbol(long id) {
        ScionSymbol symbol = symbols.get(id);
        if (symbol == null) {
            symbol = new ScionSymbol();
            symbols.put(id, symbol);
        }
        return symbol;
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
        ViewGroup.LayoutParams sized = img.getLayoutParams();
        if (sized != null) {
            keepImageInsideItsFrame(img, sized.width, sized.height);
        }

        boolean isSymbol = srcKind == 1 && payload.startsWith("sf:");
        if (!isSymbol && !payload.isEmpty()) {
            // Every picture is decoded off the main thread, in the size of this node's frame.
            WantedImage prev = wantedImages.get(id);
            if (prev == null || prev.kind != srcKind || prev.mode != contentMode
                    || !prev.payload.equals(payload)) {
                wantedImages.put(id, new WantedImage(srcKind, payload, contentMode));
                imageFrameChanged(id, img, img.getWidth(), img.getHeight());
            }
            return;
        }
        wantedImages.remove(id);
        if (isSymbol) {
            ScionSymbol symbol = symbol(id);
            if (!symbol.show(payload.substring(3))) {
                Log.w(TAG, "no drawing for the system symbol \"" + payload + "\"");
            }
            img.setImageDrawable(symbol);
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
    private final HashMap<Long, ScionSymbol> symbols = new HashMap<>();
    /** Which request each view waits for. A worker looks, too, before it decodes. */
    private final java.util.concurrent.ConcurrentHashMap<Long, Long> imageTokens = new java.util.concurrent.ConcurrentHashMap<>();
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

    /** Gives back the decoded pictures that are kept for later. A view keeps the one it shows. */
    void letPicturesGo() {
        imageMemory.evictAll();
    }

    /** Starts the load once the view has a frame; re-requests if it grew by more than 10%. */
    /**
     * Clips a cropping image to its own frame.
     *
     * <p>{@link ImageView.ScaleType#CENTER_CROP} scales the bitmap until it fills both sides and
     * paints whatever is left over outside the view: the view itself does not clip, and the groups
     * around it deliberately do not clip their children either, so that shadows show. Inside a
     * paged carousel that puts each slide's picture over the slide before it. Only the cropping
     * mode can overflow, so only it is clipped, and a picture keeps any shadow its frame casts.
     */
    private static void keepImageInsideItsFrame(ImageView view, int wPx, int hPx) {
        if (view.getScaleType() == ImageView.ScaleType.CENTER_CROP && wPx > 0 && hPx > 0) {
            view.setClipBounds(new Rect(0, 0, wPx, hPx));
        } else {
            view.setClipBounds(null);
        }
    }

    /**
     * Has a picture cover a place of this size, though its view was laid out in another one and is scaled to
     * it: the box around it is on its way to other proportions, and the picture keeps its own.
     */
    public void cropPicture(long id, boolean cropped, float width, float height) {
        View view = views.get(id);
        if (!(view instanceof ImageView)) {
            return;
        }
        ImageView picture = (ImageView) view;
        Drawable shown = picture.getDrawable();
        ViewGroup.LayoutParams sized = picture.getLayoutParams();
        // The size this frame gave it, which Android lays out later.
        int w = sized != null && sized.width > 0 ? sized.width : picture.getWidth();
        int h = sized != null && sized.height > 0 ? sized.height : picture.getHeight();
        int pw = shown != null ? shown.getIntrinsicWidth() : 0;
        int ph = shown != null ? shown.getIntrinsicHeight() : 0;
        if (!cropped || pw <= 0 || ph <= 0 || width <= 0f || height <= 0f) {
            if (picture.getScaleType() == ImageView.ScaleType.MATRIX) {
                picture.setScaleType(ImageView.ScaleType.CENTER_CROP);
            }
            keepImageInsideItsFrame(picture, w, h);
            return;
        }
        float covers = Math.max(width / pw, height / ph);
        float x = covers * w / width;
        float y = covers * h / height;
        Matrix part = new Matrix();
        part.setScale(x, y);
        part.postTranslate((w - pw * x) / 2f, (h - ph * y) / 2f);
        picture.setScaleType(ImageView.ScaleType.MATRIX);
        picture.setImageMatrix(part);
        picture.setClipBounds(new Rect(0, 0, w, h));
    }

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
        final String name = pictureName(wanted);
        Bitmap hit = keptPicture(name, wPx, hPx, wanted.mode, true);
        if (hit != null) {
            imageTokens.remove(id);
            view.setImageBitmap(hit);
            return;
        }
        final long token = ++nextImageToken;
        imageTokens.put(id, token);
        // The same picture in another size stays until the sharp one is there. A cell that is used
        // again must not go on showing the picture it had, so without one of this it is empty.
        final Bitmap standIn = keptPicture(name, wPx, hPx, wanted.mode, false);
        view.setImageBitmap(standIn);
        final java.lang.ref.WeakReference<ImageView> weakView = new java.lang.ref.WeakReference<>(view);
        // A list that is thrown asks for many pictures that nobody comes to see.
        final PictureWanted isWanted = () -> Long.valueOf(token).equals(imageTokens.get(id));
        decodeOffMain(wanted, name, wPx, hPx, wanted.mode, isWanted, bmp -> {
            Long current = imageTokens.get(id);
            if (current == null || current != token) {
                return;
            }
            imageTokens.remove(id);
            ImageView target = weakView.get();
            if (target == null || bmp == null) {
                return;
            }
            target.setImageBitmap(bmp);
            if (standIn == null) {
                target.setAlpha(0f);
                animate(target).alpha(1f).setDuration(220).start();
            }
        });
    }

    /** What the cache calls the picture. One of the last person is not found by the name of the next. */
    private static String pictureName(WantedImage wanted) {
        switch (wanted.kind) {
            case 2:
                return PEOPLE.get() + "|" + wanted.payload;
            case 1:
                return "a" + wanted.payload;
            default:
                return "b" + wanted.payload.length() + ":" + wanted.payload.hashCode();
        }
    }

    /**
     * A kept version of the picture for a place. A {@code sharp} one is large enough for it and not
     * more than twice as large; otherwise it is the largest there is, to stand in until the right one
     * has come. One that was stretched has lost its proportions and serves only where it is stretched.
     */
    private Bitmap keptPicture(String name, int wPx, int hPx, int mode, boolean sharp) {
        Bitmap best = imageMemory.get(name + "|" + wPx + "x" + hPx + "|" + mode);
        if (best != null) {
            return best;
        }
        for (java.util.Map.Entry<String, Bitmap> kept : imageMemory.snapshot().entrySet()) {
            String key = kept.getKey();
            if (!key.startsWith(name + "|") || key.endsWith("|2") != (mode == 2)) {
                continue;
            }
            Bitmap picture = kept.getValue();
            float across = picture.getWidth() / (float) wPx;
            float down = picture.getHeight() / (float) hPx;
            float covers = mode == 1 ? Math.max(across, down) : Math.min(across, down);
            boolean fits = !sharp || (covers >= 0.9f && covers <= 2f);
            if (fits && (best == null || picture.getWidth() > best.getWidth())) {
                best = picture;
            }
        }
        return best;
    }

    private interface PictureWanted {
        boolean still();
    }

    private interface PictureReady {
        void ready(Bitmap picture);
    }

    /** Reads and decodes a picture for a place on a worker, keeps it, and tells {@code then} on the main thread. */
    private void decodeOffMain(
            WantedImage wanted, String name, final int tw, final int th, final int mode, final PictureWanted isWanted,
            final PictureReady then) {
        final int kind = wanted.kind;
        final String payload = wanted.payload;
        final File cacheDir = new File(activity.getCacheDir(), "scion-images");
        final android.content.res.AssetManager assets = activity.getAssets();
        final boolean prune = !prunedImageDisk;
        prunedImageDisk = true;
        IMAGE_POOL.execute(() -> {
            if (prune) {
                pruneImageDisk(cacheDir);
            }
            if (!isWanted.still()) {
                return;
            }
            byte[] bytes =
                    kind == 0
                            ? decodeBase64(payload)
                            : kind == 1 ? readAsset(assets, payload) : readImageSource(payload, cacheDir);
            final Bitmap bmp = bytes == null ? null : decodeSampled(bytes, tw, th, mode);
            mainHandler.post(() -> {
                if (bmp != null) {
                    imageMemory.put(name + "|" + tw + "x" + th + "|" + mode, bmp);
                }
                then.ready(bmp);
            });
        });
    }

    /** The most pictures one touch has decoded in advance. */
    private static final int MOST_PREPARED = 2;
    private final java.util.HashSet<String> preparedPictures = new java.util.HashSet<>();

    /**
     * Decodes the pictures in {@code root} in the size of a page, because a finger has just been put on
     * it and the next screen may show one of them large.
     */
    private void preparePicturesIn(View root) {
        final int across = rootContainer.getWidth();
        if (across < 1) {
            return;
        }
        final int down = across * 3 / 4;
        int left = MOST_PREPARED;
        for (java.util.Map.Entry<Long, WantedImage> one : wantedImages.entrySet()) {
            View view = views.get(one.getKey());
            if (view == null || !isInside(view, root)) {
                continue;
            }
            final String name = pictureName(one.getValue());
            if (keptPicture(name, across, down, 0, true) == null && preparedPictures.add(name)) {
                decodeOffMain(one.getValue(), name, across, down, 0, () -> true, bmp -> preparedPictures.remove(name));
            }
            if (--left == 0) {
                return;
            }
        }
    }

    private static boolean isInside(View view, View root) {
        for (Object at = view; at instanceof View; at = ((View) at).getParent()) {
            if (at == root) {
                return true;
            }
        }
        return false;
    }

    private static byte[] decodeBase64(String payload) {
        try {
            return Base64.decode(payload, Base64.DEFAULT);
        } catch (IllegalArgumentException e) {
            return null;
        }
    }

    /** A picture of the package, or null where the package has none of that name. */
    private static byte[] readAsset(android.content.res.AssetManager assets, String name) {
        try {
            return readAll(assets.open(name));
        } catch (IOException | RuntimeException e) {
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
            final long person = PEOPLE.get();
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
                if (PEOPLE.get() == person) {
                    cacheDir.mkdirs();
                    try (FileOutputStream out = new FileOutputStream(cached)) {
                        out.write(body);
                    }
                    // Somebody signed out while it was written.
                    if (PEOPLE.get() != person) {
                        cached.delete();
                    }
                }
                return body;
            } finally {
                conn.disconnect();
            }
        } catch (IOException | RuntimeException e) {
            return null;
        }
    }

    /** Counts the sign-outs. A picture that was asked for before the last one is neither kept nor found again. */
    private static final java.util.concurrent.atomic.AtomicLong PEOPLE = new java.util.concurrent.atomic.AtomicLong();

    /** Deletes the pictures that were loaded. {@code false} when one is still there. Rust calls it at a sign-out. */
    static boolean forgetPictures(android.content.Context context) {
        PEOPLE.incrementAndGet();
        File[] files = new File(context.getCacheDir(), "scion-images").listFiles();
        boolean gone = true;
        for (File f : files == null ? new File[0] : files) {
            gone &= f.delete() || !f.exists();
        }
        return gone;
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
            case ROLE_SWITCH:
                return "android.widget.Switch";
            case ROLE_CHECKBOX:
                return "android.widget.CheckBox";
            case ROLE_RADIO:
                return "android.widget.RadioButton";
            case ROLE_SLIDER:
                return "android.widget.SeekBar";
            default:
                return null;
        }
    }

    private void setAccessibility(
            long id, String label, int roleCode, String hint, boolean disabled, String testId) {
        View view = fieldOf(id);
        if (view == null) {
            return;
        }
        AppliedAccessibility applied = accessibilityOf(id, view);
        if (applied.matches(label, roleCode, hint, disabled, testId)) {
            return;
        }
        applied.label = label;
        applied.roleCode = roleCode;
        applied.hint = hint;
        applied.disabled = disabled;
        applied.testId = testId;
        describe(view, applied);
        // UI tests find the view by its test id: Espresso `withTagValue`, and
        // `resource-id` for UiAutomator / Maestro (`<package>:id/<testId>`) through its
        // delegate. The spoken label stays what `contentDescription` says.
        applied.resourceName = testId == null ? null : activity.getPackageName() + ":id/" + testId;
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
    }

    private AppliedAccessibility accessibilityOf(long id, View view) {
        AppliedAccessibility applied = appliedAccessibility.get(id);
        if (applied == null) {
            applied = new AppliedAccessibility();
            appliedAccessibility.put(id, applied);
            view.setAccessibilityDelegate(applied);
        }
        return applied;
    }

    private static boolean isAtomicRole(int roleCode) {
        return roleCode == ROLE_BUTTON
                || roleCode == ROLE_HEADER
                || roleCode == ROLE_TEXT
                || roleCode == ROLE_IMAGE
                || roleCode == ROLE_LINK
                || roleCode == ROLE_TAB
                || roleCode == ROLE_SWITCH
                || roleCode == ROLE_CHECKBOX
                || roleCode == ROLE_RADIO
                || roleCode == ROLE_SLIDER;
    }

    /** What is read out for {@code view}: its label, and its value where there is no other place for it. */
    private void describe(View view, AppliedAccessibility applied) {
        if (applied.tree == A11Y_TREE_HIDDEN) {
            if (view instanceof ViewGroup) {
                syncGroupChildren((ViewGroup) view, false);
            }
            view.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS);
            return;
        }
        boolean navigableContainer =
                applied.tree == A11Y_TREE_MODAL
                        || (view instanceof ViewGroup
                                && applied.tree != A11Y_TREE_GROUP
                                && !isAtomicRole(applied.roleCode));
        if (navigableContainer) {
            if (view instanceof ViewGroup) {
                syncGroupChildren((ViewGroup) view, false);
            }
            if (view.getContentDescription() != null) {
                view.setContentDescription(null);
            }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                view.setAccessibilityPaneTitle(
                        applied.tree == A11Y_TREE_MODAL || applied.roleCode == ROLE_ALERT
                                ? applied.label
                                : null);
                view.setScreenReaderFocusable(false);
            }
            view.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
            return;
        }
        String spoken = applied.label;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            view.setStateDescription(applied.value);
        } else if (applied.value != null) {
            spoken = spoken == null ? applied.value : spoken + ", " + applied.value;
        }
        if (!Objects.equals(view.getContentDescription(), spoken)) {
            view.setContentDescription(spoken);
        }
        if (applied.tree == A11Y_TREE_GROUP) {
            view.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_YES);
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                view.setScreenReaderFocusable(true);
            }
            if (view instanceof ViewGroup) {
                syncGroupChildren((ViewGroup) view, true);
            }
        } else {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                view.setScreenReaderFocusable(false);
            }
            if (view instanceof ViewGroup) {
                syncGroupChildren((ViewGroup) view, false);
            }
            if (spoken != null || applied.state != 0) {
                view.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_YES);
            } else {
                view.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_AUTO);
            }
        }
    }

    private void setAccessibilityTree(long id, int tree) {
        View view = fieldOf(id);
        if (view == null) {
            return;
        }
        AppliedAccessibility applied = accessibilityOf(id, view);
        boolean wasModal = applied.tree == A11Y_TREE_MODAL;
        applied.tree = tree;
        if (tree == A11Y_TREE_MODAL) {
            modalIds.add(id);
        } else {
            modalIds.remove(id);
        }
        describe(view, applied);
        if (tree == A11Y_TREE_MODAL || wasModal) {
            syncModals();
            if (tree == A11Y_TREE_MODAL && !wasModal && view.getVisibility() == View.VISIBLE) {
                announceModal(view);
            }
        }
    }

    private void suppressGroupChild(View child, boolean hide) {
        if (hide) {
            if (!groupSuppressedImportance.containsKey(child)) {
                groupSuppressedImportance.put(child, child.getImportantForAccessibility());
            }
            child.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS);
        } else {
            Integer prev = groupSuppressedImportance.remove(child);
            if (prev != null) {
                child.setImportantForAccessibility(prev);
            }
        }
    }

    private void syncGroupChildren(ViewGroup group, boolean hide) {
        for (int i = 0; i < group.getChildCount(); i++) {
            suppressGroupChild(group.getChildAt(i), hide);
        }
    }

    /** Hides non-modal siblings from TalkBack while any {@link #A11Y_TREE_MODAL} view is visible. */
    private void syncModals() {
        for (Map.Entry<View, Integer> entry : modalSuppressedImportance.entrySet()) {
            entry.getKey().setImportantForAccessibility(entry.getValue());
        }
        modalSuppressedImportance.clear();
        View topModal = null;
        for (Long id : modalIds) {
            View candidate = views.get(id);
            if (candidate != null
                    && candidate.getVisibility() == View.VISIBLE
                    && candidate.getParent() instanceof ViewGroup) {
                topModal = candidate;
            }
        }
        if (topModal == null) {
            return;
        }
        View branch = topModal;
        while (branch != null && branch != rootContainer && branch.getParent() instanceof ViewGroup) {
            ViewGroup parent = (ViewGroup) branch.getParent();
            for (int i = 0; i < parent.getChildCount(); i++) {
                View sibling = parent.getChildAt(i);
                if (sibling != branch && !modalSuppressedImportance.containsKey(sibling)) {
                    modalSuppressedImportance.put(sibling, sibling.getImportantForAccessibility());
                    sibling.setImportantForAccessibility(
                            View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS);
                }
            }
            branch = parent;
        }
    }

    private void announceModal(View view) {
        AccessibilityManager services =
                (AccessibilityManager) activity.getSystemService(Context.ACCESSIBILITY_SERVICE);
        if (services != null && services.isEnabled() && view.isAttachedToWindow()) {
            view.sendAccessibilityEvent(AccessibilityEvent.TYPE_WINDOW_STATE_CHANGED);
        }
    }

    /**
     * Tells a screen reader that the screen changed and that reading starts again at this view.
     * TalkBack moves its place to the start of the window the event comes from.
     */
    private void announceScreen(long id) {
        View view = views.get(id);
        if (view == null) {
            return;
        }
        AccessibilityManager services =
                (AccessibilityManager) activity.getSystemService(Context.ACCESSIBILITY_SERVICE);
        if (services == null || !services.isEnabled() || !view.isAttachedToWindow()) {
            return;
        }
        view.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_YES);
        view.sendAccessibilityEvent(AccessibilityEvent.TYPE_WINDOW_STATE_CHANGED);
        view.performAccessibilityAction(AccessibilityNodeInfo.ACTION_ACCESSIBILITY_FOCUS, null);
    }

    private void setAccessibilityState(long id, int state, String value) {
        View view = fieldOf(id);
        if (view == null) {
            return;
        }
        AppliedAccessibility applied = accessibilityOf(id, view);
        boolean changed = applied.state != state;
        applied.state = state;
        applied.value = value;
        describe(view, applied);
        AccessibilityManager services =
                (AccessibilityManager) activity.getSystemService(Context.ACCESSIBILITY_SERVICE);
        if (changed && services.isEnabled() && view.isAttachedToWindow()) {
            AccessibilityEvent event =
                    AccessibilityEvent.obtain(AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED);
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                event.setContentChangeTypes(AccessibilityEvent.CONTENT_CHANGE_TYPE_STATE_DESCRIPTION);
            }
            view.sendAccessibilityEventUnchecked(event);
        }
    }

    private void pushRoute(String title, boolean animated) {
        if (title != null && !title.isEmpty()) {
            activity.setTitle(title);
        }
        if (animated && rootContainer.getWidth() > 0) {
            rootContainer.setTranslationX(rootContainer.getWidth() * 0.08f);
            animate(rootContainer)
                    .translationX(0f)
                    .setDuration(220)
                    .setInterpolator(new DecelerateInterpolator())
                    .start();
        }
    }

    private void popRoute(boolean animated) {
        if (animated && rootContainer.getWidth() > 0) {
            rootContainer.setTranslationX(-rootContainer.getWidth() * 0.06f);
            animate(rootContainer)
                    .translationX(0f)
                    .setDuration(200)
                    .setInterpolator(new DecelerateInterpolator())
                    .start();
        }
    }

    private void bindEvent(long id, int eventKind, long handlerId) {
        View view = fieldOf(id);
        if (view == null) {
            return;
        }
        if (eventKind == EVENT_TAP) {
            view.setClickable(true);
            if (view instanceof ScionFrameLayout) {
                ((ScionFrameLayout) view).tap = handlerId;
            }
            view.setOnClickListener(v -> {
                if (v instanceof ScionFrameLayout && ((ScionFrameLayout) v).backdrop) {
                    ScionFrameLayout overlay = (ScionFrameLayout) v;
                    if (!ScionOverlays.isBackdrop(overlay, overlay.downX, overlay.downY)) {
                        return;
                    }
                }
                activity.dispatchClick(handlerId);
            });
        } else if (eventKind == EVENT_SCROLL && Build.VERSION.SDK_INT >= 23) {
            // Every scroll change (recyclers rebind as rows cross the window), in dp. A parallax
            // header attached later shares this listener via `scrollHandlers`.
            scrollHandlers.put(id, handlerId);
            scrollListening.add(id);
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
        } else if (eventKind == EVENT_FOCUS_CHANGED) {
            // Posted: SetFocus moves focus while Rust is still applying the frame, and Rust cannot
            // be entered again until that frame returns.
            view.setOnFocusChangeListener((v, focused) -> rootContainer.post(() -> {
                if (fieldOf(id) == v) {
                    activity.dispatchFocus(handlerId, focused);
                }
            }));
        } else if (eventKind == EVENT_NAVIGATION) {
            navigationHandlers.put(id, handlerId);
        } else if (eventKind == EVENT_VALUE_CHANGED) {
            ScionControls.listen(view, value -> activity.dispatchValue(handlerId, value));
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
        } else {
            // Refresh needs androidx, and pans reach Rust through the motion bindings.
            Log.d(TAG, "event kind " + eventKind + " is not delivered on Android for "
                    + view.getClass().getSimpleName());
        }
    }
}
