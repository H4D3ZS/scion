package dev.scion.runner;

import android.content.Context;
import android.content.res.ColorStateList;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.ColorFilter;
import android.graphics.Paint;
import android.graphics.PixelFormat;
import android.graphics.RadialGradient;
import android.graphics.Rect;
import android.graphics.RectF;
import android.graphics.Shader;
import android.graphics.drawable.Drawable;
import android.os.SystemClock;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.View;
import android.widget.ProgressBar;
import android.widget.SeekBar;
import android.widget.Switch;

/**
 * The native slider, switch and spinner, and what {@code MutationOp::SetControl} says about them.
 *
 * <p>They are the platform's own views, so TalkBack, keyboards and switch access know them. What
 * the first two are drawn with is Scion's: a manufacturer's drawing takes neither the app's colours
 * nor the size the layout gave it.
 */
final class ScionControls {
    /** A value the user chose, by touch, by key or through an accessibility service. */
    interface OnValue {
        void changed(float value);
    }

    /** The rest of a track nobody chose a colour for. It has to show on light and on dark. */
    private static final int REST = 0x66787880;
    /** How much of a disabled control shows. */
    private static final int DISABLED_ALPHA = 100;

    private ScionControls() {}

    static View slider(Context context, float density) {
        return new Slider(context, density);
    }

    static View toggle(Context context, float density) {
        return new Toggle(context, density);
    }

    static View spinner(Context context) {
        ProgressBar spinner = new ProgressBar(context, null, android.R.attr.progressBarStyle);
        spinner.setIndeterminate(true);
        return spinner;
    }

    /** Whether {@code view} is a switch, the one control here that is lower than a finger. */
    static boolean isSwitch(View view) {
        return view instanceof Toggle;
    }

    /** Reports what the user does to a control; a value set by {@link #apply} is not reported. */
    static void listen(View view, OnValue listener) {
        if (view instanceof Slider) {
            ((Slider) view).listener = listener;
        } else if (view instanceof Toggle) {
            ((Toggle) view).listener = listener;
        }
    }

    /** Leaves a control on screen for its exit animation, deaf to touches. */
    static void silence(View view) {
        listen(view, null);
        if (view instanceof Slider) {
            ((Slider) view).ghost = true;
        } else if (view instanceof Toggle) {
            ((Toggle) view).ghost = true;
        }
    }

    /** The display's density changed under a mounted view. */
    static void rescale(View view, float density) {
        if (view instanceof Slider) {
            ((Slider) view).scale(density);
        } else if (view instanceof Toggle) {
            ((Toggle) view).scale(density);
        }
    }

    /** Colours are ARGB; {@code 0} is the platform's own. */
    static void apply(
            View view,
            boolean enabled,
            int active,
            int track,
            int thumb,
            float value,
            float min,
            float max,
            float step) {
        int accent = active != 0 ? active : accent(view.getContext());
        int rest = track != 0 ? track : REST;
        if (view instanceof Slider) {
            Slider slider = (Slider) view;
            slider.track.color(accent, rest);
            slider.thumb.color(thumb != 0 ? thumb : accent, thumb != 0);
            slider.move(value, min, max, step);
        } else if (view instanceof Toggle) {
            Toggle toggle = (Toggle) view;
            toggle.track.color(accent, rest);
            toggle.thumb.color(thumb != 0 ? thumb : Color.WHITE, true);
            toggle.turn(value >= 0.5f);
        } else if (view instanceof ProgressBar) {
            ((ProgressBar) view).setIndeterminateTintList(ColorStateList.valueOf(accent));
        }
        if (view.isEnabled() != enabled) {
            view.setEnabled(enabled);
        }
    }

    private static int accent(Context context) {
        TypedValue found = new TypedValue();
        if (!context.getTheme().resolveAttribute(android.R.attr.colorControlActivated, found, true)) {
            return Color.GRAY;
        }
        return found.resourceId != 0 ? context.getColor(found.resourceId) : found.data;
    }

    private static int mix(int from, int to, float share) {
        return Color.argb(
                Math.round(Color.alpha(from) + (Color.alpha(to) - Color.alpha(from)) * share),
                Math.round(Color.red(from) + (Color.red(to) - Color.red(from)) * share),
                Math.round(Color.green(from) + (Color.green(to) - Color.green(from)) * share),
                Math.round(Color.blue(from) + (Color.blue(to) - Color.blue(from)) * share));
    }

    /** Starts a layer for a disabled control, so that its thumb does not show the track through it. */
    private static int dim(View view, Canvas canvas) {
        int saved = canvas.save();
        if (!view.isEnabled()) {
            int around = view.getHeight();
            canvas.saveLayerAlpha(
                    -around, -around, view.getWidth() + around, view.getHeight() + around, DISABLED_ALPHA);
        }
        return saved;
    }

    /** {@code android.widget.SeekBar} over a range of floats. */
    private static final class Slider extends SeekBar {
        /** How many places the thumb has when every value is allowed. */
        private static final int STEPLESS = 10_000;

        final SliderTrack track = new SliderTrack();
        final Knob thumb = new Knob(Knob.SMALL, Knob.SMALL, 12f);
        OnValue listener;
        boolean ghost;
        private float min;
        private float max = 1f;
        private float step;

        Slider(Context context, float density) {
            super(context);
            setBackground(null);
            setSplitTrack(false);
            setMax(STEPLESS);
            setProgressDrawable(track);
            scale(density);
            setOnSeekBarChangeListener(
                    new OnSeekBarChangeListener() {
                        @Override
                        public void onProgressChanged(SeekBar bar, int place, boolean fromUser) {
                            if (fromUser && listener != null) {
                                listener.changed(valueAt(place));
                            }
                        }

                        @Override
                        public void onStartTrackingTouch(SeekBar bar) {}

                        @Override
                        public void onStopTrackingTouch(SeekBar bar) {}
                    });
        }

        void scale(float density) {
            track.density = density;
            thumb.density = density;
            // Again when it is there already: this is where the bar measures its thumb.
            setThumb(thumb);
            // Half a thumb on both sides, so that it stands inside the view at the ends.
            int side = Math.round(Knob.SMALL * density);
            setPadding(side, 0, side, 0);
        }

        /** Mirrors {@code ControlStyle::snap}: a step that would pass the end is not a place. */
        private int places() {
            return step > 0f ? (int) Math.floor((max - min) / step + 1e-3f) : STEPLESS;
        }

        private float valueAt(int place) {
            return step > 0f
                    ? Math.min(min + place * step, max)
                    : min + (max - min) * place / STEPLESS;
        }

        void move(float value, float min, float max, float step) {
            this.min = min;
            this.max = max;
            this.step = step;
            int places = places();
            if (getMax() != places) {
                setMax(places);
                if (step > 0f) {
                    setKeyProgressIncrement(1);
                }
            }
            // In places, so that a frame which changes something else leaves a dragged thumb alone.
            int place = Math.round(step > 0f ? (value - min) / step : (value - min) / (max - min) * STEPLESS);
            if (getProgress() != place) {
                setProgress(place);
            }
        }

        @Override
        public boolean dispatchTouchEvent(MotionEvent e) {
            return !ghost && super.dispatchTouchEvent(e);
        }

        @Override
        public void draw(Canvas canvas) {
            int saved = dim(this, canvas);
            super.draw(canvas);
            canvas.restoreToCount(saved);
        }
    }

    /** {@code android.widget.Switch}, 52 by 32 dp. */
    private static final class Toggle extends Switch {
        final Knob thumb = new Knob(Knob.SMALL, 12f, 14f);
        final SwitchTrack track = new SwitchTrack(this, thumb);
        OnValue listener;
        boolean ghost;
        private boolean turning;

        Toggle(Context context, float density) {
            super(context);
            setBackground(null);
            setShowText(false);
            setSplitTrack(false);
            setSwitchPadding(0);
            setThumbTextPadding(0);
            setPadding(0, 0, 0, 0);
            setMinWidth(0);
            setMinimumWidth(0);
            setMinHeight(0);
            setMinimumHeight(0);
            setGravity(Gravity.CENTER_VERTICAL);
            scale(density);
            setThumbDrawable(thumb);
            setTrackDrawable(track);
            setOnCheckedChangeListener(
                    (view, on) -> {
                        if (!turning && listener != null) {
                            listener.changed(on ? 1f : 0f);
                        }
                    });
        }

        void scale(float density) {
            track.density = density;
            thumb.density = density;
            // The platform makes a switch two thumbs and the track's padding wide, or wider.
            setSwitchMinWidth(Math.round(52f * density));
        }

        void turn(boolean on) {
            if (isChecked() != on) {
                turning = true;
                setChecked(on);
                turning = false;
            }
        }

        @Override
        public boolean dispatchTouchEvent(MotionEvent e) {
            return !ghost && super.dispatchTouchEvent(e);
        }

        @Override
        public void draw(Canvas canvas) {
            int saved = dim(this, canvas);
            super.draw(canvas);
            canvas.restoreToCount(saved);
        }
    }

    private abstract static class Part extends Drawable {
        final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
        float density = 1f;

        /** A bar dims its parts when it is disabled; {@link #dim} has done that. */
        @Override
        public void setAlpha(int alpha) {}

        @Override
        public void setColorFilter(ColorFilter filter) {
            paint.setColorFilter(filter);
            invalidateSelf();
        }

        @Override
        public int getOpacity() {
            return PixelFormat.TRANSLUCENT;
        }
    }

    /** A line through the middle of its bounds, filled up to its level. */
    private static final class SliderTrack extends Part {
        private static final float THICKNESS = 4f;

        private final RectF line = new RectF();
        private int filled;
        private int rest;

        void color(int filled, int rest) {
            if (this.filled != filled || this.rest != rest) {
                this.filled = filled;
                this.rest = rest;
                invalidateSelf();
            }
        }

        @Override
        protected boolean onLevelChange(int level) {
            invalidateSelf();
            return true;
        }

        @Override
        public void draw(Canvas canvas) {
            Rect box = getBounds();
            float middle = box.exactCenterY();
            float half = THICKNESS * density / 2f;
            // The bounds end where the thumb's middle stops; the line goes on to the edge of the view.
            float beyond = Knob.SMALL * density;
            line.set(box.left - beyond, middle - half, box.right + beyond, middle + half);
            float split = box.left + box.width() * getLevel() / 10_000f;
            part(canvas, line.left, split, filled);
            part(canvas, split, line.right, rest);
        }

        private void part(Canvas canvas, float from, float to, int argb) {
            int saved = canvas.save();
            canvas.clipRect(from, line.top, to, line.bottom);
            paint.setColor(argb);
            canvas.drawRoundRect(line, line.height() / 2f, line.height() / 2f, paint);
            canvas.restoreToCount(saved);
        }
    }

    /** A pill whose colour follows the thumb across it. */
    private static final class SwitchTrack extends Part {
        private final View view;
        private final Knob thumb;
        private final RectF pill = new RectF();
        private int on;
        private int off;

        SwitchTrack(View view, Knob thumb) {
            this.view = view;
            this.thumb = thumb;
        }

        void color(int on, int off) {
            if (this.on != on || this.off != off) {
                this.on = on;
                this.off = off;
                invalidateSelf();
            }
        }

        /** What is left on both sides of the thumb's own width. */
        private int side() {
            return (int) (6f * density);
        }

        @Override
        public boolean getPadding(Rect padding) {
            padding.set(side(), 0, side(), 0);
            return true;
        }

        @Override
        public int getIntrinsicHeight() {
            return Math.round(32f * density);
        }

        @Override
        public void draw(Canvas canvas) {
            Rect box = getBounds();
            Rect at = thumb.getBounds();
            float travel = box.width() - 2 * side() - at.width();
            float share = travel > 0f ? (at.left - box.left - side()) / travel : 0f;
            share = Math.max(0f, Math.min(1f, share));
            thumb.on = view.getLayoutDirection() == View.LAYOUT_DIRECTION_RTL ? 1f - share : share;
            paint.setColor(mix(off, on, thumb.on));
            pill.set(box);
            canvas.drawRoundRect(pill, pill.height() / 2f, pill.height() / 2f, paint);
        }
    }

    /** A round thumb. It grows under a finger, and a switch's is larger when on. Radii are dp. */
    private static final class Knob extends Part {
        static final float SMALL = 10f;
        private static final float GROW_MS = 120f;

        private final float small;
        private final float large;
        private final float held;
        /** How far a switch has turned on, which its track finds out; 0 for a slider. */
        float on;
        private int argb = Color.WHITE;
        private boolean raised;
        private boolean pressed;
        private float grown;
        private long grownAt;
        private final Paint shadow = new Paint(Paint.ANTI_ALIAS_FLAG);
        private float shadowReach;

        Knob(float small, float large, float held) {
            this.small = small;
            this.large = large;
            this.held = held;
        }

        /** {@code raised} gives it a shadow, which a thumb of the track's own colour does without. */
        void color(int argb, boolean raised) {
            if (this.argb != argb || this.raised != raised) {
                this.argb = argb;
                this.raised = raised;
                invalidateSelf();
            }
        }

        @Override
        public int getIntrinsicWidth() {
            return (int) (2f * SMALL * density);
        }

        @Override
        public int getIntrinsicHeight() {
            return getIntrinsicWidth();
        }

        @Override
        public boolean isStateful() {
            return true;
        }

        @Override
        protected boolean onStateChange(int[] state) {
            boolean now = false;
            for (int flag : state) {
                now |= flag == android.R.attr.state_pressed;
            }
            if (now == pressed) {
                return false;
            }
            pressed = now;
            grownAt = SystemClock.uptimeMillis();
            invalidateSelf();
            return true;
        }

        @Override
        public void draw(Canvas canvas) {
            float target = pressed ? 1f : 0f;
            if (grown != target) {
                long now = SystemClock.uptimeMillis();
                float more = (now - grownAt) / GROW_MS;
                grownAt = now;
                grown = pressed ? Math.min(1f, grown + more) : Math.max(0f, grown - more);
                invalidateSelf();
            }
            float rest = small + (large - small) * on;
            float radius = (rest + (held - rest) * grown) * density;
            Rect box = getBounds();
            float x = box.exactCenterX();
            float y = box.exactCenterY();
            if (raised) {
                float reach = radius + 3f * density;
                if (shadowReach != reach) {
                    shadowReach = reach;
                    shadow.setShader(
                            new RadialGradient(
                                    0f,
                                    0f,
                                    reach,
                                    new int[] {0x40000000, 0x40000000, 0x00000000},
                                    new float[] {0f, (radius - density) / reach, 1f},
                                    Shader.TileMode.CLAMP));
                }
                int saved = canvas.save();
                canvas.translate(x, y + density);
                canvas.drawCircle(0f, 0f, reach, shadow);
                canvas.restoreToCount(saved);
            }
            paint.setColor(argb);
            canvas.drawCircle(x, y, radius, paint);
        }
    }
}
