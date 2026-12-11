package dev.scion.runner;

import android.app.Activity;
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
import android.content.pm.PackageManager;
import android.os.VibrationEffect;
import android.os.Vibrator;
import android.os.VibratorManager;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.IntentFilter;
import android.os.BatteryManager;
import android.os.PowerManager;
import android.net.ConnectivityManager;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.text.TextUtils;
import java.util.Locale;
import java.util.TimeZone;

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
    private DisplayManager.DisplayListener displayListener;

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

    /** DevTools tap-to-inspect: {@code true} when the touch was consumed. */
    public boolean interceptTouch(MotionEvent ev) {
        return devtools != null && devtools.interceptTouch(ev);
    }

    /** Back: {@code true} when a Scion route or sheet consumed it. */
    public boolean backPressed() {
        return mounter != null && mounter.handleBackPress();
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

    private static boolean isDarkMode(Configuration cfg) {
        return (cfg.uiMode & Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES;
    }

    @SuppressWarnings("deprecation")
    private void applyEdgeToEdgeSystemBars(boolean darkMode) {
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
                    rtl,
                    entry,
                    props);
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

    /** Forwards {@code onNewIntent} (deep links) to the native hook bus. */
    public void deliverNewIntent(Intent intent) {
        String data = (intent != null && intent.getData() != null) ? intent.getData().toString() : "";
        nativeOnNewIntent(data);
    }

    /** Forwards a runtime-permission result to the native hook bus. */
    public void deliverPermissionResult(String[] permissions, int[] grantResults) {
        if (permissions != null && grantResults != null) {
            nativeOnRequestPermissionsResult(permissions, grantResults);
        }
    }

    /** Forwards an activity result to the native hook bus. */
    public void deliverActivityResult(int requestCode, int resultCode) {
        nativeOnActivityResult(requestCode, resultCode);
    }

    // --- Wave 1 SDK native helpers (called from scion-android over JNI) ---

    private static final String SDK_CHANNEL_ID = "scion_default";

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

    /** Posts (or schedules after {@code delaySecs}) a local notification. */
    void scionNotify(int id, String title, String body, int delaySecs, int badge) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) {
            return;
        }
        scionEnsureNotificationChannel();
        final NotificationManager nm = (NotificationManager) getSystemService(Context.NOTIFICATION_SERVICE);
        if (nm == null) {
            return;
        }
        Notification.Builder builder = new Notification.Builder(this, SDK_CHANNEL_ID)
                .setContentTitle(title)
                .setContentText(body)
                .setSmallIcon(android.R.drawable.ic_dialog_info)
                .setAutoCancel(true);
        if (badge > 0) {
            builder.setNumber(badge);
        }
        final Notification notification = builder.build();
        if (delaySecs > 0) {
            new Handler(Looper.getMainLooper())
                    .postDelayed(() -> nm.notify(id, notification), delaySecs * 1000L);
        } else {
            nm.notify(id, notification);
        }
    }

    /** Cancels one pending/posted notification. */
    void scionCancelNotification(int id) {
        NotificationManager nm = (NotificationManager) getSystemService(Context.NOTIFICATION_SERVICE);
        if (nm != null) {
            nm.cancel(id);
        }
    }

    /** Cancels every notification this app posted. */
    void scionCancelAllNotifications() {
        NotificationManager nm = (NotificationManager) getSystemService(Context.NOTIFICATION_SERVICE);
        if (nm != null) {
            nm.cancelAll();
        }
    }

    /** App-icon badges are launcher-specific on Android; recorded via {@code setNumber} per notification. */
    void scionSetBadge(int count) {
        // No standard Android app-icon badge API; intentionally a no-op.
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

    /** Requests POST_NOTIFICATIONS (API 33+) via the owning activity; the result flows back through
     * {@link #deliverPermissionResult}. */
    void scionRequestNotificationPermission() {
        if (Build.VERSION.SDK_INT >= 33 && getBaseContext() instanceof Activity) {
            ((Activity) getBaseContext())
                    .requestPermissions(new String[] {"android.permission.POST_NOTIFICATIONS"}, 9701);
        }
    }

    /** Plays a haptic of the given kind (0-4 impact, 10-12 notification, 20 selection). */
    void scionVibrate(int kind) {
        Vibrator vibrator;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            VibratorManager vm = (VibratorManager) getSystemService(Context.VIBRATOR_MANAGER_SERVICE);
            vibrator = (vm != null) ? vm.getDefaultVibrator() : null;
        } else {
            vibrator = (Vibrator) getSystemService(Context.VIBRATOR_SERVICE);
        }
        if (vibrator == null || !vibrator.hasVibrator()) {
            return;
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
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            vibrator.vibrate(VibrationEffect.createOneShot(ms, amplitude));
        } else {
            vibrateLegacy(vibrator, ms);
        }
    }

    @SuppressWarnings("deprecation")
    private static void vibrateLegacy(Vibrator vibrator, long ms) {
        vibrator.vibrate(ms);
    }

    // --- filesystem ---

    /** Standard app directory path: 0 documents, 1 cache, 2 temp, 3 app-support (no-backup). */
    String scionFilesDir(int kind) {
        java.io.File dir;
        switch (kind) {
            case 1: dir = getCacheDir(); break;
            case 2: dir = getCacheDir(); break;
            case 3: dir = getNoBackupFilesDir(); break;
            default: dir = getFilesDir(); break;
        }
        return dir != null ? dir.getAbsolutePath() : "";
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

    private NetworkCapabilities activeCapabilities() {
        ConnectivityManager cm = connectivity();
        if (cm == null) {
            return null;
        }
        Network network = cm.getActiveNetwork();
        return network != null ? cm.getNetworkCapabilities(network) : null;
    }

    boolean scionNetworkConnected() {
        NetworkCapabilities caps = activeCapabilities();
        return caps != null && caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET);
    }

    int scionNetworkKind() {
        NetworkCapabilities caps = activeCapabilities();
        if (caps == null) {
            return 0;
        }
        if (caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI)) return 1;
        if (caps.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR)) return 2;
        if (caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET)) return 3;
        return 4;
    }

    boolean scionNetworkExpensive() {
        NetworkCapabilities caps = activeCapabilities();
        // Metered == expensive (the NOT_METERED capability is absent).
        return caps != null && !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED);
    }

    boolean scionNetworkConstrained() {
        NetworkCapabilities caps = activeCapabilities();
        if (caps == null || Build.VERSION.SDK_INT < 30) {
            return false;
        }
        return !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_CONGESTED);
    }

    private ConnectivityManager.NetworkCallback networkCallback;

    void scionNetworkStartMonitoring() {
        ConnectivityManager cm = connectivity();
        if (cm == null || networkCallback != null) {
            return;
        }
        networkCallback = new ConnectivityManager.NetworkCallback() {
            @Override public void onAvailable(Network network) { nativeOnNetworkChange(); }
            @Override public void onLost(Network network) { nativeOnNetworkChange(); }
            @Override public void onCapabilitiesChanged(Network network, NetworkCapabilities caps) { nativeOnNetworkChange(); }
        };
        cm.registerDefaultNetworkCallback(networkCallback);
    }

    void scionNetworkStopMonitoring() {
        ConnectivityManager cm = connectivity();
        if (cm != null && networkCallback != null) {
            cm.unregisterNetworkCallback(networkCallback);
            networkCallback = null;
        }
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

    public native void nativeOnResume();

    public native void nativeOnPause();

    public native void nativeOnNewIntent(String data);

    public native void nativeOnRequestPermissionsResult(String[] permissions, int[] grantResults);

    public native void nativeOnActivityResult(int requestCode, int resultCode);

    public native void nativeOnNetworkChange();

    public native void nativeFlushFrame();

    public native void nativeOnVsync(long frameTimeNanos);
}
