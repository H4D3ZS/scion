package dev.scion.runner;

import android.app.Activity;
import android.app.Fragment;
import android.content.Context;
import android.content.ContextWrapper;
import android.content.SharedPreferences;
import android.content.pm.PackageManager;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.util.Log;
import android.view.View;
import java.lang.ref.WeakReference;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/**
 * Where Rust finds the Android halves of the plugins ({@code scion_android::plugins}). An adapter is a class
 * by its name, so an app without one has nothing of it, and nobody registers anything.
 */
final class ScionPlugins {
    /** Takes what a call says. {@link #NATIVE} is Rust; a JVM test has its own. */
    interface Sink {
        /** Returns whether the call is still open. */
        boolean message(long id, String json);
    }

    static final Sink NATIVE = ScionPlugins::nativeOnPluginMessage;

    static volatile Sink sink = NATIVE;

    private static final Map<String, ScionPlugin> ADAPTERS = new HashMap<>();
    private static final Map<Long, ScionPlugin.Call> CALLS = new ConcurrentHashMap<>();
    private static final ExecutorService POOL = Executors.newCachedThreadPool(work -> {
        Thread thread = new Thread(work, "scion-plugin");
        // What a plugin throws ends its call, and not the app.
        thread.setUncaughtExceptionHandler((of, e) -> Log.e("Scion", "a plugin", e));
        thread.setDaemon(true);
        return thread;
    });

    private static volatile Context context;
    private static volatile WeakReference<Activity> activity = new WeakReference<>(null);

    private ScionPlugins() {}

    /** Takes the {@code ScionHost} of the activity that is up now, or the activity itself. */
    static void attach(Context host) {
        context = host.getApplicationContext();
        Context at = host;
        while (!(at instanceof Activity) && at instanceof ContextWrapper) {
            at = ((ContextWrapper) at).getBaseContext();
        }
        activity = new WeakReference<>(at instanceof Activity ? (Activity) at : null);
    }

    static Context context() {
        return context;
    }

    static Activity activity() {
        return activity.get();
    }

    /** What the adapter of {@code slug} says about itself, or {@code null} without one in this app. */
    static String describe(String slug) throws Exception {
        ScionPlugin adapter = adapter(slug);
        return adapter == null ? null : adapter.describe();
    }

    /** {@code device-power} is {@code dev.scion.plugin.device_power.DevicePowerPlugin}. */
    static String className(String slug) {
        StringBuilder name = new StringBuilder();
        for (String word : slug.split("-")) {
            if (!word.isEmpty()) {
                name.append(Character.toUpperCase(word.charAt(0))).append(word, 1, word.length());
            }
        }
        return "dev.scion.plugin." + slug.replace('-', '_') + "." + name + "Plugin";
    }

    private static synchronized ScionPlugin adapter(String slug) throws Exception {
        ScionPlugin adapter = ADAPTERS.get(slug);
        if (adapter == null) {
            Class<?> found;
            try {
                found = Class.forName(className(slug));
            } catch (ClassNotFoundException absent) {
                return null;
            }
            // Anything else it throws is an adapter that is here and does not work, which Rust is told.
            adapter = (ScionPlugin) found.getDeclaredConstructor().newInstance();
            ADAPTERS.put(slug, adapter);
        }
        return adapter;
    }

    /** Hands a call to the adapter and returns. Every way out of here ends the call. */
    static void invoke(long id, String slug, String method, String args, boolean main) throws Exception {
        ScionPlugin adapter = adapter(slug);
        if (adapter == null) {
            throw new IllegalStateException(className(slug) + " is not in this app");
        }
        ScionPlugin.Call call = new ScionPlugin.Call(id, args, sink);
        CALLS.put(id, call);
        Runnable work = () -> {
            if (!call.begin()) {
                return;
            }
            switch (method) {
                case "permission.status":
                    status(adapter.permissionsOf(argument(args)), call);
                    break;
                case "permission.request":
                    request(adapter.permissionsOf(argument(args)), call);
                    break;
                default:
                    adapter.run(method, call);
            }
        };
        if (main) {
            new Handler(Looper.getMainLooper()).post(work);
        } else {
            POOL.execute(work);
        }
    }

    static void cancel(long id) {
        ScionPlugin.Call call = CALLS.get(id);
        if (call != null) {
            call.cancel();
        }
    }

    static void ended(long id) {
        CALLS.remove(id);
    }

    static void hear(String slug, String hook, String payload) throws Exception {
        ScionPlugin adapter = adapter(slug);
        if (adapter != null) {
            adapter.hear(hook, payload);
        }
    }

    static View makeView(Context context, String slug, String view, String params) throws Exception {
        ScionPlugin adapter = adapter(slug);
        ScionPlugin.ViewMaker maker = adapter == null ? null : adapter.viewMaker(view);
        if (maker == null) {
            return null;
        }
        try {
            return maker.make(context, params);
        } catch (Throwable error) {
            // The rest of the frame is still to be mounted.
            Log.e("Scion", slug + " makes " + view, error);
            return new Failed(context);
        }
    }

    static void updateView(View mounted, String slug, String view, String params) throws Exception {
        if (mounted instanceof Failed) {
            return;
        }
        try {
            adapter(slug).viewMaker(view).update(mounted, params);
        } catch (Throwable error) {
            Log.e("Scion", slug + " updates " + view, error);
        }
    }

    static void removeView(View mounted, String slug, String view) throws Exception {
        if (mounted instanceof Failed) {
            return;
        }
        try {
            adapter(slug).viewMaker(view).remove(mounted);
        } catch (Throwable error) {
            Log.e("Scion", slug + " removes " + view, error);
        }
    }

    /** Where an adapter could not make its view. */
    static final class Failed extends View {
        Failed(Context context) {
            super(context);
        }
    }

    // Permissions, the same way for every plugin.

    /** The name in {@code {"permission":"camera"}}. Rust writes it, from the catalog's snake_case names. */
    static String argument(String args) {
        String[] parts = args.split("\"");
        return parts.length > 3 ? parts[3] : "";
    }

    private static void status(String[] permissions, ScionPlugin.Call call) {
        if (isAskable(permissions, call)) {
            call.pass("{\"status\":\"" + statusOf(known(permissions)) + "\"}");
        }
    }

    private static void request(String[] permissions, ScionPlugin.Call call) {
        if (!isAskable(permissions, call)) {
            return;
        }
        Activity current = activity();
        if (statusOf(known(permissions)).equals("granted")) {
            call.pass();
        } else if (current == null || current.isFinishing()) {
            call.blocked("no_activity", "there is no activity to ask on");
        } else {
            Asking.ask(current, known(permissions), call);
        }
    }

    /**
     * Android refuses a permission that the manifest lacks without a word, and reports it as denied: the
     * user would be blamed for a mistake of the app.
     */
    private static boolean isAskable(String[] permissions, ScionPlugin.Call call) {
        if (permissions == null) {
            call.unsupported("permission_missing", "the adapter has no such permission");
            return false;
        }
        String[] known = known(permissions);
        if (known.length == 0) {
            call.unsupported("os_version", "this Android version has no such permission");
            return false;
        }
        try {
            PackageManager manager = context.getPackageManager();
            String[] declared = manager.getPackageInfo(context.getPackageName(), PackageManager.GET_PERMISSIONS)
                    .requestedPermissions;
            List<String> inManifest = declared == null ? new ArrayList<>() : Arrays.asList(declared);
            for (String permission : known) {
                if (!inManifest.contains(permission)) {
                    call.blocked("not_declared", permission + " is not in the manifest");
                    return false;
                }
            }
        } catch (PackageManager.NameNotFoundException impossible) {
            call.inconclusive("package", impossible.toString());
            return false;
        }
        return true;
    }

    /** Those of {@code permissions} that this Android version has. */
    private static String[] known(String[] permissions) {
        List<String> known = new ArrayList<>();
        for (String permission : permissions) {
            try {
                context.getPackageManager().getPermissionInfo(permission, 0);
                known.add(permission);
            } catch (PackageManager.NameNotFoundException newer) {
                // Left out.
            }
        }
        return known.toArray(new String[0]);
    }

    private static String statusOf(String[] permissions) {
        int granted = 0;
        boolean answered = false;
        for (String permission : permissions) {
            if (context.checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED) {
                granted++;
            }
            answered |= answers().getBoolean(permission, false);
        }
        if (granted == permissions.length) {
            return "granted";
        }
        if (granted > 0) {
            return "limited";
        }
        return answered ? "denied" : "not_asked";
    }

    /** The store that {@code ScionHost} keeps for {@code sdk::*}, so that both give the same answer. */
    private static SharedPreferences answers() {
        return context.getSharedPreferences("scion_permissions", Context.MODE_PRIVATE);
    }

    /**
     * Asks, and hears the answer without the activity passing it on. Public with a constructor that takes
     * nothing, because Android makes it again after a rotation; the call is gone then, and it leaves.
     */
    public static final class Asking extends Fragment {
        private static final int CODE = 9720;
        private String[] permissions;
        private ScionPlugin.Call call;

        static void ask(Activity activity, String[] permissions, ScionPlugin.Call call) {
            Asking asking = new Asking();
            asking.permissions = permissions;
            asking.call = call;
            activity.getFragmentManager().beginTransaction().add(asking, null).commitAllowingStateLoss();
        }

        @Override
        public void onCreate(Bundle saved) {
            super.onCreate(saved);
            if (call == null) {
                leave();
                return;
            }
            requestPermissions(permissions, CODE);
        }

        @Override
        public void onRequestPermissionsResult(int code, String[] answered, int[] results) {
            // Empty when the question went away without an answer.
            for (String permission : answered) {
                answers().edit().putBoolean(permission, true).apply();
            }
            finish();
            leave();
        }

        @Override
        public void onDestroy() {
            super.onDestroy();
            finish();
        }

        /** Rust reads the status after this, so it carries none. */
        private void finish() {
            if (call != null) {
                call.pass();
                call = null;
            }
        }

        private void leave() {
            getFragmentManager().beginTransaction().remove(this).commitAllowingStateLoss();
        }
    }

    private static native boolean nativeOnPluginMessage(long id, String json);
}
