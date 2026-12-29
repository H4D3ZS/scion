package dev.scion.runner;

import android.content.Context;
import android.graphics.Paint;
import android.graphics.Typeface;
import android.os.Build;
import android.text.Layout;
import android.text.SpannableStringBuilder;
import android.text.Spanned;
import android.text.StaticLayout;
import android.text.TextPaint;
import android.text.TextUtils;
import android.text.style.ClickableSpan;
import android.text.style.ForegroundColorSpan;
import android.text.style.LineHeightSpan;
import android.text.style.MetricAffectingSpan;
import android.text.style.RelativeSizeSpan;
import android.text.style.StrikethroughSpan;
import android.text.style.UnderlineSpan;
import android.util.Log;
import android.view.View;
import android.widget.TextView;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.util.Arrays;
import java.util.HashMap;

/**
 * Typefaces, text traits and rich spans, shared by the measurer and the mounter so that a text is
 * drawn with exactly what it was measured with. Main thread only.
 */
final class ScionText {
    private static final String TAG = "ScionText";
    private static final String TRAITS_PREFIX = "scion:";
    /** Starts every encoded rich span ({@code scion_layout::rich}). */
    private static final char SPAN_START = '\u0001';
    private static final char SPAN_TEXT = '\u0002';
    private static final int MAX_CACHED = 256;

    /** How a text is set, decoded from the family string as {@code scion_layout::TextTraits} does. */
    static final class Traits {
        /** Typeface name; null is the system font. */
        String family;
        boolean tabular;
        boolean secure;
        boolean multiline;
        /** Largest font scale; 0 is no limit. */
        float maxFontScale;
        /** Line height as a multiple of the font size; 0 is the font's own. */
        float lineHeight;
        /** Space between letters, in ems. */
        float letterSpacing;
        /** Horizontal gravity. */
        int align = android.view.Gravity.START;
        /** 0 is no limit. */
        int maxLines;

        float fontScale(float scale) {
            return maxFontScale >= 1f ? Math.min(scale, maxFontScale) : scale;
        }

        String features() {
            return tabular ? "tnum" : null;
        }

        int lineHeightPx(float sizePx) {
            return lineHeight > 0f ? Math.max(1, Math.round(sizePx * lineHeight)) : 0;
        }

        private void apply(String item) {
            switch (item) {
                case "tnum":
                    tabular = true;
                    return;
                case "secure":
                    secure = true;
                    return;
                case "multiline":
                    multiline = true;
                    return;
                default:
                    break;
            }
            int equals = item.indexOf('=');
            if (equals < 0) {
                return;
            }
            String value = item.substring(equals + 1);
            switch (item.substring(0, equals)) {
                case "font":
                    family = familyOrNull(value);
                    break;
                case "cap": {
                    float cap = number(value);
                    maxFontScale = cap >= 1f ? cap : maxFontScale;
                    break;
                }
                case "lh": {
                    float multiple = number(value);
                    lineHeight = multiple > 0f ? Math.max(0.5f, Math.min(5f, multiple)) : 0f;
                    break;
                }
                case "ls":
                    letterSpacing = Math.max(-0.5f, Math.min(2f, number(value)));
                    break;
                case "align":
                    align = value.equals("center")
                            ? android.view.Gravity.CENTER_HORIZONTAL
                            : value.equals("end") ? android.view.Gravity.END : android.view.Gravity.START;
                    break;
                case "lines": {
                    float lines = number(value);
                    maxLines = lines >= 1f && lines <= 65535f ? (int) lines : 0;
                    break;
                }
                default:
                    break;
            }
        }
    }

    /** Receives the target of a tapped link. */
    interface LinkListener {
        void onLink(String url);
    }

    private final Context context;
    /** Registered faces per family, by weight: 400, 500, 600, 700. */
    private final HashMap<String, Typeface[]> registered = new HashMap<>();
    private final HashMap<String, Integer> registeredHashes = new HashMap<>();
    private final HashMap<String, Typeface> typefaces = new HashMap<>();
    private final HashMap<String, Traits> traits = new HashMap<>();
    private final TextPaint measurePaint;

    ScionText(Context context) {
        this.context = context;
        // The theme's own text settings, so that measuring starts from what a TextView draws with.
        measurePaint = new TextPaint(new TextView(context).getPaint());
        measurePaint.setFlags(measurePaint.getFlags() | Paint.ANTI_ALIAS_FLAG);
    }

    /** Makes {@code view} break lines the way {@link #measure} does. */
    static void prepare(TextView view) {
        view.setIncludeFontPadding(false);
        view.setBreakStrategy(Layout.BREAK_STRATEGY_SIMPLE);
        view.setHyphenationFrequency(Layout.HYPHENATION_FREQUENCY_NONE);
        if (Build.VERSION.SDK_INT >= 28) {
            view.setFallbackLineSpacing(true);
        }
        if (Build.VERSION.SDK_INT >= 35) {
            view.setUseBoundsForWidth(false);
        }
    }

    Traits traits(String family) {
        String key = family == null ? "" : family;
        Traits known = traits.get(key);
        if (known != null) {
            return known;
        }
        Traits parsed = new Traits();
        if (key.startsWith(TRAITS_PREFIX)) {
            for (String item : key.substring(TRAITS_PREFIX.length()).split(",")) {
                parsed.apply(item.trim());
            }
        } else {
            parsed.family = familyOrNull(key);
        }
        if (traits.size() >= MAX_CACHED) {
            traits.clear();
        }
        traits.put(key, parsed);
        return parsed;
    }

    private static String familyOrNull(String name) {
        return name.isEmpty() || name.equals("system") ? null : name;
    }

    private static float number(String value) {
        try {
            float parsed = Float.parseFloat(value);
            return Float.isNaN(parsed) || Float.isInfinite(parsed) ? 0f : parsed;
        } catch (NumberFormatException e) {
            return 0f;
        }
    }

    /**
     * The face of {@code family} nearest to {@code weight}: a registered font, {@code rounded},
     * {@code serif}, {@code monospace}, or a family installed on the device. Android has no rounded
     * system face, so that one, like an unknown name, is the system font.
     */
    Typeface typeface(String family, int weight) {
        String key = family + "/" + weight;
        Typeface known = typefaces.get(key);
        if (known == null) {
            Typeface[] faces = family == null ? null : registered.get(family);
            known = faces != null ? nearest(faces, weight) : weighted(systemFamily(family), weight);
            if (typefaces.size() >= MAX_CACHED) {
                typefaces.clear();
            }
            typefaces.put(key, known);
        }
        return known;
    }

    private static Typeface systemFamily(String family) {
        if (family == null || family.equals("rounded")) {
            return Typeface.DEFAULT;
        }
        switch (family) {
            case "serif":
                return Typeface.SERIF;
            case "monospace":
                return Typeface.MONOSPACE;
            default:
                return Typeface.create(family, Typeface.NORMAL);
        }
    }

    private static Typeface weighted(Typeface face, int weight) {
        if (Build.VERSION.SDK_INT >= 28) {
            return Typeface.create(face, Math.max(1, Math.min(1000, weight)), false);
        }
        return weight >= 600 ? Typeface.create(face, Typeface.BOLD) : face;
    }

    private static int bucket(int weight) {
        return weight >= 700 ? 3 : weight >= 600 ? 2 : weight >= 500 ? 1 : 0;
    }

    private static Typeface nearest(Typeface[] faces, int weight) {
        int wanted = bucket(weight);
        for (int distance = 0; distance < faces.length; distance++) {
            // Between two equally near faces, the heavier one.
            if (wanted + distance < faces.length && faces[wanted + distance] != null) {
                return faces[wanted + distance];
            }
            if (wanted - distance >= 0 && faces[wanted - distance] != null) {
                return faces[wanted - distance];
            }
        }
        return Typeface.DEFAULT;
    }

    /** Returns whether the family changed: the same bytes sent again are not loaded again. */
    boolean register(String family, int weight, byte[] bytes) {
        int bucket = bucket(weight);
        String key = family + "/" + bucket;
        int hash = Arrays.hashCode(bytes);
        Integer previous = registeredHashes.get(key);
        if (previous != null && previous == hash) {
            return false;
        }
        File file = null;
        try {
            file = File.createTempFile("scion-font", ".ttf", context.getCacheDir());
            try (FileOutputStream out = new FileOutputStream(file)) {
                out.write(bytes);
            }
            Typeface face = Typeface.createFromFile(file);
            Typeface[] faces = registered.get(family);
            if (faces == null) {
                faces = new Typeface[4];
                registered.put(family, faces);
            }
            faces[bucket] = face;
            registeredHashes.put(key, hash);
            typefaces.clear();
            return true;
        } catch (IOException | RuntimeException e) {
            Log.w(TAG, "cannot load font " + family, e);
            return false;
        } finally {
            if (file != null) {
                file.delete();
            }
        }
    }

    static boolean isRich(String text) {
        return !text.isEmpty() && text.charAt(0) == SPAN_START;
    }

    /**
     * What a TextView shows for {@code text}, plain or rich, with lines {@code lineHeightPx} apart
     * (0 for the font's own). Links are tappable when {@code links} is given.
     */
    CharSequence content(String text, Traits set, int lineHeightPx, LinkListener links) {
        boolean rich = isRich(text);
        if (!rich && lineHeightPx == 0) {
            return text;
        }
        SpannableStringBuilder out = new SpannableStringBuilder();
        if (rich) {
            appendSpans(out, text, set, links);
        } else {
            out.append(text);
        }
        if (lineHeightPx > 0) {
            out.setSpan(new FixedLineHeight(lineHeightPx), 0, out.length(), Spanned.SPAN_INCLUSIVE_INCLUSIVE);
        }
        return out;
    }

    /**
     * Decodes "\u0001attrs\u0002text" per span: w(weight) c(RRGGBBAA) s(scale) x(strike)
     * u(underline) t(tabular) l(link, rest of attrs).
     */
    private void appendSpans(SpannableStringBuilder out, String encoded, Traits set, LinkListener links) {
        for (String chunk : encoded.split(String.valueOf(SPAN_START))) {
            int sep = chunk.indexOf(SPAN_TEXT);
            String rest = sep >= 0 ? chunk.substring(0, sep) : "";
            int start = out.length();
            out.append(sep >= 0 ? chunk.substring(sep + 1) : chunk);
            int end = out.length();
            if (end == start) {
                continue;
            }
            while (!rest.isEmpty()) {
                if (rest.charAt(0) == 'l') {
                    if (links != null) {
                        style(out, new Link(rest.substring(1), links), start, end);
                    }
                    break;
                }
                int semi = rest.indexOf(';');
                String item = semi >= 0 ? rest.substring(0, semi) : rest;
                rest = semi >= 0 ? rest.substring(semi + 1) : "";
                if (item.isEmpty()) {
                    continue;
                }
                try {
                    Object span = span(item.charAt(0), item.substring(1), set);
                    if (span != null) {
                        style(out, span, start, end);
                    }
                } catch (NumberFormatException ignored) {
                    // Malformed attribute: render the span without it.
                }
            }
        }
    }

    private Object span(char key, String value, Traits set) {
        switch (key) {
            case 'w':
                return new Face(typeface(set.family, Integer.parseInt(value)));
            case 'c': {
                int rgba = (int) Long.parseLong(value, 16);
                return new ForegroundColorSpan(((rgba & 0xFF) << 24) | ((rgba >>> 8) & 0x00FFFFFF));
            }
            case 's':
                return new RelativeSizeSpan(Float.parseFloat(value));
            case 'x':
                return new StrikethroughSpan();
            case 'u':
                return new UnderlineSpan();
            case 't':
                return new Tabular();
            default:
                return null;
        }
    }

    private static void style(SpannableStringBuilder out, Object span, int start, int end) {
        out.setSpan(span, start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
    }

    /**
     * The size of {@code text} in dp, width in the high half. {@code sizeDp} already includes the
     * font scale; a negative {@code maxWidthDp} is no limit.
     */
    long measure(String text, float sizeDp, int weight, float maxWidthDp, String family, float density) {
        boolean empty = text == null || text.isEmpty();
        Traits set = traits(family);
        float sizePx = Math.max(1f, sizeDp) * density;
        measurePaint.setTextSize(sizePx);
        measurePaint.setTypeface(typeface(set.family, weight));
        measurePaint.setLetterSpacing(set.letterSpacing);
        measurePaint.setFontFeatureSettings(set.features());

        CharSequence sample = content(empty ? " " : text, set, set.lineHeightPx(sizePx), null);
        boolean limited = maxWidthDp >= 0f && !Float.isInfinite(maxWidthDp);
        // The frame snaps to whole pixels, so a fraction of one is not there to be filled.
        int widthPx = limited
                ? Math.max(1, (int) Math.floor(maxWidthDp * density + 0.01f))
                : Math.max(1, (int) Math.ceil(Layout.getDesiredWidth(sample, measurePaint)));
        StaticLayout.Builder builder =
                StaticLayout.Builder.obtain(sample, 0, sample.length(), measurePaint, widthPx)
                        .setAlignment(Layout.Alignment.ALIGN_NORMAL)
                        .setBreakStrategy(Layout.BREAK_STRATEGY_SIMPLE)
                        .setHyphenationFrequency(Layout.HYPHENATION_FREQUENCY_NONE)
                        .setIncludePad(false);
        if (set.maxLines > 0) {
            builder.setMaxLines(set.maxLines).setEllipsize(TextUtils.TruncateAt.END);
        }
        if (Build.VERSION.SDK_INT >= 28) {
            builder.setUseLineSpacingFromFallbacks(true);
        }
        StaticLayout layout = builder.build();

        int lines = layout.getLineCount();
        if (set.maxLines > 0) {
            lines = Math.min(lines, set.maxLines);
        }
        float widest = 0f;
        for (int i = 0; i < lines; i++) {
            widest = Math.max(widest, layout.getLineWidth(i));
        }
        float width = empty ? 0f : (float) Math.ceil(widest) / density;
        if (limited) {
            width = Math.min(width, maxWidthDp);
        }
        float height = layout.getLineTop(lines) / density;
        return ((Float.floatToRawIntBits(width) & 0xFFFFFFFFL) << 32)
                | (Float.floatToRawIntBits(height) & 0xFFFFFFFFL);
    }

    /** Every line exactly this tall, the difference split above and below the text. */
    private static final class FixedLineHeight implements LineHeightSpan {
        private final int heightPx;

        FixedLineHeight(int heightPx) {
            this.heightPx = heightPx;
        }

        @Override
        public void chooseHeight(
                CharSequence text, int start, int end, int spanStart, int lineTop, Paint.FontMetricsInt fm) {
            int extra = heightPx - (fm.descent - fm.ascent);
            fm.ascent -= Math.floorDiv(extra, 2);
            fm.descent = fm.ascent + heightPx;
            fm.top = fm.ascent;
            fm.bottom = fm.descent;
        }
    }

    /** A typeface for one span, on every API level. */
    private static final class Face extends MetricAffectingSpan {
        private final Typeface typeface;

        Face(Typeface typeface) {
            this.typeface = typeface;
        }

        @Override
        public void updateMeasureState(TextPaint paint) {
            paint.setTypeface(typeface);
        }

        @Override
        public void updateDrawState(TextPaint paint) {
            paint.setTypeface(typeface);
        }
    }

    /** Fixed-width numerals for one span. */
    private static final class Tabular extends MetricAffectingSpan {
        @Override
        public void updateMeasureState(TextPaint paint) {
            paint.setFontFeatureSettings("tnum");
        }

        @Override
        public void updateDrawState(TextPaint paint) {
            paint.setFontFeatureSettings("tnum");
        }
    }

    private static final class Link extends ClickableSpan {
        private final String url;
        private final LinkListener listener;

        Link(String url, LinkListener listener) {
            this.url = url;
            this.listener = listener;
        }

        @Override
        public void onClick(View widget) {
            listener.onLink(url);
        }

        @Override
        public void updateDrawState(TextPaint paint) {
            // The span's own color and underline stand.
        }
    }
}
