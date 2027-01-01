package dev.scion.runner;

import android.media.MediaPlayer;
import java.io.IOException;
import java.util.ArrayList;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;

/**
 * What {@code sdk::audio} plays. The players are the process's and not an activity's, so that a sound which goes on after
 * its activity can still be stopped by the next one. Each host ends those that it started, unless the app plays in the
 * background. {@code runner_jvm_tests.rs} runs this on a desktop JVM.
 */
final class ScionSounds {
    /** By Rust's number for it, which is another one for each sound of the process. */
    private static final ConcurrentHashMap<Integer, MediaPlayer> PLAYING = new ConcurrentHashMap<>();

    private final Set<Integer> started = ConcurrentHashMap.newKeySet();

    boolean play(int id, String path, boolean looping, float volume) {
        MediaPlayer player = new MediaPlayer();
        try {
            player.setDataSource(path);
            player.setLooping(looping);
            player.setVolume(volume, volume);
            player.prepare();
            // Not through the host, which the sound may outlive.
            Set<Integer> mine = started;
            player.setOnCompletionListener(ended -> {
                if (!ended.isLooping()) {
                    mine.remove(id);
                    end(id);
                }
            });
            // Known before it starts: a short one may be over at once.
            PLAYING.put(id, player);
            started.add(id);
            player.start();
            return true;
        } catch (IOException | IllegalStateException | IllegalArgumentException e) {
            started.remove(id);
            PLAYING.remove(id);
            player.release();
            return false;
        }
    }

    void pause(int id) {
        MediaPlayer player = PLAYING.get(id);
        if (player != null) {
            try {
                player.pause();
            } catch (IllegalStateException ignored) {
                // It is over.
            }
        }
    }

    void resume(int id) {
        MediaPlayer player = PLAYING.get(id);
        if (player != null) {
            try {
                player.start();
            } catch (IllegalStateException ignored) {
                // It is over.
            }
        }
    }

    void setVolume(int id, float volume) {
        MediaPlayer player = PLAYING.get(id);
        if (player != null) {
            try {
                player.setVolume(volume, volume);
            } catch (IllegalStateException ignored) {
                // It is over.
            }
        }
    }

    void stop(int id) {
        started.remove(id);
        end(id);
    }

    /** The host is going away. */
    void release(boolean playsInBackground) {
        if (!playsInBackground) {
            for (Integer id : new ArrayList<>(started)) {
                stop(id);
            }
        }
    }

    private static void end(int id) {
        MediaPlayer player = PLAYING.remove(id);
        if (player != null) {
            try {
                player.stop();
            } catch (IllegalStateException ignored) {
                // It is over.
            }
            player.release();
        }
    }
}
