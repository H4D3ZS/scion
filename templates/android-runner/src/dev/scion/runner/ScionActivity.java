package dev.scion.runner;

import android.app.Activity;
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
        stopVsyncPump();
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
                            }
                            Choreographer.getInstance().postFrameCallback(this);
                        }
                    };
        }
        vsyncRunning = true;
        Choreographer.getInstance().postFrameCallback(vsyncCallback);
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
    }

    /** Called by {@link ScionViewMounter} when a native {@code EditText} changes. */
    void dispatchText(long handlerId, String text) {
        nativeDispatchText(handlerId, text);
    }

    /** Called by {@link ScionViewMounter} for a recognized swipe (pack::SWIPE_* code). */
    void dispatchSwipe(long handlerId, int directionCode) {
        nativeDispatchSwipe(handlerId, directionCode);
    }

    /** Called by {@link ScionViewMounter} on every scroll change (offsets in dp). */
    void dispatchScroll(long handlerId, float x, float y) {
        nativeDispatchScroll(handlerId, x, y);
    }

    /** Called by {@link ScionViewMounter} for events that carry no data. */
    void dispatchSimple(long handlerId) {
        nativeDispatchSimple(handlerId);
    }

    /** Called by {@link ScionViewMounter} when a web view navigates. */
    void dispatchNavigation(long handlerId, int phase, String url) {
        nativeDispatchNavigation(handlerId, phase, url);
    }

    /** Returns the view that Rust registered for a platform view slot, or null. */
    View createPlatformView(String slot) {
        return nativeCreatePlatformView(slot);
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

    public native void nativeFrameMetrics(long totalNanos, long layoutMeasureNanos, long drawNanos);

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

    public native View nativeCreatePlatformView(String slot);

    public native void nativeOnLifecycle(int code);

    public native void nativeFlushFrame();

    public native void nativeOnVsync(long frameTimeNanos);
}
