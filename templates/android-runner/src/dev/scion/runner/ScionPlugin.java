package dev.scion.runner;

import android.app.Activity;
import android.content.Context;
import android.util.Log;
import android.view.View;
import java.util.LinkedHashMap;
import java.util.Map;

/**
 * The Android half of a plugin. Its constructor fills the tables below, and those tables are both what
 * Scion is told the plugin can do and what runs when Rust calls: a method cannot be promised and not be
 * there.
 *
 * <p>The class is {@code dev.scion.plugin.<slug>.<Slug>Plugin} with a constructor that takes nothing.
 * There is one instance per process, so it outlives an activity: ask {@link #activity()} each time.
 */
public abstract class ScionPlugin {
    /** Work for one call. It may return first and end the call later, from any thread. */
    public interface Work {
        void run(Call call) throws Exception;
    }

    /** Hears what the app is doing. {@code payload} is a JSON object. */
    public interface Hook {
        void run(String payload) throws Exception;
    }

    /** Makes and updates one kind of view, on the UI thread. {@code params} is what the node was given. */
    public abstract static class ViewMaker {
        public abstract View make(Context context, String params);

        public void update(View view, String params) {}

        public void remove(View view) {}
    }

    /** One call from Rust. The first end counts, and later ones are dropped. Values are JSON text. */
    public static final class Call {
        /** A JSON object with the arguments. */
        public final String args;
        private final long id;
        private final ScionPlugins.Sink sink;
        private boolean open = true;
        private boolean begun;
        private boolean stopped;
        private Runnable stop;

        Call(long id, String args, ScionPlugins.Sink sink) {
            this.id = id;
            this.args = args;
            this.sink = sink;
        }

        public void pass() {
            pass("null");
        }

        public void pass(String json) {
            end("{\"passed\":" + json + "}");
        }

        /** It ran, and the answer was no. */
        public void fail(String code, String message) {
            end("failed", code, message);
        }

        /** This device or system cannot do it. */
        public void unsupported(String code, String message) {
            end("unsupported", code, message);
        }

        /** It was never started, or the user declined. */
        public void notExecuted(String code, String message) {
            end("not_executed", code, message);
        }

        /** Something is missing first: a permission, a Play service, an account. */
        public void blocked(String code, String message) {
            end("blocked", code, message);
        }

        /** It was sent, and nobody knows how it ended. */
        public void inconclusive(String code, String message) {
            end("inconclusive", code, message);
        }

        /** One event of a stream. Nothing is sent after the end. */
        public void event(String json) {
            synchronized (this) {
                if (!open) {
                    return;
                }
            }
            sink.message(id, "{\"event\":" + json + "}");
        }

        /**
         * Runs when the app no longer waits: stop the work, and say how it ended if you know. If the call is
         * over already it runs at once: a screen can be gone before its call reached the main thread, and what
         * the adapter started for it would have nobody left to stop it.
         */
        public void onStop(Runnable stop) {
            synchronized (this) {
                if (open) {
                    this.stop = stop;
                    return;
                }
            }
            stop.run();
        }

        /** Whether the work may start. The app can go while a call waits for its thread. */
        synchronized boolean begin() {
            begun = !stopped;
            return begun;
        }

        void cancel() {
            Runnable stop;
            boolean ran;
            synchronized (this) {
                stopped = true;
                ran = begun;
                stop = this.stop;
                this.stop = null;
            }
            if (!ran) {
                notExecuted("stopped", "stopped before it began");
                return;
            }
            try {
                if (stop != null) {
                    stop.run();
                }
            } catch (Throwable error) {
                Log.e("Scion", "the stop of a call", error);
            } finally {
                // Rust waits for this one.
                inconclusive("stopped", "stopped while it ran");
            }
        }

        private void end(String outcome, String code, String message) {
            end("{" + quote(outcome) + ":{\"code\":" + quote(code) + ",\"message\":" + quote(message) + "}}");
        }

        private void end(String message) {
            synchronized (this) {
                if (!open) {
                    return;
                }
                open = false;
                stop = null;
            }
            ScionPlugins.ended(id);
            sink.message(id, message);
        }
    }

    final String slug;
    /** By name, with the whole line beside the work. */
    private final Map<String, String> lines = new LinkedHashMap<>();
    private final Map<String, Work> methods = new LinkedHashMap<>();
    private final Map<String, String[]> permissions = new LinkedHashMap<>();
    private final Map<String, Hook> hooks = new LinkedHashMap<>();
    private final Map<String, ViewMaker> views = new LinkedHashMap<>();
    private final Map<String, String> missing = new LinkedHashMap<>();

    protected ScionPlugin(String slug) {
        this.slug = slug;
    }

    /** The method of {@code line}, which is the line the Rust half has. */
    protected final void method(String line, Work work) {
        lines.put(name(line), line);
        methods.put(name(line), work);
    }

    /** A method that this adapter or this Android version does not have, and why. */
    protected final void missing(String line, String why) {
        missing.put("method " + name(line), why);
    }

    /** A permission, by the Android permissions behind it. The runner reports and asks for it. */
    protected final void permission(String name, String... androidPermissions) {
        permissions.put(name, androidPermissions);
    }

    protected final void hook(String name, Hook hook) {
        hooks.put(name, hook);
    }

    protected final void missingHook(String name, String why) {
        missing.put("hook " + name, why);
    }

    protected final void view(String name, ViewMaker maker) {
        views.put(name, maker);
    }

    protected final void missingView(String name, String why) {
        missing.put("view " + name, why);
    }

    /** The application, for what outlives a screen. */
    protected final Context context() {
        return ScionPlugins.context();
    }

    /** The activity on screen, or {@code null} without one. Do not keep it. */
    protected final Activity activity() {
        return ScionPlugins.activity();
    }

    String describe() {
        StringBuilder text = new StringBuilder("{\"contract\":1,\"plugin\":").append(quote(slug));
        list(text, "methods", lines.values());
        list(text, "permissions", permissions.keySet());
        list(text, "hooks", hooks.keySet());
        list(text, "views", views.keySet());
        text.append(",\"missing\":{");
        String comma = "";
        for (Map.Entry<String, String> gap : missing.entrySet()) {
            text.append(comma).append(quote(gap.getKey())).append(':').append(quote(gap.getValue()));
            comma = ",";
        }
        return text.append("}}").toString();
    }

    void run(String method, Call call) {
        Work work = methods.get(method);
        if (work == null) {
            String why = missing.get("method " + method);
            call.unsupported(why == null ? "method_missing" : "not_implemented",
                    why == null ? "the adapter has no " + method : why);
            return;
        }
        try {
            work.run(call);
        } catch (Throwable error) {
            // It got this far, so it ran. What it did before is not known.
            Log.e("Scion", slug + "." + method, error);
            call.inconclusive("exception", error.toString());
        }
    }

    String[] permissionsOf(String name) {
        return permissions.get(name);
    }

    void hear(String hook, String payload) {
        Hook work = hooks.get(hook);
        if (work == null) {
            return;
        }
        try {
            work.run(payload);
        } catch (Throwable error) {
            Log.e("Scion", slug + " on " + hook, error);
        }
    }

    ViewMaker viewMaker(String name) {
        return views.get(name);
    }

    private static String name(String line) {
        int end = line.indexOf(' ');
        return end < 0 ? line : line.substring(0, end);
    }

    private static void list(StringBuilder text, String key, Iterable<String> items) {
        text.append(',').append(quote(key)).append(":[");
        String comma = "";
        for (String item : items) {
            text.append(comma).append(quote(item));
            comma = ",";
        }
        text.append(']');
    }

    /** {@code text} as JSON. For an adapter that has a string to pass and no JSON library. */
    public static String quote(String text) {
        if (text == null) {
            return "null";
        }
        StringBuilder out = new StringBuilder("\"");
        for (int i = 0; i < text.length(); i++) {
            char c = text.charAt(i);
            if (c == '"' || c == '\\') {
                out.append('\\').append(c);
            } else if (c < 0x20 || Character.isSurrogate(c)) {
                // Half a pair is no text, and JNI writes a whole one in a way of its own.
                out.append(String.format("\\u%04x", (int) c));
            } else {
                out.append(c);
            }
        }
        return out.append('"').toString();
    }
}
