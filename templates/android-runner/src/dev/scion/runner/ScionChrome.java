package dev.scion.runner;

/**
 * What the semantic tags Rust sends ({@code HOST_TAGS} in scion-android) mean on Android, as plain
 * arithmetic: nothing here touches an Android class, so {@code chrome_jvm_tests.rs} runs it on a
 * desktop JVM.
 */
final class ScionChrome {
    /** Also {@code :clear}, {@code :thin} and {@code :thick}. */
    static final String GLASS = "scion:glass";
    /** A horizontal scroller that comes to rest on whole slides. */
    static final String PAGED = "scion:paged";
    /** A container that shows nothing outside its frame, and uncovers what it grows by. */
    static final String CLIP = "scion:clip";
    /** A scroller, or a container of some, that returns to the start each time Rust sends its visibility. */
    static final String SCROLL_RESET = "scion:scroll-reset";

    /** A text field that searches: the platform's own stands in its place. */
    static final String SEARCH = "scion:native:search";

    /** M3's baseline surface container, for a glass node with no colour of its own below API 31. */
    static final int NEUTRAL_LIGHT = 0xFFF3EDF7;
    static final int NEUTRAL_DARK = 0xFF211F26;

    /** How much lighter a dark surface gets for being raised: its shadow would not show. */
    private static final float DARK_LIFT = 0.06f;

    private ScionChrome() {}

    /**
     * How opaque a glass surface is, or 0 for a tag that is not glass. Android cannot blur what lies
     * behind one view, so these are far more opaque than a blurred material: whatever scrolls under
     * the surface stays sharp, and labels have to be read over it.
     */
    static int glassAlpha(String tag) {
        if (tag == null || !tag.startsWith(GLASS)) {
            return 0;
        }
        switch (tag.substring(GLASS.length())) {
            case "":
                return 0xE6;
            case ":clear":
                return 0xAD;
            case ":thin":
                return 0xD1;
            case ":thick":
                return 0xF2;
            default:
                return 0;
        }
    }

    /**
     * The fill of a glass surface. {@code authored} is the node's own background, which keeps its hue
     * and any transparency its author chose; {@code neutral} stands in when it has none. With {@code
     * solid} nothing shows through.
     */
    static int glassFill(String tag, int authored, int neutral, boolean solid) {
        int base = authored >>> 24 == 0 ? neutral : authored;
        int alpha = solid ? 0xFF : Math.min(base >>> 24, glassAlpha(tag));
        if (isDark(base)) {
            base = lighten(base, DARK_LIFT);
        }
        return alpha << 24 | (base & 0xFFFFFF);
    }

    static boolean isDark(int argb) {
        return 299 * (argb >> 16 & 0xFF) + 587 * (argb >> 8 & 0xFF) + 114 * (argb & 0xFF) < 128_000;
    }

    private static int lighten(int argb, float share) {
        int out = 0;
        for (int shift = 0; shift <= 16; shift += 8) {
            int part = argb >> shift & 0xFF;
            out |= Math.round(part + (255 - part) * share) << shift;
        }
        return out;
    }

    /**
     * Where a paged scroller comes to rest: at the slide after {@code from} for a {@code direction}
     * above 0, at the one before it below 0, else at the nearest.
     *
     * <p>A page is one {@code width} on from the last, moved to the slide that starts closest to
     * there: slides stand a gap apart, and whole widths would fall one more gap behind at every page.
     *
     * @param slides where the slides start, in order; the first one's margin is kept on every page
     * @param end the furthest offset the content allows
     */
    static int restingOffset(int from, int direction, int width, int end, int[] slides) {
        if (width <= 0 || end <= 0) {
            return 0;
        }
        int nearest = 0;
        int before = 0;
        int stop = 0;
        while (true) {
            if (direction > 0 && stop > from) {
                return stop;
            }
            if (stop < from) {
                before = stop;
            }
            if (Math.abs(stop - from) < Math.abs(nearest - from)) {
                nearest = stop;
            }
            if (stop >= end) {
                return direction > 0 ? end : direction < 0 ? before : nearest;
            }
            stop = Math.min(end, nextPage(stop, width, slides));
        }
    }

    private static int nextPage(int stop, int width, int[] slides) {
        int page = stop + width;
        int best = page;
        int off = width / 2;
        for (int slide : slides) {
            int start = slide - slides[0];
            if (start > stop && Math.abs(start - page) < off) {
                off = Math.abs(start - page);
                best = start;
            }
        }
        return best;
    }
}
