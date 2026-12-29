package dev.scion.runner;

import android.app.Activity;
import android.app.Fragment;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.ContextWrapper;
import android.content.Intent;
import android.content.IntentFilter;
import android.hardware.display.DisplayManager;
import android.os.PowerManager;
import android.os.SystemClock;
import android.view.Display;
import android.content.res.Configuration;
import android.graphics.Color;
import android.graphics.Insets;
import android.os.Build;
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
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.pm.PackageManager;
import android.os.VibrationEffect;
import android.os.Vibrator;
import android.os.VibratorManager;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.ContentResolver;
import android.content.IntentFilter;
import android.os.BatteryManager;
import android.os.PowerManager;
import android.net.ConnectivityManager;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.text.TextUtils;
import java.util.Locale;
import java.util.TimeZone;
import android.hardware.biometrics.BiometricPrompt;
import android.hardware.biometrics.BiometricManager;
import android.os.CancellationSignal;
import android.location.Location;
import android.location.LocationListener;
import android.location.LocationManager;
import android.net.Uri;
import android.database.Cursor;
import android.provider.OpenableColumns;
import android.provider.MediaStore;
import android.content.ContentValues;
import android.media.MediaPlayer;
import android.media.MediaRecorder;
import android.widget.VideoView;
import java.io.IOException;
import java.util.HashMap;
import java.util.Map;
import java.util.UUID;
import android.content.pm.ActivityInfo;
import java.util.concurrent.Executor;
import java.io.InputStream;
import java.io.OutputStream;
import java.io.File;
import java.io.FileOutputStream;

/**
 * The Scion runtime host: owns one root {@link FrameLayout}, forwards live safe-area/IME insets
 * and configuration changes (dark mode, font scale, rotation) into Rust via JNI, pumps the
 * reactive clock on every display frame, and delegates batched packed-array {@code MutationOp}
 * frames to {@link ScionViewMounter}.
 *
 * <p>{@link ScionActivity} wraps it for a whole-app Scion UI; {@link ScionFragment} wraps it to
 * embed one registered Scion screen inside an existing Android app. It is a {@link ContextWrapper}
 * around the owning activity, so native views are created with it as their context. One Scion
 * runtime runs per process.
 */
public final class ScionHost extends ContextWrapper {
    /** Receives the events a Scion screen emits for its host (name + JSON payload). */
    public interface EventListener {
        void onScionEvent(String name, String payloadJson);
    }

    /**
     * Receives every Rust panic the FFI firewall caught at a native entry point, as a structured
     * report for a crash reporter ({@code file} empty and {@code line} 0 when unknown). Without a
     * listener the report goes to logcat.
     */
    public interface CrashListener {
        void onScionCrash(String entryPoint, String message, String file, int line, String thread);
    }

    private final Activity activity;
    /** Registered screen to build ("" = the app's root builder) and its initial props (JSON). */
    private final String entry;
    private final String props;
    private EventListener listener;
    private CrashListener crashListener;
    /** The embedding fragment, which then receives the results of what this host starts. */
    private Fragment owner;

    private static final int LIFECYCLE_FOREGROUND = 0;
    private static final int LIFECYCLE_INACTIVE = 1;
    private static final int LIFECYCLE_BACKGROUND = 2;
    private static final int LIFECYCLE_LOW_MEMORY = 3;

    private final Handler mainThread = new Handler(Looper.getMainLooper());
    private final FrameLayout rootView;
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
    private android.database.ContentObserver reduceMotionObserver;
    private DisplayManager.DisplayListener displayListener;

    private Runnable onBackStateChanged;
    private float insetTopDp = 0f;
    private float insetBottomDp = 0f;
    private float insetLeftDp = 0f;
    private float insetRightDp = 0f;
    private float keyboardHeightDp = 0f;

    public ScionHost(Activity activity, FrameLayout rootView, String entry, String props) {
        super(activity);
        this.activity = activity;
        this.rootView = rootView;
        this.entry = entry == null ? "" : entry;
        this.props = props == null ? "" : props;

        // Where `scion_platform::storage` keeps its files.
        try {
            Os.setenv("SCION_APP_DATA_DIR", getFilesDir().getPath(), true);
        } catch (ErrnoException ignored) {
            // Storage calls will report the missing directory.
        }
        ScionJobService.attach(activity);
        rootView.setClipChildren(false);
        rootView.setClipToPadding(false);

        applyEdgeToEdgeSystemBars(isDarkMode(getResources().getConfiguration()));

        DisplayMetrics dm = getResources().getDisplayMetrics();
        float fontScale = getResources().getConfiguration().fontScale;
        mounter = new ScionViewMounter(this, rootView, dm.density, fontScale);
        if (nativeDevtoolsEnabled()) {
            devtools = new ScionDevtools(this, mounter, mainThread);
        }
        if (Build.VERSION.SDK_INT >= 35) {
            // Let the system trade refresh rate for power when nothing votes high.
            activity.getWindow().setFrameRatePowerSavingsBalanced(true);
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
    }

    /** Where screen events go; {@code null} drops them. */
    public void setEventListener(EventListener listener) {
        this.listener = listener;
    }

    /** Routes activity and permission results to {@code fragment}, not to its activity. */
    void setOwner(Fragment fragment) {
        this.owner = fragment;
    }

    private void startForResult(Intent intent, int requestCode) {
        if (owner != null) {
            owner.startActivityForResult(intent, requestCode);
        } else {
            activity.startActivityForResult(intent, requestCode);
        }
    }

    private void askPermissions(String[] permissions, int requestCode) {
        if (owner != null) {
            owner.requestPermissions(permissions, requestCode);
        } else {
            activity.requestPermissions(permissions, requestCode);
        }
    }

    /** Where caught Rust panics go; {@code null} logs them. */
    public void setCrashListener(CrashListener listener) {
        this.crashListener = listener;
    }

    /** Called by Rust (any thread) when the FFI firewall caught a panic. */
    void onCrash(String entryPoint, String message, String file, int line, String thread) {
        if (crashListener != null) {
            crashListener.onScionCrash(entryPoint, message, file, line, thread);
        } else {
            android.util.Log.e("Scion", "Rust panic in " + entryPoint + ": " + message + " (" + file + ":" + line + ", " + thread + ")");
        }
    }

    /** Called by Rust after the flush that emitted the event (UI thread). */
    void onHostEvent(String name, String payloadJson) {
        if (listener != null) {
            listener.onScionEvent(name, payloadJson);
        }
    }

    /** The window of the owning activity. */
    public Window getWindow() {
        return activity.getWindow();
    }

    /** The window manager of the owning activity. */
    public WindowManager getWindowManager() {
        return activity.getWindowManager();
    }

    /** The focused view of the owning activity, if any. */
    public View getCurrentFocus() {
        return activity.getCurrentFocus();
    }

    /** Sets the owning activity's title (a pushed route's title). */
    public void setTitle(CharSequence title) {
        activity.setTitle(title);
    }

    /** The mounter driving this host's views. */
    ScionViewMounter mounter() {
        return mounter;
    }

    /** Loads the app's Rust library (`System.loadLibrary`), once per process. */
    public static void loadNativeLibrary(String libName) {
        System.loadLibrary(libName);
    }

    /** The owning activity or fragment resumed. */
    public void resume() {
        resumed = true;
        registerDisplayObservers();
        refreshDisplayCaps();
        startVsyncPump();
        if (devtools != null) {
            devtools.resume();
        }
        setLifecycle(LIFECYCLE_FOREGROUND);
        nativeOnResume();
    }

    /** The owning activity or fragment paused. */
    public void pause() {
        setLifecycle(LIFECYCLE_INACTIVE);
        resumed = false;
        stopVsyncPump();
        unregisterDisplayObservers();
        applyFrameVote(0);
        if (devtools != null) {
            devtools.pause();
        }
        nativeOnPause();
    }

    /** The owning activity or fragment stopped. */
    public void stop() {
        setLifecycle(LIFECYCLE_BACKGROUND);
    }

    /** The owning activity or fragment is going away: releases every native view. */
    public void destroy() {
        scionNetworkStopMonitoring();
        scionLocationStopUpdates();
        if (biometricCancel != null) {
            biometricCancel.cancel();
            biometricCancel = null;
        }
        if (scionCamera != null) {
            scionCamera.release();
        }
        // Rust first: what it stops may still ask this host, and nothing may draw into it afterwards.
        if (initialized) {
            initialized = false;
            nativeOnDestroy();
        }
        if (mounter != null) {
            mounter.release();
        }
    }

    /** {@code onLowMemory} of the owner. */
    public void lowMemory() {
        if (initialized) {
            nativeOnLifecycle(LIFECYCLE_LOW_MEMORY);
        }
    }

    /** {@code onTrimMemory} of the owner. */
    @SuppressWarnings("deprecation")
    public void trimMemory(int level) {
        // UI_HIDDEN only says the app left the screen, which onStop already reports.
        if (initialized
                && level >= android.content.ComponentCallbacks2.TRIM_MEMORY_RUNNING_LOW
                && level != android.content.ComponentCallbacks2.TRIM_MEMORY_UI_HIDDEN) {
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
        Window window = activity.getWindow();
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
        return Build.VERSION.SDK_INT >= 30 ? activity.getDisplay() : activity.getWindowManager().getDefaultDisplay();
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
        refreshReduceMotion();
        appliedVote = -1;
        applyFrameVote(currentVote());
    }

    /**
     * Reports Android's "remove animations" accessibility preference to the Rust motion engine.
     *
     * <p>The platform expresses it as {@code Settings.Global.ANIMATOR_DURATION_SCALE == 0}, which
     * is what the accessibility toggle and Developer Options both write. Only the preference
     * travels: the engine decides per track whether to honour, ignore or soften it.
     */
    private void refreshReduceMotion() {
        boolean reduced = false;
        try {
            float scale =
                    android.provider.Settings.Global.getFloat(
                            getContentResolver(),
                            android.provider.Settings.Global.ANIMATOR_DURATION_SCALE,
                            1f);
            reduced = scale == 0f;
        } catch (Exception e) {
            // A restricted or absent setting is not a reason to fail a frame; assume full motion.
            android.util.Log.w("ScionHost", "could not read ANIMATOR_DURATION_SCALE: " + e.getMessage());
        }
        if (initialized) {
            nativeSetReduceMotion(reduced);
        }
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
        if (reduceMotionObserver == null) {
            // Quick settings and the accessibility shortcut change it without pausing the activity.
            reduceMotionObserver = new android.database.ContentObserver(mainThread) {
                @Override
                public void onChange(boolean selfChange) {
                    refreshReduceMotion();
                    ensureVsync();
                }
            };
            getContentResolver().registerContentObserver(
                    android.provider.Settings.Global.getUriFor(
                            android.provider.Settings.Global.ANIMATOR_DURATION_SCALE),
                    false,
                    reduceMotionObserver);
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
        if (reduceMotionObserver != null) {
            getContentResolver().unregisterContentObserver(reduceMotionObserver);
            reduceMotionObserver = null;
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

    /** DevTools tap-to-inspect: {@code true} when the touch was consumed. */
    public boolean interceptTouch(MotionEvent ev) {
        return devtools != null && devtools.interceptTouch(ev);
    }

    /** Notifies the owning activity whenever back-handling availability may have changed. */
    void setOnBackStateChanged(Runnable listener) {
        this.onBackStateChanged = listener;
        syncBackCallback();
    }

    /** Whether pressing or swiping Back is handled inside this host instead of exiting. */
    public boolean canHandleBack() {
        return mounter != null && mounter.canHandleBack();
    }

    void syncBackCallback() {
        if (onBackStateChanged != null) {
            onBackStateChanged.run();
        }
    }

    /** Back: {@code true} when a Scion route or sheet consumed it. */
    public boolean backPressed() {
        return mounter != null && mounter.handleBackPress();
    }

    /** The activity itself, which a dialog needs for its window. */
    Activity activity() {
        return activity;
    }

    /** {@code onConfigurationChanged} of the owner. */
    public void configurationChanged(Configuration newConfig) {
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

    static boolean isDarkMode(Configuration cfg) {
        return (cfg.uiMode & Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES;
    }

    /** What the app asked for with {@code scionSetStatusBar}: 0 follows the theme, 1 light, 2 dark icons. */
    private int statusBarContent;
    private boolean statusBarHidden;
    /**
     * The appearance the app is actually painting, once Rust has reported one. An app may hold a
     * light theme under a dark system; the bar icons belong to what is drawn behind them, not to
     * what the system would have chosen.
     */
    private Boolean surfaceDark;

    /** Whether the status bar draws dark icons. An app's choice outranks the theme. */
    static boolean darkStatusIcons(int content, boolean darkMode) {
        return content == 0 ? !darkMode : content == 2;
    }

    @SuppressWarnings("deprecation")
    private void applyEdgeToEdgeSystemBars(boolean darkMode) {
        if (surfaceDark != null) {
            darkMode = surfaceDark;
        }
        Window window = activity.getWindow();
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
        boolean darkIcons = darkStatusIcons(statusBarContent, darkMode);

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            window.setDecorFitsSystemWindows(false);
            WindowInsetsController controller = window.getInsetsController();
            if (controller != null) {
                int lightBarsMask =
                        WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
                                | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
                int appearance =
                        (darkIcons ? WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS : 0)
                                | (darkMode ? 0 : WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS);
                controller.setSystemBarsAppearance(appearance, lightBarsMask);
            }
        } else {
            View decor = window.getDecorView();
            if (decor != null) {
                int flags =
                        View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                                | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                                | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION;
                if (darkIcons) {
                    flags |= View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR;
                }
                if (!darkMode && Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                    flags |= View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR;
                }
                if (statusBarHidden) {
                    flags |= View.SYSTEM_UI_FLAG_FULLSCREEN;
                }
                decor.setSystemUiVisibility(flags);
            }
        }
    }

    @SuppressWarnings("deprecation")
    private void updateInsetsFromWindow(WindowInsets insets) {
        float density = Math.max(getResources().getDisplayMetrics().density, 1f);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            // The camera cutout is outside the bars when the phone lies on its side.
            Insets bars = insets.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
            Insets ime = insets.getInsets(WindowInsets.Type.ime());
            insetTopDp = bars.top / density;
            insetBottomDp = bars.bottom / density;
            insetLeftDp = bars.left / density;
            insetRightDp = bars.right / density;
            keyboardHeightDp = ime.bottom / density;
        } else {
            insetTopDp = insets.getSystemWindowInsetTop() / density;
            int[] bottom = ScionInsets.bottom(insets.getSystemWindowInsetBottom(), insets.getStableInsetBottom());
            insetBottomDp = bottom[0] / density;
            insetLeftDp = insets.getSystemWindowInsetLeft() / density;
            insetRightDp = insets.getSystemWindowInsetRight() / density;
            keyboardHeightDp = bottom[1] / density;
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
            // The first screen is built inside nativeInit, and has to know already.
            refreshReduceMotion();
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
                    rtl,
                    entry,
                    props);
            // The activity usually resumes before its first layout brings Rust up.
            nativeOnLifecycle(lifecycle);
            // The constructor read it before Rust could take it.
            refreshReduceMotion();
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
        mounter.metricsApplied();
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

    /** Called by {@link ScionViewMounter} when the user moves a slider or turns a switch. */
    void dispatchValue(long handlerId, float value) {
        nativeDispatchValue(handlerId, value);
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

    /**
     * Reports one pan recognizer sample for a motion-driven node. Rust buffers it and applies it
     * on the next frame, so this makes no decision about what the drag means.
     */
    void dispatchPanMotion(long id, int phase, float tx, float ty, float vx, float vy) {
        nativeDispatchPanMotion(id, phase, tx, ty, vx, vy);
        ensureVsync();
    }

    /** Reports a scroll-linked container's offset (points) for the Rust motion engine. */
    void dispatchScrollMotion(long id, float x, float y) {
        nativeDispatchScrollMotion(id, x, y);
        ensureVsync();
    }

    /** Called by {@link ScionViewMounter} for events that carry no data. */
    void dispatchSimple(long handlerId) {
        nativeDispatchSimple(handlerId);
        ensureVsync();
    }

    /** Called by {@link ScionViewMounter} when a view gains or loses input focus. */
    void dispatchFocus(long handlerId, boolean focused) {
        nativeDispatchFocus(handlerId, focused);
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

    /**
     * Forwards {@code onNewIntent}: the link or the tapped notification that opened the app again. One
     * that only brings it to the front says nothing that the lifecycle does not.
     */
    public void deliverNewIntent(Intent intent) {
        ScionLaunch launch = ScionLaunch.of(intent);
        if (launch.kind != ScionLaunch.USER) {
            deliverLaunch(launch);
        }
    }

    /** Tells Rust why the app was opened. It may come before {@code nativeInit}: Rust keeps it. */
    void deliverLaunch(ScionLaunch launch) {
        nativeOnLaunch(launch.kind, launch.claim, launch.id, launch.link, launch.payload);
        postToMainThread();
    }

    /** Forwards a runtime-permission result to the native hook bus. */
    public void deliverPermissionResult(String[] permissions, int[] grantResults) {
        if (permissions != null && grantResults != null) {
            for (int i = 0; i < Math.min(permissions.length, grantResults.length); i++) {
                permissionAnswers().edit().putBoolean(permissions[i], true).apply();
                if (scionCamera != null
                        && "android.permission.CAMERA".equals(permissions[i])
                        && grantResults[i] == PackageManager.PERMISSION_GRANTED) {
                    scionCamera.openIfClosed();
                }
            }
            nativeOnRequestPermissionsResult(permissions, grantResults);
            Runnable start = pendingLocationStart;
            if (start != null && scionLocationPermission() == 1) {
                pendingLocationStart = null;
                start.run();
            }
        }
    }

    /** Forwards an activity result to the native hook bus. */
    public void deliverActivityResult(int requestCode, int resultCode) {
        nativeOnActivityResult(requestCode, resultCode);
    }

    // --- Wave 1 SDK native helpers (called from scion-android over JNI) ---

    private static final String SDK_CHANNEL_ID = "scion_default";

    /** Permissions the user has answered: until then Android also reports them as denied. */
    private android.content.SharedPreferences permissionAnswers() {
        return getSharedPreferences("scion_permissions", Context.MODE_PRIVATE);
    }

    /** What each permission code of the Rust backend asks for; any one of them is enough. */
    private static String[] permissionsOf(int kind) {
        switch (kind) {
            case 1: return new String[] {"android.permission.CAMERA"};
            case 2: return new String[] {"android.permission.RECORD_AUDIO"};
            case 3:
                if (Build.VERSION.SDK_INT >= 33) {
                    return new String[] {
                            "android.permission.READ_MEDIA_IMAGES", "android.permission.READ_MEDIA_VIDEO"};
                }
                // Before Android 10 saving to the library needs the second one, in the same dialog.
                return Build.VERSION.SDK_INT >= 29
                        ? new String[] {"android.permission.READ_EXTERNAL_STORAGE"}
                        : new String[] {"android.permission.READ_EXTERNAL_STORAGE",
                                "android.permission.WRITE_EXTERNAL_STORAGE"};
            case 4: return new String[] {
                    "android.permission.ACCESS_FINE_LOCATION", "android.permission.ACCESS_COARSE_LOCATION"};
            default: return new String[0];
        }
    }

    /** Runtime permission status: 0 not asked yet, 1 granted, 2 denied. */
    int scionPermissionStatus(int kind) {
        boolean answered = false;
        for (String permission : permissionsOf(kind)) {
            if (checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED) {
                return 1;
            }
            answered |= permissionAnswers().getBoolean(permission, false);
        }
        return answered ? 2 : 0;
    }

    /** Shows the system dialog; the result flows back through {@link #deliverPermissionResult}. */
    void scionRequestPermission(int kind) {
        String[] permissions = permissionsOf(kind);
        if (permissions.length > 0 && scionPermissionStatus(kind) != 1) {
            askPermissions(permissions, 9705);
        }
    }

    /** Creates the default notification channel (API 26+); a no-op on older releases. */
    void scionEnsureNotificationChannel() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            NotificationManager nm = (NotificationManager) getSystemService(Context.NOTIFICATION_SERVICE);
            if (nm != null && nm.getNotificationChannel(SDK_CHANNEL_ID) == null) {
                NotificationChannel channel = new NotificationChannel(
                        SDK_CHANNEL_ID, "Notifications", NotificationManager.IMPORTANCE_DEFAULT);
                nm.createNotificationChannel(channel);
            }
        }
    }

    /** Delayed notifications that were not posted yet, by id; they outlive the activity. */
    private static final Map<Integer, Runnable> SCHEDULED = new HashMap<>();
    private static final Handler SCHEDULER = new Handler(Looper.getMainLooper());

    private static void unschedule(int id) {
        synchronized (SCHEDULED) {
            Runnable post = SCHEDULED.remove(id);
            if (post != null) {
                SCHEDULER.removeCallbacks(post);
            }
        }
    }

    @SuppressWarnings("deprecation")
    private Notification.Builder notificationBuilder() {
        return Build.VERSION.SDK_INT >= Build.VERSION_CODES.O
                ? new Notification.Builder(this, SDK_CHANNEL_ID)
                : new Notification.Builder(this);
    }

    /**
     * Posts (or schedules after {@code delaySecs}) a local notification; a tap opens the app, at
     * {@code link} unless it is empty. {@code false} when the user has not allowed notifications: the
     * system would drop it without a word.
     */
    boolean scionNotify(int id, String title, String body, int delaySecs, int badge, String link) {
        final NotificationManager nm = (NotificationManager) getSystemService(Context.NOTIFICATION_SERVICE);
        if (nm == null || scionNotificationPermission() != 1) {
            return false;
        }
        scionEnsureNotificationChannel();
        Notification.Builder builder = notificationBuilder()
                .setContentTitle(title)
                .setContentText(body)
                .setSmallIcon(android.R.drawable.ic_dialog_info)
                .setAutoCancel(true);
        if (badge > 0) {
            builder.setNumber(badge);
        }
        Intent launch = getPackageManager().getLaunchIntentForPackage(getPackageName());
        if (launch != null) {
            // Without the category it is not taken for the launcher's own icon, which only brings a
            // running app to the front.
            launch.removeCategory(Intent.CATEGORY_LAUNCHER);
            launch.putExtra(ScionLaunch.EXTRA_ID, String.valueOf(id));
            launch.putExtra(ScionLaunch.EXTRA_POSTED, System.currentTimeMillis());
            if (!link.isEmpty()) {
                launch.putExtra(ScionLaunch.EXTRA_LINK, link);
            }
            builder.setContentIntent(PendingIntent.getActivity(
                    this, id, launch, PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE));
        }
        final Notification notification = builder.build();
        unschedule(id);
        if (delaySecs > 0) {
            Runnable post = new Runnable() {
                @Override public void run() {
                    synchronized (SCHEDULED) {
                        // Cancelled or replaced after the looper had picked this one.
                        if (SCHEDULED.get(id) != this) {
                            return;
                        }
                        SCHEDULED.remove(id);
                        nm.notify(id, notification);
                    }
                }
            };
            synchronized (SCHEDULED) {
                SCHEDULED.put(id, post);
                SCHEDULER.postDelayed(post, delaySecs * 1000L);
            }
        } else {
            nm.notify(id, notification);
        }
        return true;
    }

    /** Cancels one pending/posted notification. */
    void scionCancelNotification(int id) {
        unschedule(id);
        NotificationManager nm = (NotificationManager) getSystemService(Context.NOTIFICATION_SERVICE);
        if (nm != null) {
            nm.cancel(id);
        }
    }

    /** Cancels every notification this app posted or scheduled. */
    void scionCancelAllNotifications() {
        synchronized (SCHEDULED) {
            for (Runnable post : SCHEDULED.values()) {
                SCHEDULER.removeCallbacks(post);
            }
            SCHEDULED.clear();
        }
        NotificationManager nm = (NotificationManager) getSystemService(Context.NOTIFICATION_SERVICE);
        if (nm != null) {
            nm.cancelAll();
        }
    }

    /** App-icon badges are launcher-specific on Android; recorded via {@code setNumber} per notification. */
    void scionSetBadge(int count) {
        // No standard Android app-icon badge API.
        android.util.Log.d("Scion", "set_badge(" + count + ") ignored: Android has no app-icon badge API");
    }

    /** Notification authorization: 1 granted, 2 denied. */
    int scionNotificationPermission() {
        if (Build.VERSION.SDK_INT >= 33) {
            int result = checkSelfPermission("android.permission.POST_NOTIFICATIONS");
            return result == PackageManager.PERMISSION_GRANTED ? 1 : 2;
        }
        NotificationManager nm = (NotificationManager) getSystemService(Context.NOTIFICATION_SERVICE);
        return (nm != null && nm.areNotificationsEnabled()) ? 1 : 2;
    }

    /** Requests POST_NOTIFICATIONS (API 33+) via the owner; the result flows back through
     * {@link #deliverPermissionResult}. */
    void scionRequestNotificationPermission() {
        if (Build.VERSION.SDK_INT >= 33) {
            askPermissions(new String[] {"android.permission.POST_NOTIFICATIONS"}, 9701);
        }
    }

    /**
     * Plays a haptic of the given kind (0-4 impact, 10-12 notification, 20 selection). Returns
     * {@code null}, or why nothing was felt: one of the {@link #scionHapticsProblem} answers.
     */
    String scionVibrate(int kind) {
        String problem = scionHapticsProblem();
        if (problem != null) {
            return problem;
        }
        long ms;
        int amplitude;
        switch (kind) {
            case 0: ms = 10; amplitude = 60; break;      // light impact
            case 1: ms = 20; amplitude = 128; break;     // medium impact
            case 2: ms = 35; amplitude = 255; break;     // heavy impact
            case 3: ms = 12; amplitude = 200; break;     // rigid
            case 4: ms = 25; amplitude = 80; break;      // soft
            case 10: ms = 20; amplitude = 180; break;    // success
            case 11: ms = 30; amplitude = 160; break;    // warning
            case 12: ms = 45; amplitude = 255; break;    // error
            default: ms = 8; amplitude = 40; break;      // selection (20)
        }
        Vibrator vibrator = vibrator();
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                vibrator.vibrate(VibrationEffect.createOneShot(ms, amplitude));
            } else {
                vibrateLegacy(vibrator, ms);
            }
            return null;
        } catch (RuntimeException e) {
            return "system:" + e;
        }
    }

    /**
     * What keeps a haptic from playing: {@code null} for nothing, {@code permission:} for one the
     * manifest does not declare, {@code hardware:} for a device without a motor.
     */
    String scionHapticsProblem() {
        if (checkSelfPermission("android.permission.VIBRATE") != PackageManager.PERMISSION_GRANTED) {
            return "permission:android.permission.VIBRATE is not in the manifest";
        }
        Vibrator vibrator = vibrator();
        return vibrator == null || !vibrator.hasVibrator() ? "hardware:this device has no vibrator" : null;
    }

    private Vibrator vibrator() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            VibratorManager vm = (VibratorManager) getSystemService(Context.VIBRATOR_MANAGER_SERVICE);
            return vm != null ? vm.getDefaultVibrator() : null;
        }
        return (Vibrator) getSystemService(Context.VIBRATOR_SERVICE);
    }

    @SuppressWarnings("deprecation")
    private static void vibrateLegacy(Vibrator vibrator, long ms) {
        vibrator.vibrate(ms);
    }

    // --- clipboard ---

    private ClipboardManager clipboard() {
        return (ClipboardManager) getSystemService(Context.CLIPBOARD_SERVICE);
    }

    String scionClipboardGet() {
        ClipboardManager cm = clipboard();
        if (cm == null || !cm.hasPrimaryClip()) {
            return "";
        }
        ClipData clip = cm.getPrimaryClip();
        if (clip == null || clip.getItemCount() == 0) {
            return "";
        }
        CharSequence text = clip.getItemAt(0).coerceToText(this);
        return text != null ? text.toString() : "";
    }

    void scionClipboardSet(String text) {
        ClipboardManager cm = clipboard();
        if (cm != null) {
            cm.setPrimaryClip(ClipData.newPlainText("scion", text));
        }
    }

    void scionClipboardClear() {
        ClipboardManager cm = clipboard();
        if (cm == null) {
            return;
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            cm.clearPrimaryClip();
        } else {
            cm.setPrimaryClip(ClipData.newPlainText("scion", ""));
        }
    }

    // --- device ---

    String scionDeviceBrand() { return Build.BRAND != null ? Build.BRAND : ""; }
    String scionDeviceManufacturer() { return Build.MANUFACTURER != null ? Build.MANUFACTURER : ""; }
    String scionDeviceModel() { return Build.MODEL != null ? Build.MODEL : ""; }
    String scionOsVersion() { return Build.VERSION.RELEASE != null ? Build.VERSION.RELEASE : ""; }

    boolean scionIsPhysicalDevice() {
        String fp = Build.FINGERPRINT == null ? "" : Build.FINGERPRINT;
        return !(fp.startsWith("generic") || fp.contains("emulator")
                || "goldfish".equals(Build.HARDWARE) || "ranchu".equals(Build.HARDWARE)
                || (Build.MODEL != null && Build.MODEL.contains("Emulator")));
    }

    String scionLocale() { return Locale.getDefault().toLanguageTag(); }
    String scionTimezone() { return TimeZone.getDefault().getID(); }

    boolean scionIsRtl() {
        return TextUtils.getLayoutDirectionFromLocale(Locale.getDefault()) == android.view.View.LAYOUT_DIRECTION_RTL;
    }

    private android.content.Intent batteryIntent() {
        return registerReceiver(null, new IntentFilter(android.content.Intent.ACTION_BATTERY_CHANGED));
    }

    float scionBatteryLevel() {
        android.content.Intent i = batteryIntent();
        if (i == null) {
            return -1f;
        }
        int level = i.getIntExtra(BatteryManager.EXTRA_LEVEL, -1);
        int scale = i.getIntExtra(BatteryManager.EXTRA_SCALE, -1);
        return (level >= 0 && scale > 0) ? (float) level / (float) scale : -1f;
    }

    int scionBatteryState() {
        android.content.Intent i = batteryIntent();
        if (i == null) {
            return 0;
        }
        int status = i.getIntExtra(BatteryManager.EXTRA_STATUS, -1);
        switch (status) {
            case BatteryManager.BATTERY_STATUS_CHARGING: return 1;
            case BatteryManager.BATTERY_STATUS_FULL: return 2;
            case BatteryManager.BATTERY_STATUS_DISCHARGING:
            case BatteryManager.BATTERY_STATUS_NOT_CHARGING: return 3;
            default: return 0;
        }
    }

    boolean scionLowPowerMode() {
        PowerManager pm = (PowerManager) getSystemService(Context.POWER_SERVICE);
        return pm != null && pm.isPowerSaveMode();
    }

    int scionThermalState() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) {
            return 0;
        }
        PowerManager pm = (PowerManager) getSystemService(Context.POWER_SERVICE);
        if (pm == null) {
            return 0;
        }
        switch (pm.getCurrentThermalStatus()) {
            case PowerManager.THERMAL_STATUS_NONE:
            case PowerManager.THERMAL_STATUS_LIGHT: return 1;
            case PowerManager.THERMAL_STATUS_MODERATE: return 2;
            case PowerManager.THERMAL_STATUS_SEVERE: return 3;
            case PowerManager.THERMAL_STATUS_CRITICAL:
            case PowerManager.THERMAL_STATUS_EMERGENCY:
            case PowerManager.THERMAL_STATUS_SHUTDOWN: return 4;
            default: return 0;
        }
    }

    // --- network ---

    private ConnectivityManager connectivity() {
        return (ConnectivityManager) getSystemService(Context.CONNECTIVITY_SERVICE);
    }

    /** {@link #scionNetworkState}: the answer cannot be had. */
    static final int NETWORK_UNKNOWN = -1;
    static final int NETWORK_CONNECTED = 1;
    static final int NETWORK_EXPENSIVE = 2;
    static final int NETWORK_CONSTRAINED = 4;
    /** The kind of link is above these bits: 0 none, 1 Wi-Fi, 2 cellular, 3 Ethernet, 4 another. */
    static final int NETWORK_KIND_SHIFT = 3;

    /**
     * The default network in one answer, so that its parts belong together, or
     * {@link #NETWORK_UNKNOWN} without the permission to look. "No network" is another answer.
     */
    int scionNetworkState() {
        ConnectivityManager cm = connectivity();
        if (cm == null || !mayReadNetwork()) {
            return NETWORK_UNKNOWN;
        }
        NetworkCapabilities caps;
        try {
            Network network = cm.getActiveNetwork();
            caps = network != null ? cm.getNetworkCapabilities(network) : null;
        } catch (SecurityException e) {
            return NETWORK_UNKNOWN;
        }
        if (caps == null) {
            return 0;
        }
        int kind = caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) ? 1
                : caps.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) ? 2
                : caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET) ? 3
                : 4;
        boolean metered = !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED);
        // Data Saver holds back an app on metered networks alone.
        boolean saving = metered
                && cm.getRestrictBackgroundStatus() == ConnectivityManager.RESTRICT_BACKGROUND_STATUS_ENABLED;
        return kind << NETWORK_KIND_SHIFT
                | (caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) ? NETWORK_CONNECTED : 0)
                | (metered ? NETWORK_EXPENSIVE : 0)
                | (saving ? NETWORK_CONSTRAINED : 0);
    }

    private boolean mayReadNetwork() {
        return checkSelfPermission("android.permission.ACCESS_NETWORK_STATE") == PackageManager.PERMISSION_GRANTED;
    }

    private ConnectivityManager.NetworkCallback networkCallback;

    synchronized void scionNetworkStartMonitoring() {
        ConnectivityManager cm = connectivity();
        // `scionNetworkState` says so where the permission is missing; to register would throw.
        if (cm == null || networkCallback != null || !mayReadNetwork()) {
            return;
        }
        ConnectivityManager.NetworkCallback callback = new ConnectivityManager.NetworkCallback() {
            @Override public void onAvailable(Network network) { nativeOnNetworkChange(); }
            @Override public void onLost(Network network) { nativeOnNetworkChange(); }
            @Override public void onCapabilitiesChanged(Network network, NetworkCapabilities caps) { nativeOnNetworkChange(); }
        };
        cm.registerDefaultNetworkCallback(callback);
        // Unregistering one that was refused throws.
        networkCallback = callback;
    }

    synchronized void scionNetworkStopMonitoring() {
        ConnectivityManager cm = connectivity();
        if (cm != null && networkCallback != null) {
            cm.unregisterNetworkCallback(networkCallback);
            networkCallback = null;
        }
    }

    // --- share ---

    void scionShareText(String text, String mime, String title) {
        Intent send = new Intent(Intent.ACTION_SEND);
        send.setType(mime == null || mime.isEmpty() ? "text/plain" : mime);
        send.putExtra(Intent.EXTRA_TEXT, text);
        startChooser(send, title);
    }

    private void startChooser(Intent send, String title) {
        Intent chooser = Intent.createChooser(send, title);
        chooser.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        startActivity(chooser);
    }

    // --- browser ---

    /** Opens {@code url} in the device's browser; {@code false} when no app took it. */
    boolean scionOpenUrl(String url) {
        try {
            Intent view = new Intent(Intent.ACTION_VIEW, Uri.parse(url));
            view.addCategory(Intent.CATEGORY_BROWSABLE);
            view.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            startActivity(view);
            return true;
        } catch (RuntimeException e) {
            return false;
        }
    }

    // --- system UI ---

    private float savedBrightness = -1f;

    /** Reports the appearance the app paints, so the bar icons are legible against it. */
    void scionSetSurfaceAppearance(boolean dark) {
        if (surfaceDark != null && surfaceDark == dark) {
            return;
        }
        surfaceDark = dark;
        applyEdgeToEdgeSystemBars(dark);
    }

    void scionSetStatusBar(int content, boolean hidden) {
        Window window = getWindow();
        if (window == null) {
            return;
        }
        // Every viewport update applies the bars again, so the choice has to be remembered.
        statusBarContent = content;
        statusBarHidden = hidden;
        applyEdgeToEdgeSystemBars(isDarkMode(getResources().getConfiguration()));
        if (Build.VERSION.SDK_INT >= 30) {
            WindowInsetsController controller = window.getDecorView().getWindowInsetsController();
            if (controller != null) {
                if (hidden) {
                    controller.hide(WindowInsets.Type.statusBars());
                } else {
                    controller.show(WindowInsets.Type.statusBars());
                }
            }
        }
    }

    void scionSetOrientation(int code) {
        Window window = getWindow();
        android.content.Context base = getBaseContext();
        if (!(base instanceof Activity)) {
            return;
        }
        int orientation;
        switch (code) {
            case 1: orientation = ActivityInfo.SCREEN_ORIENTATION_PORTRAIT; break;
            case 2: orientation = ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE; break;
            default: orientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED; break;
        }
        ((Activity) base).setRequestedOrientation(orientation);
    }

    void scionSetKeepAwake(boolean keepAwake) {
        Window window = getWindow();
        if (window == null) {
            return;
        }
        if (keepAwake) {
            window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        } else {
            window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        }
    }

    float scionGetBrightness() {
        Window window = getWindow();
        if (window == null) {
            return -1f;
        }
        float b = window.getAttributes().screenBrightness;
        return b < 0f ? -1f : b;
    }

    void scionSetBrightness(float value, boolean reset) {
        Window window = getWindow();
        if (window == null) {
            return;
        }
        WindowManager.LayoutParams lp = window.getAttributes();
        lp.screenBrightness = reset ? WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE : Math.max(0.01f, Math.min(1f, value));
        window.setAttributes(lp);
    }

    // --- biometrics ---

    private Executor mainExecutor() {
        return cmd -> new Handler(Looper.getMainLooper()).post(cmd);
    }

    int scionBiometricKind() {
        // Platform APIs don't expose the sensor modality directly; report a generic fingerprint
        // when biometric hardware can authenticate, else none.
        return scionBiometricCanAuthenticate() ? 1 : 0;
    }

    boolean scionBiometricCanAuthenticate() {
        if (Build.VERSION.SDK_INT < 29) {
            return false;
        }
        BiometricManager bm = (BiometricManager) getSystemService(Context.BIOMETRIC_SERVICE);
        return bm != null && bm.canAuthenticate() == BiometricManager.BIOMETRIC_SUCCESS;
    }

    /** Ends the prompt with its activity; its answer would otherwise come from a dead window. */
    private CancellationSignal biometricCancel;

    /** {@code requestId} comes back with the result, so a late answer never settles a newer request. */
    void scionBiometricAuthenticate(long requestId, String title, String subtitle, String reason, boolean allowFallback) {
        if (Build.VERSION.SDK_INT < 28 || !(getBaseContext() instanceof Activity)) {
            nativeOnBiometricResult(requestId, -1);
            return;
        }
        new Handler(Looper.getMainLooper()).post(() -> {
            try {
                BiometricPrompt.Builder builder = new BiometricPrompt.Builder(this)
                        .setTitle(title == null || title.isEmpty() ? "Authenticate" : title)
                        .setSubtitle(subtitle == null ? reason : subtitle);
                if (allowFallback && Build.VERSION.SDK_INT >= 30) {
                    builder.setAllowedAuthenticators(
                            BiometricManager.Authenticators.BIOMETRIC_STRONG
                                    | BiometricManager.Authenticators.DEVICE_CREDENTIAL);
                } else {
                    builder.setNegativeButton("Cancel", mainExecutor(), (d, w) -> nativeOnBiometricResult(requestId, 2));
                }
                BiometricPrompt prompt = builder.build();
                biometricCancel = new CancellationSignal();
                prompt.authenticate(biometricCancel, mainExecutor(),
                        new BiometricPrompt.AuthenticationCallback() {
                            @Override public void onAuthenticationSucceeded(BiometricPrompt.AuthenticationResult r) {
                                nativeOnBiometricResult(requestId, 0);
                            }
                            @Override public void onAuthenticationError(int code, CharSequence msg) {
                                // BIOMETRIC_ERROR_CANCELED = 5, BIOMETRIC_ERROR_USER_CANCELED = 10,
                                // BIOMETRIC_ERROR_NEGATIVE_BUTTON = 13.
                                nativeOnBiometricResult(requestId, code == 5 || code == 10 || code == 13 ? 2 : 3);
                            }
                            @Override public void onAuthenticationFailed() { /* ret--retry; final error arrives via onAuthenticationError */ }
                        });
            } catch (Exception e) {
                nativeOnBiometricResult(requestId, 3);
            }
        });
    }

    // --- location ---

    private LocationListener locationListener;
    /** A watch that began without the permission; {@link #deliverPermissionResult} starts it. */
    private volatile Runnable pendingLocationStart;

    private LocationManager locationManager() {
        return (LocationManager) getSystemService(Context.LOCATION_SERVICE);
    }

    void scionLocationRequestPermission(boolean always) {
        askPermissions(permissionsOf(4), 9702);
    }

    int scionLocationPermission() {
        int fine = checkSelfPermission("android.permission.ACCESS_FINE_LOCATION");
        int coarse = checkSelfPermission("android.permission.ACCESS_COARSE_LOCATION");
        return (fine == PackageManager.PERMISSION_GRANTED || coarse == PackageManager.PERMISSION_GRANTED) ? 1 : 2;
    }

    private String bestProvider(boolean highAccuracy) {
        LocationManager lm = locationManager();
        if (lm == null) {
            return null;
        }
        // Asking for GPS with only the approximate location granted throws before API 31.
        boolean gps = checkSelfPermission("android.permission.ACCESS_FINE_LOCATION") == PackageManager.PERMISSION_GRANTED
                && lm.isProviderEnabled(LocationManager.GPS_PROVIDER);
        if (highAccuracy && gps) {
            return LocationManager.GPS_PROVIDER;
        }
        if (lm.isProviderEnabled(LocationManager.NETWORK_PROVIDER)) {
            return LocationManager.NETWORK_PROVIDER;
        }
        return gps ? LocationManager.GPS_PROVIDER : null;
    }

    private void emitLocation(Location l) {
        nativeOnLocationUpdate(l.getLatitude(), l.getLongitude(),
                l.hasAccuracy() ? l.getAccuracy() : -1.0, l.getAltitude(),
                l.hasSpeed() ? l.getSpeed() : -1.0, l.hasBearing() ? l.getBearing() : -1.0, l.getTime());
    }

    @SuppressWarnings("MissingPermission")
    void scionLocationCurrent(boolean highAccuracy) {
        if (scionLocationPermission() != 1) {
            nativeOnLocationError("location permission not granted");
            return;
        }
        LocationManager lm = locationManager();
        String provider = bestProvider(highAccuracy);
        if (lm == null || provider == null) {
            nativeOnLocationError("no location provider available");
            return;
        }
        Location last = lm.getLastKnownLocation(provider);
        if (last != null) {
            emitLocation(last);
            return;
        }
        new Handler(Looper.getMainLooper()).post(() ->
                lm.requestSingleUpdate(provider, new LocationListener() {
                    @Override public void onLocationChanged(Location l) { emitLocation(l); }
                    // Abstract before API 30: a missing override crashes there.
                    @Override public void onStatusChanged(String p, int status, android.os.Bundle extras) {}
                    @Override public void onProviderDisabled(String p) {}
                    @Override public void onProviderEnabled(String p) {}
                }, Looper.getMainLooper()));
    }

    @SuppressWarnings("MissingPermission")
    void scionLocationStartUpdates(boolean highAccuracy, int minDistance) {
        if (scionLocationPermission() != 1) {
            pendingLocationStart = () -> scionLocationStartUpdates(highAccuracy, minDistance);
            nativeOnLocationError("location permission not granted");
            return;
        }
        pendingLocationStart = null;
        LocationManager lm = locationManager();
        String provider = bestProvider(highAccuracy);
        if (lm == null || provider == null) {
            nativeOnLocationError("no location provider available");
            return;
        }
        if (locationListener == null) {
            locationListener = new LocationListener() {
                @Override public void onLocationChanged(Location l) { emitLocation(l); }
                @Override public void onStatusChanged(String p, int status, android.os.Bundle extras) {}
                @Override public void onProviderDisabled(String p) {}
                @Override public void onProviderEnabled(String p) {}
            };
        }
        final String p = provider;
        final LocationListener listener = locationListener;
        new Handler(Looper.getMainLooper()).post(() -> {
            // Stopped before the looper got here.
            if (locationListener == listener) {
                lm.requestLocationUpdates(p, 1000L, (float) minDistance, listener, Looper.getMainLooper());
            }
        });
    }

    void scionLocationStopUpdates() {
        pendingLocationStart = null;
        LocationManager lm = locationManager();
        if (lm != null && locationListener != null) {
            lm.removeUpdates(locationListener);
            locationListener = null;
        }
    }

    // --- document picker ---

    private static final int PICK_DOCUMENT_REQUEST = 9703;
    private boolean pickCopyToCache;

    /** Returns whether there is an activity to show it in. If so, {@code nativeOnDocumentPicked} follows. */
    boolean scionPickDocuments(String mimeCsv, boolean allowMultiple, boolean copyToCache) {
        if (activity.isDestroyed()) {
            return false;
        }
        pickCopyToCache = copyToCache;
        Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT);
        intent.addCategory(Intent.CATEGORY_OPENABLE);
        String[] mimes = (mimeCsv == null || mimeCsv.isEmpty()) ? new String[] {"*/*"} : mimeCsv.split(",");
        intent.setType(mimes.length == 1 ? mimes[0] : "*/*");
        if (mimes.length > 1) {
            intent.putExtra(Intent.EXTRA_MIME_TYPES, mimes);
        }
        intent.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, allowMultiple);
        startForResult(intent, PICK_DOCUMENT_REQUEST);
        return true;
    }

    /** Called from {@link ScionActivity#onActivityResult}: resolves picked documents and reports them. */
    void handleActivityResultData(int requestCode, int resultCode, Intent data) {
        if (requestCode == PICK_PHOTOS_REQUEST) {
            nativeOnPhotosPicked(ScionPicks.records(resultCode, data, this::appendPhoto));
        } else if (requestCode == PICK_DOCUMENT_REQUEST) {
            nativeOnDocumentPicked(ScionPicks.records(resultCode, data, this::appendDocument));
        }
    }

    /**
     * The file name to store a picked document under. Its display name comes from another app's
     * provider, so it may hold path separators or {@code ..}.
     */
    static String safeFileName(String name) {
        String base = name.substring(Math.max(name.lastIndexOf('/'), name.lastIndexOf('\\')) + 1)
                .replaceAll("[\\x00-\\x1f\\x7f:*?\"<>|]", "_")
                .trim();
        if (base.length() > 80) {
            // The end holds the extension.
            base = base.substring(base.length() - 80);
        }
        return base.isEmpty() || base.equals(".") || base.equals("..") ? "document" : base;
    }

    private void appendDocument(StringBuilder records, Uri uri) {
        String name = "document";
        long size = 0;
        ContentResolver resolver = getContentResolver();
        try (Cursor c = resolver.query(uri, null, null, null, null)) {
            if (c != null && c.moveToFirst()) {
                int nameIdx = c.getColumnIndex(OpenableColumns.DISPLAY_NAME);
                int sizeIdx = c.getColumnIndex(OpenableColumns.SIZE);
                String shown = nameIdx >= 0 ? c.getString(nameIdx) : null;
                if (shown != null && !shown.isEmpty()) { name = shown; }
                if (sizeIdx >= 0 && !c.isNull(sizeIdx)) { size = c.getLong(sizeIdx); }
            }
        } catch (Exception ignored) {
            // fall through with defaults
        }
        String mime = resolver.getType(uri);
        if (mime == null) { mime = ""; }
        String localPath = "";
        if (pickCopyToCache) {
            File dir = new File(getCacheDir(), "scion-documents/" + UUID.randomUUID());
            dir.mkdirs();
            File dest = new File(dir, safeFileName(name));
            try (InputStream in = resolver.openInputStream(uri); OutputStream out = new FileOutputStream(dest)) {
                if (in != null) {
                    byte[] buf = new byte[8192];
                    int n;
                    long copied = 0;
                    while ((n = in.read(buf)) > 0) { out.write(buf, 0, n); copied += n; }
                    if (size == 0) { size = copied; }
                    localPath = dest.getAbsolutePath();
                }
            } catch (Exception ignored) {
                localPath = "";
            }
        }
        // Tabs and newlines separate the fields and the records.
        name = name.replaceAll("[\\t\\r\\n]", " ");
        mime = mime.replaceAll("[\\t\\r\\n]", " ");
        records.append(name).append('\t').append(uri.toString()).append('\t')
                .append(localPath).append('\t').append(mime).append('\t').append(size).append('\n');
    }

    // ========================================================================================
    // Wave 1 media modules (camera, photos, media-library, audio, video) — Increment 4
    // ========================================================================================

    private static final int PICK_PHOTOS_REQUEST = 9704;

    // --- audio (MediaPlayer playback + MediaRecorder capture) ---

    private final HashMap<Integer, MediaPlayer> audioPlayers = new HashMap<>();
    private MediaRecorder audioRecorder;
    private String audioRecordingPath;

    boolean scionAudioPlay(int id, String path, boolean looping, float volume) {
        try {
            MediaPlayer mp = new MediaPlayer();
            mp.setDataSource(path);
            mp.setLooping(looping);
            mp.setVolume(volume, volume);
            mp.prepare();
            mp.start();
            mp.setOnCompletionListener(p -> { if (!p.isLooping()) { scionAudioStop(id); } });
            audioPlayers.put(id, mp);
            return true;
        } catch (IOException | IllegalStateException | IllegalArgumentException e) {
            return false;
        }
    }

    void scionAudioPause(int id) {
        MediaPlayer mp = audioPlayers.get(id);
        if (mp != null) { try { mp.pause(); } catch (IllegalStateException ignored) {} }
    }

    void scionAudioResume(int id) {
        MediaPlayer mp = audioPlayers.get(id);
        if (mp != null) { try { mp.start(); } catch (IllegalStateException ignored) {} }
    }

    void scionAudioStop(int id) {
        MediaPlayer mp = audioPlayers.remove(id);
        if (mp != null) { try { mp.stop(); } catch (IllegalStateException ignored) {} mp.release(); }
    }

    void scionAudioSetVolume(int id, float volume) {
        MediaPlayer mp = audioPlayers.get(id);
        if (mp != null) { try { mp.setVolume(volume, volume); } catch (IllegalStateException ignored) {} }
    }

    boolean scionAudioStartRecording(String path) {
        if (audioRecorder != null) { return false; }
        try {
            MediaRecorder r = Build.VERSION.SDK_INT >= 31 ? new MediaRecorder(this) : newRecorderLegacy();
            r.setAudioSource(MediaRecorder.AudioSource.MIC);
            r.setOutputFormat(MediaRecorder.OutputFormat.MPEG_4);
            r.setAudioEncoder(MediaRecorder.AudioEncoder.AAC);
            r.setOutputFile(path);
            r.prepare();
            r.start();
            audioRecorder = r;
            audioRecordingPath = path;
            return true;
        } catch (IOException | RuntimeException e) {
            audioRecorder = null;
            return false;
        }
    }

    @SuppressWarnings("deprecation")
    private MediaRecorder newRecorderLegacy() {
        return new MediaRecorder();
    }

    String scionAudioStopRecording() {
        if (audioRecorder == null) { return null; }
        String path = audioRecordingPath;
        try { audioRecorder.stop(); } catch (RuntimeException ignored) {}
        audioRecorder.release();
        audioRecorder = null;
        audioRecordingPath = null;
        return path;
    }

    boolean scionAudioIsRecording() {
        return audioRecorder != null;
    }

    // --- media library (MediaStore inserts) ---

    String scionSaveImage(String path) {
        return saveToMediaStore(path, false);
    }

    String scionSaveVideo(String path) {
        return saveToMediaStore(path, true);
    }

    private String saveToMediaStore(String path, boolean isVideo) {
        File src = new File(path);
        if (!src.isFile()) { return ""; }
        ContentResolver resolver = getContentResolver();
        ContentValues values = new ContentValues();
        values.put(MediaStore.MediaColumns.DISPLAY_NAME, src.getName());
        Uri collection = isVideo
                ? MediaStore.Video.Media.EXTERNAL_CONTENT_URI
                : MediaStore.Images.Media.EXTERNAL_CONTENT_URI;
        Uri item = resolver.insert(collection, values);
        if (item == null) { return ""; }
        try (InputStream in = new java.io.FileInputStream(src); OutputStream out = resolver.openOutputStream(item)) {
            if (out == null) { return ""; }
            byte[] buf = new byte[8192];
            int n;
            while ((n = in.read(buf)) > 0) { out.write(buf, 0, n); }
            return item.toString();
        } catch (Exception e) {
            resolver.delete(item, null, null);
            return "";
        }
    }

    // --- photos (system picker via ACTION_GET_CONTENT) ---

    /** Returns whether there is an activity to show it in. If so, {@code nativeOnPhotosPicked} follows. */
    boolean scionPickPhotos(int filter, boolean allowMultiple, int max) {
        if (activity.isDestroyed()) {
            return false;
        }
        Intent intent = new Intent(Intent.ACTION_GET_CONTENT);
        intent.addCategory(Intent.CATEGORY_OPENABLE);
        String type = filter == 1 ? "video/*" : filter == 2 ? "*/*" : "image/*";
        intent.setType(type);
        if (filter == 2) {
            intent.putExtra(Intent.EXTRA_MIME_TYPES, new String[] {"image/*", "video/*"});
        }
        intent.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, allowMultiple);
        startForResult(intent, PICK_PHOTOS_REQUEST);
        return true;
    }

    private void appendPhoto(StringBuilder records, Uri uri) throws IOException {
        ContentResolver resolver = getContentResolver();
        String mime = resolver.getType(uri);
        if (mime == null) { mime = ""; }
        boolean isVideo = mime.startsWith("video");
        String ext = isVideo ? ".mp4" : ".jpg";
        File dest = new File(getCacheDir(), "scion-media-" + System.nanoTime() + ext);
        try (InputStream in = resolver.openInputStream(uri); OutputStream out = new FileOutputStream(dest)) {
            if (in == null) { throw new IOException("the app that has it gave no file"); }
            byte[] buf = new byte[8192];
            int n;
            while ((n = in.read(buf)) > 0) { out.write(buf, 0, n); }
        }
        records.append(dest.getAbsolutePath()).append('\t').append(mime).append('\t')
                .append(isVideo ? '1' : '0').append('\n');
    }

    // --- camera (Camera2 via ScionCamera) ---

    private ScionCamera scionCamera;

    private ScionCamera camera() {
        if (scionCamera == null) {
            scionCamera = new ScionCamera(getBaseContext(), this);
        }
        return scionCamera;
    }

    View scionCreateCameraPreview(String params) {
        return camera().createPreview();
    }

    void scionCameraCapturePhoto() {
        camera().capturePhoto();
    }

    boolean scionCameraStartRecording() {
        // Camera movie recording is not wired on Android yet; the SDK reports Unavailable.
        return false;
    }

    void scionCameraStopRecording() {
        nativeOnCameraCapture("");
    }

    void scionCameraTorch(boolean on) {
        camera().setTorch(on);
    }

    void scionCameraSwitch(boolean front) {
        camera().switchCamera(front);
    }

    void scionCameraSetZoom(float factor) {
        camera().setZoom(factor);
    }

    // --- video (VideoView platform view) ---

    private VideoView scionVideoView;

    View scionCreateVideoView(String params) {
        VideoView v = new VideoView(getBaseContext());
        scionVideoView = v;
        if (params != null && !params.trim().isEmpty()) {
            scionVideoLoad(params.trim());
        }
        return v;
    }

    String scionVideoLoad(String uri) {
        if (scionVideoView == null) { return ""; }
        try {
            scionVideoView.setVideoURI(Uri.parse(uri));
            return "ok";
        } catch (Exception e) {
            return "";
        }
    }

    void scionVideoPlay() { if (scionVideoView != null) { scionVideoView.start(); } }

    void scionVideoPause() { if (scionVideoView != null) { scionVideoView.pause(); } }

    void scionVideoSeek(int positionMs) { if (scionVideoView != null) { scionVideoView.seekTo(positionMs); } }

    void scionVideoSetMuted(boolean muted) {
        // VideoView exposes no direct mute; a no-op keeps the surface alive. Volume control lands
        // with the MediaPlayer-backed player in a later wave.
    }

    int scionVideoPosition() { return scionVideoView != null ? scionVideoView.getCurrentPosition() : 0; }

    int scionVideoDuration() { int d = scionVideoView != null ? scionVideoView.getDuration() : 0; return Math.max(d, 0); }

    // --- native callbacks for the media modules ---

    public native void nativeOnPhotosPicked(String records);

    public native void nativeOnCameraCapture(String path);

    public native String nativeOnQrLumaFrame(int width, int height, byte[] luma, long timestampMs);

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
            boolean rtl,
            String entry,
            String props);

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

    /** Reports the system "remove animations" preference to the shared Rust motion engine. */
    public native void nativeSetReduceMotion(boolean reduced);

    public native void nativeToggleOverlay();

    public native float[] nativeHudSnapshot();

    public native float[] nativeInspectNode(long nodeId, String className);

    public native long nativeSelectedNode();

    public native boolean nativeInspectMode();

    public native void nativeDispatchText(long handlerId, String text);

    public native void nativeDispatchValue(long handlerId, float value);

    public native void nativeDispatchSimple(long handlerId);

    public native void nativeDispatchFocus(long handlerId, boolean focused);

    public native void nativeDispatchScroll(long handlerId, float x, float y);

    public native void nativeDispatchPanMotion(
            long nodeId, int phase, float tx, float ty, float vx, float vy);

    public native void nativeDispatchScrollMotion(long nodeId, float x, float y);

    public native void nativeDispatchSwipe(long handlerId, int directionCode);

    public native void nativeDispatchNavigation(long handlerId, int phase, String url);

    public native int nativeDecideNavigation(long nodeId, String url);

    public native View nativeCreatePlatformView(String slot, String params);

    public native void nativeUpdatePlatformView(View view, String slot, String params);

    public native void nativeUnmountPlatformView(View view, String slot);

    public native void nativeOnLifecycle(int code);

    public native void nativeOnResume();

    public native void nativeOnPause();

    public native void nativeOnDestroy();

    public native void nativeOnLaunch(int kind, String claim, String id, String link, String payload);

    public native void nativeOnRequestPermissionsResult(String[] permissions, int[] grantResults);

    public native void nativeOnActivityResult(int requestCode, int resultCode);

    public native void nativeOnNetworkChange();

    public native void nativeOnBiometricResult(long requestId, int code);

    public native void nativeOnLocationUpdate(double lat, double lng, double accuracy, double altitude, double speed, double heading, long timestampMs);

    public native void nativeOnLocationError(String message);

    public native void nativeOnDocumentPicked(String records);

    public native void nativeFlushFrame();

    public native void nativeOnVsync(long frameTimeNanos);
}
