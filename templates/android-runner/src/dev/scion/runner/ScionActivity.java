package dev.scion.runner;

import android.app.Activity;
import android.content.pm.ActivityInfo;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.graphics.Insets;
import android.os.Build;
import android.os.Bundle;
import android.util.DisplayMetrics;
import android.view.View;
import android.view.WindowInsets;
import android.widget.FrameLayout;

/**
 * Zero-Gradle precompiled Android runner host for Project Scion.
 *
 * <p>Owns a single root {@link FrameLayout}, forwards live safe-area/IME insets and
 * configuration changes (dark mode, font scale, rotation) into Rust via JNI, and delegates
 * batched packed-array {@code MutationOp} frames to {@link ScionViewMounter}.
 */
public class ScionActivity extends Activity {
    private FrameLayout rootView;
    private ScionViewMounter mounter;
    private boolean initialized = false;

    private float insetTopDp = 0f;
    private float insetBottomDp = 0f;
    private float insetLeftDp = 0f;
    private float insetRightDp = 0f;
    private float keyboardHeightDp = 0f;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);

        loadAppNativeLibrary();

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            getWindow().setDecorFitsSystemWindows(false);
        }

        rootView = new FrameLayout(this);
        rootView.setClipChildren(false);
        rootView.setClipToPadding(false);
        setContentView(rootView);

        DisplayMetrics dm = getResources().getDisplayMetrics();
        float fontScale = getResources().getConfiguration().fontScale;
        mounter = new ScionViewMounter(this, rootView, dm.density, fontScale);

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

    @Override
    public void onConfigurationChanged(Configuration newConfig) {
        super.onConfigurationChanged(newConfig);
        if (mounter != null) {
            DisplayMetrics dm = getResources().getDisplayMetrics();
            mounter.updateMetrics(dm.density, newConfig.fontScale);
        }
        notifyViewportOrInit();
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
        boolean darkMode =
                (cfg.uiMode & Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES;

        float widthDp = widthPx / density;
        float heightDp = heightPx / density;
        mounter.updateMetrics(density, fontScale);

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
                    keyboardHeightDp);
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
                    keyboardHeightDp);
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
            float keyboardHeightDp);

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
            float keyboardHeightDp);

    public native void nativeDispatchClick(long handlerId);

    public native void nativeDispatchText(long handlerId, String text);

    public native void nativeFlushFrame();
}
