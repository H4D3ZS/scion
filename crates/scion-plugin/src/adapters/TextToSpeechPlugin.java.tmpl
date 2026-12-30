// Android half of the `text-to-speech` plugin. `scion plugin add text-to-speech` writes it, and every Scion build of the app compiles it.
//
// `voice` is a voice's name, or a language such as `en-US` for its default voice. `rate` and `pitch` are multiples of
// the voice's own, so 1 is normal. `start` and `length` count UTF-16 units of the spoken text; Android 7 does not
// tell them.
//
// Do not change a line of the table here alone: the Rust half has the same one, from the plugin catalog.

package dev.scion.plugin.text_to_speech;

import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.speech.tts.TextToSpeech;
import android.speech.tts.UtteranceProgressListener;
import android.speech.tts.Voice;
import dev.scion.runner.ScionPlugin;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import java.util.Set;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

public final class TextToSpeechPlugin extends ScionPlugin {
    /** One text to speak. */
    private static final class Turn {
        final Call call;
        final JSONObject args;
        String id;

        Turn(Call call, JSONObject args) {
            this.call = call;
            this.args = args;
        }
    }

    private interface Use {
        void run(TextToSpeech engine) throws JSONException;
    }

    private TextToSpeech engine;
    /** Null while the engine starts. */
    private Boolean ready;
    private final List<Runnable> waiting = new ArrayList<>();
    /** What waits its turn. The engine can only be stopped as a whole, so it gets one text at a time. */
    private final ArrayDeque<Turn> turns = new ArrayDeque<>();
    private Turn now;
    private final Set<Call> watchers = java.util.Collections.newSetFromMap(new java.util.concurrent.ConcurrentHashMap<>());
    private int count;
    private final Handler main = new Handler(Looper.getMainLooper());

    public TextToSpeechPlugin() {
        super("text-to-speech");
        method("speak call text:text voice:text? rate:float? pitch:float? -> finished:bool", this::speak);
        method("stop call -> nothing", call -> with(call, engine -> {
            List<Turn> left = new ArrayList<>(turns);
            turns.clear();
            left.forEach(turn -> turn.call.pass("{\"finished\":false}"));
            engine.stop();
            call.pass();
        }));
        method("voices call language:text? -> voices:json[]", this::voices);
        method("watch_speech stream -> event:text start:int? length:int?", call -> {
            watchers.add(call);
            call.onStop(() -> {
                watchers.remove(call);
                call.pass();
            });
        });
    }

    /** Runs {@code use} on the main thread, as soon as the phone's speech engine has started. */
    private void with(Call call, Use use) {
        Runnable work = () -> {
            if (!ready) {
                call.blocked("no_engine", "this phone has no speech engine that starts");
                return;
            }
            try {
                use.run(engine);
            } catch (JSONException e) {
                call.fail("arguments", String.valueOf(e.getMessage()));
            }
        };
        if (ready != null) {
            work.run();
            return;
        }
        waiting.add(work);
        if (engine == null) {
            engine = new TextToSpeech(context(), status -> main.post(() -> {
                ready = status == TextToSpeech.SUCCESS;
                if (ready) {
                    engine.setOnUtteranceProgressListener(new Progress());
                }
                waiting.forEach(Runnable::run);
                waiting.clear();
            }));
        }
    }

    private void speak(Call call) throws JSONException {
        Turn turn = new Turn(call, new JSONObject(call.args));
        with(call, engine -> {
            turns.add(turn);
            call.onStop(() -> main.post(() -> {
                turns.remove(turn);
                if (now == turn) {
                    engine.stop();
                }
            }));
            next();
        });
    }

    /** On the main thread, as all that touches the turns. */
    private void next() throws JSONException {
        while (now == null && !turns.isEmpty()) {
            Turn turn = turns.remove();
            String wanted = turn.args.isNull("voice") ? null : turn.args.getString("voice");
            if (wanted != null && !choose(engine, wanted)) {
                turn.call.fail("no_voice", "this device has no voice " + wanted);
                continue;
            }
            engine.setSpeechRate((float) turn.args.optDouble("rate", 1));
            engine.setPitch((float) turn.args.optDouble("pitch", 1));
            turn.id = "scion-" + ++count;
            now = turn;
            if (engine.speak(turn.args.getString("text"), TextToSpeech.QUEUE_FLUSH, new Bundle(), turn.id) != TextToSpeech.SUCCESS) {
                end(turn.id, null);
            }
        }
    }

    private static boolean choose(TextToSpeech engine, String wanted) {
        Set<Voice> voices = engine.getVoices();
        for (Voice voice : voices == null ? java.util.Collections.<Voice>emptySet() : voices) {
            if (voice.getName().equals(wanted)) {
                return engine.setVoice(voice) == TextToSpeech.SUCCESS;
            }
        }
        return engine.setLanguage(Locale.forLanguageTag(wanted)) >= TextToSpeech.LANG_AVAILABLE;
    }

    private void voices(Call call) throws JSONException {
        JSONObject args = new JSONObject(call.args);
        String language = args.isNull("language") ? "" : args.getString("language").toLowerCase(Locale.ROOT);
        with(call, engine -> {
            JSONArray found = new JSONArray();
            Set<Voice> voices = engine.getVoices();
            for (Voice voice : voices == null ? java.util.Collections.<Voice>emptySet() : voices) {
                String tag = voice.getLocale().toLanguageTag();
                if (tag.toLowerCase(Locale.ROOT).startsWith(language)) {
                    found.put(new JSONObject().put("id", voice.getName()).put("name", voice.getName()).put("language", tag)
                            .put("is_enhanced", voice.getQuality() > Voice.QUALITY_NORMAL));
                }
            }
            call.pass(new JSONObject().put("voices", found).toString());
        });
    }

    /** {@code finished} is null when the engine failed. The engine says it on a thread of its own. */
    private void end(String id, Boolean finished) {
        main.post(() -> {
            if (now == null || !id.equals(now.id)) {
                return;
            }
            Call call = now.call;
            now = null;
            tell(finished == null ? "failed" : finished ? "finished" : "stopped", "null", "null");
            if (finished == null) {
                call.fail("engine", "the speech engine failed");
            } else {
                call.pass("{\"finished\":" + finished + "}");
            }
            try {
                next();
            } catch (JSONException e) {
                call.fail("arguments", String.valueOf(e.getMessage()));
            }
        });
    }

    private void tell(String event, String start, String length) {
        for (Call watcher : watchers) {
            watcher.event("{\"event\":\"" + event + "\",\"start\":" + start + ",\"length\":" + length + "}");
        }
    }

    private final class Progress extends UtteranceProgressListener {
        @Override
        public void onStart(String id) {
            tell("started", "null", "null");
        }

        @Override
        public void onDone(String id) {
            end(id, true);
        }

        @Override
        public void onStop(String id, boolean interrupted) {
            end(id, false);
        }

        @Override
        public void onError(String id) {
            end(id, null);
        }

        @Override
        public void onRangeStart(String id, int start, int end, int frame) {
            tell("word", String.valueOf(start), String.valueOf(end - start));
        }
    }
}
