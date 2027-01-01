package dev.scion.runner;

import android.app.Activity;
import android.content.Intent;
import android.content.pm.ActivityInfo;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.os.Build;
import android.os.Bundle;
import android.system.ErrnoException;
import android.system.Os;
import android.view.MotionEvent;
import android.widget.FrameLayout;
import android.window.OnBackInvokedCallback;
import android.window.OnBackInvokedDispatcher;

/**
 * Zero-Gradle precompiled Android runner activity for a whole-app Scion UI: loads the app's
 * Rust library, hands its content view to a {@link ScionHost} and forwards the activity
 * lifecycle, back and configuration changes to it.
 */
public class ScionActivity extends Activity {
    private FrameLayout rootView;
    private ScionHost host;
    private Object backCallback;
    private boolean backCallbackRegistered;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        // `scion dev` / `scion bench` launch extras become the env the Rust DevTools reads.
        Intent intent = getIntent();
        String bench = null;
        double benchSeconds = 10.0;
        if (intent != null) {
            try {
                if (intent.getBooleanExtra("scion.perf_overlay", false)) {
                    Os.setenv("SCION_PERF_OVERLAY", "1", true);
                } else if (intent.hasExtra("scion.perf_overlay")) {
                    Os.setenv("SCION_PERF_OVERLAY", "0", true);
                }
                bench = intent.getStringExtra("scion.bench");
                if (bench == null) {
                    bench = intent.getStringExtra("SCION_BENCH");
                }
                if (bench != null && !bench.isEmpty()) {
                    Os.setenv("SCION_BENCH", bench, true);
                }
                String secondsExtra = intent.getStringExtra("scion.bench_seconds");
                if (secondsExtra == null) {
                    secondsExtra = intent.getStringExtra("SCION_BENCH_REPORT_SECONDS");
                }
                if (secondsExtra != null && !secondsExtra.isEmpty()) {
                    Os.setenv("SCION_BENCH_REPORT_SECONDS", secondsExtra, true);
                    try {
                        benchSeconds = Double.parseDouble(secondsExtra);
                    } catch (NumberFormatException ignored) {
                        benchSeconds = 10.0;
                    }
                }
            } catch (ErrnoException | RuntimeException ignored) {
                // DevTools defaults apply. The second is for an extra that this app has no class for: the activity is
                // exported, and any app could end it with one.
            }
        }
        loadAppNativeLibrary();

        rootView = new FrameLayout(this);
        setContentView(rootView);
        host = new ScionHost(this, rootView, "", "");
        host.restoreState(savedInstanceState);
        // Why the app was opened. A recreated activity still carries the intent of the first time,
        // but was already told.
        if (savedInstanceState == null) {
            ScionShared.receive(this, intent);
        }
        host.deliverLaunch(savedInstanceState == null ? ScionLaunch.of(this, intent) : ScionLaunch.REBUILT);
        if (bench != null && !bench.isEmpty() && host.nativeDevtoolsEnabled()) {
            ScionFrameProbe.start(this, "scion", bench, benchSeconds);
        }

        if (Build.VERSION.SDK_INT >= 34) {
            // Predictive back: gesture progress scales / rounds the visible predictive screen.
            backCallback =
                    new android.window.OnBackAnimationCallback() {
                        @Override
                        public void onBackStarted(android.window.BackEvent event) {
                            host.mounter().predictiveBackStarted(event.getTouchX(), event.getTouchY());
                        }

                        @Override
                        public void onBackProgressed(android.window.BackEvent event) {
                            host.mounter()
                                    .predictiveBackProgress(event.getProgress(), event.getTouchX(), event.getTouchY());
                        }

                        @Override
                        public void onBackCancelled() {
                            host.mounter().predictiveBackCancelled();
                        }

                        @Override
                        public void onBackInvoked() {
                            if (!host.backPressed()) {
                                finish();
                            }
                        }
                    };
            host.setOnBackStateChanged(this::syncBackCallback);
        } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            backCallback =
                    (OnBackInvokedCallback) () -> {
                        if (!host.backPressed()) {
                            finish();
                        }
                    };
            host.setOnBackStateChanged(this::syncBackCallback);
        }
    }

    private void syncBackCallback() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU || backCallback == null || host == null) {
            return;
        }
        boolean want = host.canHandleBack();
        if (want == backCallbackRegistered) {
            return;
        }
        OnBackInvokedCallback cb = (OnBackInvokedCallback) backCallback;
        if (want) {
            getOnBackInvokedDispatcher()
                    .registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, cb);
            backCallbackRegistered = true;
        } else {
            getOnBackInvokedDispatcher().unregisterOnBackInvokedCallback(cb);
            backCallbackRegistered = false;
        }
    }

    /** The host driving this activity's Scion UI. */
    public ScionHost host() {
        return host;
    }

    @Override
    protected void onResume() {
        super.onResume();
        host.resume();
    }

    @Override
    protected void onPause() {
        host.pause();
        super.onPause();
    }

    @Override
    protected void onStop() {
        host.stop();
        super.onStop();
    }

    /** The system keeps this while the app does not run, and drops it when the user closes the app. */
    @Override
    protected void onSaveInstanceState(Bundle out) {
        super.onSaveInstanceState(out);
        host.saveState(out);
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        if (host != null) {
            host.deliverNewIntent(intent);
        }
    }

    @Override
    public void onRequestPermissionsResult(int requestCode, String[] permissions, int[] grantResults) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults);
        if (host != null) {
            host.deliverPermissionResult(requestCode, permissions, grantResults);
        }
    }

    @Override
    @SuppressWarnings("deprecation")
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (host != null) {
            host.deliverActivityResult(requestCode, resultCode);
            host.handleActivityResultData(requestCode, resultCode, data);
        }
    }

    @Override
    protected void onDestroy() {
        ScionFrameProbe.stop();
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU
                && backCallbackRegistered
                && backCallback != null) {
            getOnBackInvokedDispatcher()
                    .unregisterOnBackInvokedCallback((OnBackInvokedCallback) backCallback);
            backCallbackRegistered = false;
        }
        if (host != null) {
            host.setOnBackStateChanged(null);
            host.destroy();
        }
        super.onDestroy();
    }

    @Override
    public void onLowMemory() {
        super.onLowMemory();
        host.lowMemory();
    }

    @Override
    public void onTrimMemory(int level) {
        super.onTrimMemory(level);
        host.trimMemory(level);
    }

    @Override
    public boolean dispatchTouchEvent(MotionEvent ev) {
        if (host != null && host.interceptTouch(ev)) {
            return true;
        }
        return super.dispatchTouchEvent(ev);
    }

    @Override
    @SuppressWarnings("deprecation")
    public void onBackPressed() {
        if (host != null && host.backPressed()) {
            return;
        }
        super.onBackPressed();
    }

    @Override
    public void onConfigurationChanged(Configuration newConfig) {
        super.onConfigurationChanged(newConfig);
        if (host != null) {
            host.configurationChanged(newConfig);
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
        ScionHost.loadNativeLibrary(this, libName);
    }
}
