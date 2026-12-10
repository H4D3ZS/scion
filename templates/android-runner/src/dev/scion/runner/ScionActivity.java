package dev.scion.runner;

import android.app.Activity;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.hardware.display.DisplayManager;
import android.os.PowerManager;
import android.os.SystemClock;
import android.view.Display;
import android.content.pm.ActivityInfo;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.graphics.Color;
import android.graphics.Insets;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.system.ErrnoException;
import android.system.Os;
import android.util.DisplayMetrics;
import android.view.Choreographer;
import android.view.MotionEvent;
import android.view.View;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.WindowManager;
import android.widget.FrameLayout;
import android.window.OnBackInvokedDispatcher;

/**
 * Zero-Gradle precompiled Android runner host for Project Scion.
 *
 * <p>Owns a single root {@link FrameLayout}, forwards live safe-area/IME insets and
 * configuration changes (dark mode, font scale, rotation) into Rust via JNI, and delegates
 * batched packed-array {@code MutationOp} frames to {@link ScionViewMounter}.
 */
public class ScionActivity extends Activity {
    private static final int LIFECYCLE_FOREGROUND = 0;
    private static final int LIFECYCLE_INACTIVE = 1;
    private static final int LIFECYCLE_BACKGROUND = 2;
    private static final int LIFECYCLE_LOW_MEMORY = 3;

    private final Handler mainThread = new Handler(Looper.getMainLooper());
    private FrameLayout rootView;
    private ScionViewMounter mounter;
    private boolean initialized = false;
    private int lifecycle = LIFECYCLE_INACTIVE;

    /**
     * ProMotion-equivalent vsync pump (parity with the iOS {@code CADisplayLink}): drives the
     * reactive virtual clock once per display frame while the activity is resumed, so timers,
     * debouncers, and spring transitions advance in lock-step with the display refresh rate.
     */
    private Choreographer.FrameCallback vsyncCallback;
    private boolean vsyncRunning = false;

    /** Frame telemetry, perf HUD and tap-to-inspect; {@code null} in release builds. */
    private ScionDevtools devtools;

    // Refresh-rate negotiation (mirrors scion_core::display): no frame rate is assumed.
    private boolean resumed;
    private float maxHz = 60f;
    private int peakModeId;
    private boolean lowPower;
    /** Last applied demand (0 idle, 1 ambient, 2 interactive), -1 to force a re-apply. */
    private int appliedVote = -1;
    private int rustDemand = 2;
    private long holdUntilMs;
    private BroadcastReceiver powerReceiver;
    private DisplayManager.DisplayListener displayListener;

    private float insetTopDp = 0f;
    private float insetBottomDp = 0f;
    private float insetLeftDp = 0f;
    private float insetRightDp = 0f;
    private float keyboardHeightDp = 0f;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);

        // Where `scion_platform::storage` keeps its files.
        try {
            Os.setenv("SCION_APP_DATA_DIR", getFilesDir().getPath(), true);
        } catch (ErrnoException ignored) {
            // Storage calls will report the missing directory.
        }
        // `scion dev` / `scion bench` launch extras become the env the Rust DevTools reads.
        if (getIntent() != null) {
            try {
                if (getIntent().getBooleanExtra("scion.perf_overlay", false)) {
                    Os.setenv("SCION_PERF_OVERLAY", "1", true);
                }
                String bench = getIntent().getStringExtra("scion.bench");
                if (bench != null) {
                    Os.setenv("SCION_BENCH", bench, true);
                }
            } catch (ErrnoException ignored) {
                // DevTools defaults apply.
            }
        }
        loadAppNativeLibrary();

        rootView = new FrameLayout(this);
        rootView.setClipChildren(false);
        rootView.setClipToPadding(false);
        setContentView(rootView);

        applyEdgeToEdgeSystemBars(isDarkMode(getResources().getConfiguration()));

        DisplayMetrics dm = getResources().getDisplayMetrics();
        float fontScale = getResources().getConfiguration().fontScale;
        mounter = new ScionViewMounter(this, rootView, dm.density, fontScale);
        if (nativeDevtoolsEnabled()) {
            devtools = new ScionDevtools(this, mounter, mainThread);
        }
        if (Build.VERSION.SDK_INT >= 35) {
            // Let the system trade refresh rate for power when nothing votes high.
            getWindow().setFrameRatePowerSavingsBalanced(true);
        }
        refreshDisplayCaps();
        // Rust positions every view from the left edge, in right-to-left languages too.
        rootView.setLayoutDirection(View.LAYOUT_DIRECTION_LTR);

        rootView.setOnApplyWindowInsetsListener((view, insets) -> {
            updateInsetsFromWindow(insets);
            notifyViewportOrInit();
            return insets;
        });

        rootView.addOnLayoutChangeListener(
                (v, left, top, right, bottom, oldLeft, oldTop, oldRight, oldBottom) -> {
                    if (!initialized
                            || (right - left) != (oldRight - oldLeft)
                            || (bottom - top) != (oldBottom - oldTop)) {
                        notifyViewportOrInit();
                    }
                });

        rootView.requestApplyInsets();

        if (Build.VERSION.SDK_INT >= 34) {
            // Predictive back: gesture progress scales / rounds the visible predictive screen.
            getOnBackInvokedDispatcher()
                    .registerOnBackInvokedCallback(
                            OnBackInvokedDispatcher.PRIORITY_DEFAULT,
                            new android.window.OnBackAnimationCallback() {
                                @Override
                                public void onBackProgressed(android.window.BackEvent event) {
                                    if (mounter != null) {
                                        mounter.predictiveBackProgress(event.getProgress());
                                    }
                                }

                                @Override
                                public void onBackCancelled() {
                                    if (mounter != null) {
                                        mounter.predictiveBackCancelled();
                                    }
                                }

                                @Override
                                public void onBackInvoked() {
                                    if (mounter == null || !mounter.handleBackPress()) {
                                        finish();
                                    }
                                }
                            });
        } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            getOnBackInvokedDispatcher()
                    .registerOnBackInvokedCallback(
                            OnBackInvokedDispatcher.PRIORITY_DEFAULT,
                            () -> {
                                if (mounter == null || !mounter.handleBackPress()) {
                                    finish();
                                }
                            });
        }
    }

    @Override
    protected void onResume() {
        super.onResume();
        resumed = true;
        registerDisplayObservers();
        refreshDisplayCaps();
        startVsyncPump();
        if (devtools != null) {
            devtools.resume();
        }
        setLifecycle(LIFECYCLE_FOREGROUND);
    }

    @Override
    protected void onPause() {
        setLifecycle(LIFECYCLE_INACTIVE);
        super.onPause();
        resumed = false;
        stopVsyncPump();
        unregisterDisplayObservers();
        applyFrameVote(0);
        if (devtools != null) {
            devtools.pause();
        }
    }

    @Override
    protected void onStop() {
        setLifecycle(LIFECYCLE_BACKGROUND);
        super.onStop();
    }

    @Override
    protected void onDestroy() {
        if (mounter != null) {
            mounter.release();
        }
        super.onDestroy();
    }

    @Override
    public void onLowMemory() {
        super.onLowMemory();
        if (initialized) {
            nativeOnLifecycle(LIFECYCLE_LOW_MEMORY);
        }
    }

    @Override
    @SuppressWarnings("deprecation")
    public void onTrimMemory(int level) {
        super.onTrimMemory(level);
        // UI_HIDDEN only says the app left the screen, which onStop already reports.
        if (initialized && level >= TRIM_MEMORY_RUNNING_LOW && level != TRIM_MEMORY_UI_HIDDEN) {
            nativeOnLifecycle(LIFECYCLE_LOW_MEMORY);
        }
    }

    private void setLifecycle(int next) {
        lifecycle = next;
        if (initialized) {
            nativeOnLifecycle(next);
        }
    }

    /** Begins pumping the reactive clock on every display frame (idempotent). */
    private void startVsyncPump() {
        if (vsyncRunning) {
            return;
        }
        if (vsyncCallback == null) {
            vsyncCallback =
                    new Choreographer.FrameCallback() {
                        @Override
                        public void doFrame(long frameTimeNanos) {
                            if (!vsyncRunning) {
                                return;
                            }
                            if (initialized) {
                                if (devtools != null) {
                                    devtools.onFrame(frameTimeNanos);
                                }
                                nativeOnVsync(frameTimeNanos);
                                rustDemand = nativeFrameDemand();
                                applyFrameVote(currentVote());
                                if (rustDemand == 0) {
                                    // Idle: stop asking for frames so ARR / LTPO panels can drop.
                                    vsyncRunning = false;
                                    return;
                                }
                            }
                            Choreographer.getInstance().postFrameCallback(this);
                        }
                    };
        }
        vsyncRunning = true;
        Choreographer.getInstance().postFrameCallback(vsyncCallback);
    }

    /** Restarts the pump after input, async completions or viewport changes (idempotent). */
    private void ensureVsync() {
        if (resumed && !vsyncRunning) {
            if (devtools != null) {
                devtools.resetClock();
            }
            startVsyncPump();
        }
    }

    private int currentVote() {
        return SystemClock.uptimeMillis() < holdUntilMs ? 2 : rustDemand;
    }

    /**
     * Holds the panel maximum for {@code ms} while a native animation runs (pre-API 35; API 35+
     * votes per view in {@link ScionViewMounter#pace}).
     */
    void holdHighRate(long ms) {
        holdUntilMs = Math.max(holdUntilMs, SystemClock.uptimeMillis() + ms);
        applyFrameVote(2);
        mainThread.postDelayed(() -> applyFrameVote(currentVote()), ms + 32);
    }

    /**
     * Applies a frame-rate vote for {@code demand}: API 35+ casts a frame-rate category on the
     * root (animating views vote for themselves); below that the window prefers the peak display
     * mode while anything moves and releases it ({@code 0}) when idle.
     */
    private void applyFrameVote(int demand) {
        if (demand == appliedVote || rootView == null) {
            return;
        }
        appliedVote = demand;
        if (Build.VERSION.SDK_INT >= 35) {
            float category = demand == 0 ? View.REQUESTED_FRAME_RATE_CATEGORY_DEFAULT
                    : demand == 1 && lowPower ? View.REQUESTED_FRAME_RATE_CATEGORY_NORMAL
                    : View.REQUESTED_FRAME_RATE_CATEGORY_HIGH;
            rootView.setRequestedFrameRate(category);
            return;
        }
        Window window = getWindow();
        WindowManager.LayoutParams lp = window.getAttributes();
        int mode = demand == 0 ? 0 : peakModeId;
        float hz = demand == 0 ? 0f : demand == 1 && lowPower ? Math.min(maxHz, 30f) : maxHz;
        if (lp.preferredDisplayModeId != mode || lp.preferredRefreshRate != hz) {
            lp.preferredDisplayModeId = mode;
            lp.preferredRefreshRate = hz;
            window.setAttributes(lp);
        }
    }

    private Display currentDisplay() {
        return Build.VERSION.SDK_INT >= 30 ? getDisplay() : getWindowManager().getDefaultDisplay();
    }

    /**
     * Reads the panel's peak refresh rate at the current resolution from
     * {@code Display.getSupportedModes()} (90, 120, 144, 165, 185, 240Hz...), Battery Saver, and
     * adaptive refresh support ({@code Display.hasArrSupport}, API 36+), and publishes them.
     */
    private void refreshDisplayCaps() {
        Display display = currentDisplay();
        if (display == null) {
            return;
        }
        Display.Mode current = display.getMode();
        float best = display.getRefreshRate();
        int bestId = current.getModeId();
        for (Display.Mode mode : display.getSupportedModes()) {
            if (mode.getPhysicalWidth() == current.getPhysicalWidth()
                    && mode.getPhysicalHeight() == current.getPhysicalHeight()
                    && mode.getRefreshRate() > best) {
                best = mode.getRefreshRate();
                bestId = mode.getModeId();
            }
        }
        maxHz = best;
        peakModeId = bestId;
        PowerManager power = (PowerManager) getSystemService(Context.POWER_SERVICE);
        lowPower = power != null && power.isPowerSaveMode();
        boolean adaptive = Build.VERSION.SDK_INT >= 36 && display.hasArrSupport();
        ScionViewMounter.setDisplayState(maxHz, lowPower);
        nativeDisplayCaps(maxHz, lowPower, adaptive);
        appliedVote = -1;
        applyFrameVote(currentVote());
    }

    private void registerDisplayObservers() {
        if (powerReceiver == null) {
            powerReceiver = new BroadcastReceiver() {
                @Override
                public void onReceive(Context context, Intent intent) {
                    refreshDisplayCaps();
                    ensureVsync();
                }
            };
            IntentFilter filter = new IntentFilter(PowerManager.ACTION_POWER_SAVE_MODE_CHANGED);
            if (Build.VERSION.SDK_INT >= 33) {
                registerReceiver(powerReceiver, filter, Context.RECEIVER_NOT_EXPORTED);
            } else {
                registerReceiver(powerReceiver, filter);
            }
        }
        if (displayListener == null) {
            displayListener = new DisplayManager.DisplayListener() {
                @Override
                public void onDisplayAdded(int displayId) {}

                @Override
                public void onDisplayRemoved(int displayId) {}

                @Override
                public void onDisplayChanged(int displayId) {
                    refreshDisplayCaps();
                }
            };
            DisplayManager displays = (DisplayManager) getSystemService(Context.DISPLAY_SERVICE);
            if (displays != null) {
                displays.registerDisplayListener(displayListener, mainThread);
            }
        }
    }

    private void unregisterDisplayObservers() {
        if (powerReceiver != null) {
            unregisterReceiver(powerReceiver);
            powerReceiver = null;
        }
        if (displayListener != null) {
            DisplayManager displays = (DisplayManager) getSystemService(Context.DISPLAY_SERVICE);
            if (displays != null) {
                displays.unregisterDisplayListener(displayListener);
            }
            displayListener = null;
        }
    }

    /** Stops the per-frame clock pump when the activity is not visible, saving battery. */
    private void stopVsyncPump() {
        vsyncRunning = false;
        if (vsyncCallback != null) {
            Choreographer.getInstance().removeFrameCallback(vsyncCallback);
        }
    }

    @Override
    public boolean dispatchTouchEvent(MotionEvent ev) {
        if (devtools != null && devtools.interceptTouch(ev)) {
            return true;
        }
        return super.dispatchTouchEvent(ev);
    }

    @Override
    @SuppressWarnings("deprecation")
    public void onBackPressed() {
        if (mounter != null && mounter.handleBackPress()) {
            return;
        }
        super.onBackPressed();
    }

    @Override
    public void onConfigurationChanged(Configuration newConfig) {
        super.onConfigurationChanged(newConfig);
        applyEdgeToEdgeSystemBars(isDarkMode(newConfig));
        if (mounter != null) {
            DisplayMetrics dm = getResources().getDisplayMetrics();
            mounter.updateMetrics(dm.density, newConfig.fontScale, isRtl(newConfig));
        }
        if (rootView != null) {
            WindowInsets rootInsets = rootView.getRootWindowInsets();
            if (rootInsets != null) {
                updateInsetsFromWindow(rootInsets);
            }
            notifyViewportOrInit();
            rootView.requestApplyInsets();
        }
    }

    private static boolean isRtl(Configuration cfg) {
        return cfg.getLayoutDirection() == View.LAYOUT_DIRECTION_RTL;
    }

    private static boolean isDarkMode(Configuration cfg) {
        return (cfg.uiMode & Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES;
    }

    @SuppressWarnings("deprecation")
    private void applyEdgeToEdgeSystemBars(boolean darkMode) {
        Window window = getWindow();
        if (window == null) {
            return;
        }
        window.addFlags(WindowManager.LayoutParams.FLAG_DRAWS_SYSTEM_BAR_BACKGROUNDS);
        window.setStatusBarColor(Color.TRANSPARENT);
        window.setNavigationBarColor(Color.TRANSPARENT);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            window.setStatusBarContrastEnforced(false);
            window.setNavigationBarContrastEnforced(false);
        }

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            window.setDecorFitsSystemWindows(false);
            WindowInsetsController controller = window.getInsetsController();
            if (controller != null) {
                int lightBarsMask =
                        WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
                                | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
                int appearance = darkMode ? 0 : lightBarsMask;
                controller.setSystemBarsAppearance(appearance, lightBarsMask);
            }
        } else {
            View decor = window.getDecorView();
            if (decor != null) {
                int flags =
                        View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                                | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                                | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION;
                if (!darkMode) {
                    flags |= View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR;
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                        flags |= View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR;
                    }
                }
                decor.setSystemUiVisibility(flags);
            }
        }
    }

    private void loadAppNativeLibrary() {
        String libName = "hello_lippie";
        try {
            ActivityInfo info =
                    getPackageManager()
                            .getActivityInfo(getComponentName(), PackageManager.GET_META_DATA);
            if (info.metaData != null) {
                String configured = info.metaData.getString("scion.native_lib");
                if (configured != null && !configured.isEmpty()) {
                    libName = configured;
                }
            }
        } catch (PackageManager.NameNotFoundException ignored) {
            // Fall back to default library name.
        }
        System.loadLibrary(libName);
    }

    @SuppressWarnings("deprecation")
    private void updateInsetsFromWindow(WindowInsets insets) {
        float density = Math.max(getResources().getDisplayMetrics().density, 1f);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            Insets bars = insets.getInsets(WindowInsets.Type.systemBars());
            Insets ime = insets.getInsets(WindowInsets.Type.ime());
            insetTopDp = bars.top / density;
            insetBottomDp = bars.bottom / density;
            insetLeftDp = bars.left / density;
            insetRightDp = bars.right / density;
            keyboardHeightDp = ime.bottom / density;
        } else {
            insetTopDp = insets.getSystemWindowInsetTop() / density;
            insetBottomDp = insets.getSystemWindowInsetBottom() / density;
            insetLeftDp = insets.getSystemWindowInsetLeft() / density;
            insetRightDp = insets.getSystemWindowInsetRight() / density;
            keyboardHeightDp = 0f;
        }
    }

    private void notifyViewportOrInit() {
        if (rootView == null || mounter == null) {
            return;
        }
        ensureVsync();
        int widthPx = rootView.getWidth();
        int heightPx = rootView.getHeight();
        if (widthPx <= 0 || heightPx <= 0) {
            return;
        }

        DisplayMetrics dm = getResources().getDisplayMetrics();
        float density = Math.max(dm.density, 1f);
        Configuration cfg = getResources().getConfiguration();
        float fontScale = cfg.fontScale > 0f ? cfg.fontScale : 1f;
        boolean darkMode = isDarkMode(cfg);
        applyEdgeToEdgeSystemBars(darkMode);

        float widthDp = widthPx / density;
        float heightDp = heightPx / density;
        boolean rtl = isRtl(cfg);
        mounter.updateMetrics(density, fontScale, rtl);

        if (!initialized) {
            initialized = true;
            nativeInit(
                    mounter,
                    widthDp,
                    heightDp,
                    density,
                    fontScale,
                    darkMode,
                    insetTopDp,
                    insetBottomDp,
                    insetLeftDp,
                    insetRightDp,
                    keyboardHeightDp,
                    rtl);
            // The activity usually resumes before its first layout brings Rust up.
            nativeOnLifecycle(lifecycle);
        } else {
            nativeOnViewportChanged(
                    widthDp,
                    heightDp,
                    density,
                    fontScale,
                    darkMode,
                    insetTopDp,
                    insetBottomDp,
                    insetLeftDp,
                    insetRightDp,
                    keyboardHeightDp,
                    rtl);
        }
    }

    /** Called by {@link ScionViewMounter} when a native button is clicked. */
    void dispatchClick(long handlerId) {
        nativeDispatchClick(handlerId);
        ensureVsync();
    }

    /** Called by {@link ScionViewMounter} when a native {@code EditText} changes. */
    void dispatchText(long handlerId, String text) {
        nativeDispatchText(handlerId, text);
        ensureVsync();
    }

    /** Called by {@link ScionViewMounter} for a recognized swipe (pack::SWIPE_* code). */
    void dispatchSwipe(long handlerId, int directionCode) {
        nativeDispatchSwipe(handlerId, directionCode);
        ensureVsync();
    }

    /** Called by {@link ScionViewMounter} on every scroll change (offsets in dp). */
    void dispatchScroll(long handlerId, float x, float y) {
        nativeDispatchScroll(handlerId, x, y);
        ensureVsync();
    }

    /** Called by {@link ScionViewMounter} for events that carry no data. */
    void dispatchSimple(long handlerId) {
        nativeDispatchSimple(handlerId);
        ensureVsync();
    }

    /** Called by {@link ScionViewMounter} when a web view navigates. */
    void dispatchNavigation(long handlerId, int phase, String url) {
        nativeDispatchNavigation(handlerId, phase, url);
        ensureVsync();
    }

    /** Returns the view that Rust registered for a platform view slot, or null. */
    View createPlatformView(String slot, String params) {
        return nativeCreatePlatformView(slot, params);
    }

    /** Hands new parameters to the Rust update handler of {@code slot}. */
    void updatePlatformView(View view, String slot, String params) {
        nativeUpdatePlatformView(view, slot, params);
    }

    /** Runs the Rust unmount handler of {@code slot} before the view is detached. */
    void unmountPlatformView(View view, String slot) {
        nativeUnmountPlatformView(view, slot);
    }

    /** Asks Rust whether a web view may navigate to {@code url}. Safe to call from any thread. */
    int decideNavigation(long nodeId, String url) {
        return nativeDecideNavigation(nodeId, url);
    }

    /** Called by Rust from any thread when a background task has results for the UI thread. */
    public void postToMainThread() {
        mainThread.post(
                () -> {
                    if (initialized) {
                        nativeFlushFrame();
                        ensureVsync();
                    }
                });
    }

    public native void nativeInit(
            ScionViewMounter mounter,
            float widthDp,
            float heightDp,
            float density,
            float fontScale,
            boolean darkMode,
            float insetTopDp,
            float insetBottomDp,
            float insetLeftDp,
            float insetRightDp,
            float keyboardHeightDp,
            boolean rtl);

    public native void nativeOnViewportChanged(
            float widthDp,
            float heightDp,
            float density,
            float fontScale,
            boolean darkMode,
            float insetTopDp,
            float insetBottomDp,
            float insetLeftDp,
            float insetRightDp,
            float keyboardHeightDp,
            boolean rtl);

    public native void nativeDispatchClick(long handlerId);

    /** Whether the Rust library carries DevTools (debug builds or the `devtools` feature). */
    public native boolean nativeDevtoolsEnabled();

    public native void nativeFrameTelemetry(long frameTimeNanos, long dtNanos, long budgetNanos, long rssBytes);

    public native void nativeFrameMetrics(long totalNanos, long layoutMeasureNanos, long drawNanos, long syncNanos);

    /** Publishes the panel's peak refresh rate, Battery Saver and adaptive refresh support. */
    public native void nativeDisplayCaps(float maxHz, boolean lowPower, boolean adaptive);

    /** 0 idle (stop the pump), 1 ambient, 2 interactive. */
    public native int nativeFrameDemand();

    public native void nativeToggleOverlay();

    public native float[] nativeHudSnapshot();

    public native float[] nativeInspectNode(long nodeId, String className);

    public native long nativeSelectedNode();

    public native boolean nativeInspectMode();

    public native void nativeDispatchText(long handlerId, String text);

    public native void nativeDispatchSimple(long handlerId);

    public native void nativeDispatchScroll(long handlerId, float x, float y);

    public native void nativeDispatchSwipe(long handlerId, int directionCode);

    public native void nativeDispatchNavigation(long handlerId, int phase, String url);

    public native int nativeDecideNavigation(long nodeId, String url);

    public native View nativeCreatePlatformView(String slot, String params);

    public native void nativeUpdatePlatformView(View view, String slot, String params);

    public native void nativeUnmountPlatformView(View view, String slot);

    public native void nativeOnLifecycle(int code);

    public native void nativeFlushFrame();

    public native void nativeOnVsync(long frameTimeNanos);
}
