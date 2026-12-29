package dev.scion.runner;

/** What the bottom of the window is covered by before Android 11, which gives one number for all of it. */
final class ScionInsets {
    private ScionInsets() {}

    /**
     * The navigation bar and the keyboard, in pixels from the bottom edge, out of the system window
     * inset and the stable one. The first grows to the keyboard's height while it is open, in a
     * window that asks for {@code adjustResize}; the second is the bar alone and never changes.
     */
    static int[] bottom(int system, int stable) {
        return system > stable ? new int[] {stable, system} : new int[] {system, 0};
    }
}
