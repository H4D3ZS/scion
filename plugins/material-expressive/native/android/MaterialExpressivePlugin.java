// The Android half of `scion-plugin-material-expressive`: Google's Material 3 Expressive controls. Every Scion build of an app
// that names the plugin compiles it, over com.google.android.material 1.14.0.
//
// Do not change a line of the table here alone: the Rust half has the same one.

package dev.scion.plugin.material_expressive;

import android.app.Activity;
import android.content.Context;
import android.graphics.Path;
import android.graphics.drawable.Drawable;
import android.graphics.drawable.ShapeDrawable;
import android.graphics.drawable.shapes.PathShape;
import android.util.Log;
import android.view.ContextThemeWrapper;
import android.view.View;
import android.view.ViewGroup;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;
import androidx.core.graphics.PathParser;
import com.google.android.material.R;
import com.google.android.material.bottomnavigation.BottomNavigationView;
import com.google.android.material.bottomsheet.BottomSheetDialog;
import com.google.android.material.button.MaterialButton;
import com.google.android.material.button.MaterialButtonToggleGroup;
import com.google.android.material.color.DynamicColors;
import com.google.android.material.color.DynamicColorsOptions;
import com.google.android.material.loadingindicator.LoadingIndicator;
import com.google.android.material.materialswitch.MaterialSwitch;
import com.google.android.material.progressindicator.LinearProgressIndicator;
import com.google.android.material.slider.Slider;
import dev.scion.runner.ScionPlugin;
import java.util.HashMap;
import java.util.Map;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

public final class MaterialExpressivePlugin extends ScionPlugin {
    /** Who hears of each control. Main thread only, as everything here is. */
    private static final Map<Integer, Call> LISTENERS = new HashMap<>();

    public MaterialExpressivePlugin() {
        super("material-expressive");
        method("changes stream view:int -> value:float", call -> {
            int view = new JSONObject(call.args).getInt("view");
            LISTENERS.put(view, call);
            call.onStop(() -> {
                LISTENERS.remove(view, call);
                call.pass();
            });
        });
        method("choose call title:text labels:text[] look:json -> index:int", this::choose);
        view("segmented", new Maker() {
            @Override
            Control on(Context context) {
                return new Segmented(context);
            }
        });
        view("switch", new Maker() {
            @Override
            Control on(Context context) {
                return new Toggle(context);
            }
        });
        view("slider", new Maker() {
            @Override
            Control on(Context context) {
                return new Range(context);
            }
        });
        view("tabs", new Maker() {
            @Override
            Control on(Context context) {
                return new Tabs(context);
            }
        });
        view("progress", new Maker() {
            @Override
            Control on(Context context) {
                return new Progress(context);
            }
        });
        view("loading", new Maker() {
            @Override
            Control on(Context context) {
                return new Loading(context);
            }
        });
    }

    /** What Rust says about one control, and what the user does to it. */
    private abstract static class Control {
        final View view;
        private int id;
        /** Rust is speaking, and what the control reports meanwhile is no answer. */
        boolean setting;

        Control(View view) {
            this.view = view;
        }

        abstract void show(JSONObject wanted) throws JSONException;

        final void apply(JSONObject wanted) throws JSONException {
            id = wanted.getInt("view");
            view.setContentDescription(wanted.isNull("label") ? null : wanted.getString("label"));
            // The root is pinned left-to-right for positioning, so what stands in it opts back in.
            view.setLayoutDirection(wanted.getJSONObject("look").getBoolean("rtl")
                    ? View.LAYOUT_DIRECTION_RTL : View.LAYOUT_DIRECTION_LTR);
            setting = true;
            try {
                show(wanted);
            } finally {
                setting = false;
            }
        }

        final void report(double value) {
            Call call = LISTENERS.get(id);
            if (!setting && call != null) {
                call.event("{\"value\":" + value + "}");
            }
        }
    }

    private abstract static class Maker extends ViewMaker {
        abstract Control on(Context context);

        @Override
        public View make(Context context, String params) {
            try {
                JSONObject wanted = new JSONObject(params);
                Control control = on(themed(context, wanted.getJSONObject("look")));
                control.view.setTag(control);
                control.apply(wanted);
                return control.view;
            } catch (JSONException e) {
                throw new IllegalArgumentException(e);
            }
        }

        @Override
        public void update(View view, String params) {
            try {
                ((Control) view.getTag()).apply(new JSONObject(params));
            } catch (JSONException e) {
                Log.e("Scion", "material-expressive cannot read " + params, e);
            }
        }
    }

    /** The app's light or dark and its accent, which the activity's own theme knows nothing of. */
    private static Context themed(Context context, JSONObject look) throws JSONException {
        Context plain = new ContextThemeWrapper(context, look.getBoolean("dark")
                ? R.style.Theme_Material3Expressive_Dark_NoActionBar
                : R.style.Theme_Material3Expressive_Light_NoActionBar);
        int accent = (int) look.getLong("accent");
        return accent == 0
                ? plain
                : DynamicColors.wrapContextIfAvailable(
                        plain, new DynamicColorsOptions.Builder().setContentBasedSource(accent).build());
    }

    private static int dp(View view, float dp) {
        return Math.round(dp * view.getResources().getDisplayMetrics().density);
    }

    private static final class Segmented extends Control {
        private final MaterialButtonToggleGroup group;
        private String shown = "";

        Segmented(Context context) {
            super(new MaterialButtonToggleGroup(context));
            group = (MaterialButtonToggleGroup) view;
            group.setSingleSelection(true);
            group.addOnButtonCheckedListener((of, button, checked) -> {
                if (checked) {
                    report(group.indexOfChild(group.findViewById(button)));
                }
            });
        }

        @Override
        void show(JSONObject wanted) throws JSONException {
            JSONArray labels = wanted.getJSONArray("labels");
            if (!shown.equals(labels.toString())) {
                shown = labels.toString();
                group.setSelectionRequired(false);
                group.clearChecked();
                group.removeAllViews();
                for (int i = 0; i < labels.length(); i++) {
                    MaterialButton button = new MaterialButton(group.getContext(), null, R.attr.materialButtonTonalStyle);
                    button.setId(View.generateViewId());
                    button.setCheckable(true);
                    button.setText(labels.getString(i));
                    button.setMaxLines(1);
                    group.addView(button, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.MATCH_PARENT, 1f));
                }
            }
            View button = group.getChildAt(wanted.getInt("selected"));
            if (button == null) {
                group.setSelectionRequired(false);
                group.clearChecked();
            } else {
                group.check(button.getId());
                // A tap on the chosen one must not leave none.
                group.setSelectionRequired(true);
            }
        }
    }

    private static final class Toggle extends Control {
        Toggle(Context context) {
            super(new MaterialSwitch(context));
            ((MaterialSwitch) view).setOnCheckedChangeListener((of, on) -> report(on ? 1 : 0));
        }

        @Override
        void show(JSONObject wanted) throws JSONException {
            ((MaterialSwitch) view).setChecked(wanted.getBoolean("on"));
        }
    }

    private static final class Range extends Control {
        private final Slider slider;

        Range(Context context) {
            super(new Slider(context));
            slider = (Slider) view;
            slider.addOnChangeListener((of, value, byUser) -> {
                if (byUser) {
                    report(value);
                }
            });
        }

        /** Rust has seen to it that the range is made of whole steps and the value is on one. */
        @Override
        void show(JSONObject wanted) throws JSONException {
            slider.setValueFrom((float) wanted.getDouble("min"));
            slider.setValueTo((float) wanted.getDouble("max"));
            slider.setStepSize((float) wanted.getDouble("step"));
            slider.setValue((float) wanted.getDouble("value"));
        }
    }

    private static final class Tabs extends Control {
        private final BottomNavigationView bar;
        private String shown = "";

        Tabs(Context context) {
            super(new BottomNavigationView(context));
            bar = (BottomNavigationView) view;
            // It would make room for the system's bar itself, and the app has done that.
            bar.setOnApplyWindowInsetsListener((of, insets) -> insets);
            // The router says which tab is current, so a tap alone selects none.
            bar.setOnItemSelectedListener(item -> {
                report(item.getItemId());
                return setting;
            });
            bar.setOnItemReselectedListener(item -> report(item.getItemId()));
        }

        @Override
        void show(JSONObject wanted) throws JSONException {
            JSONArray tabs = wanted.getJSONArray("tabs");
            if (!shown.equals(tabs.toString())) {
                shown = tabs.toString();
                bar.getMenu().clear();
                for (int i = 0; i < tabs.length(); i++) {
                    JSONObject tab = tabs.getJSONObject(i);
                    bar.getMenu().add(0, i, i, tab.getString("label")).setIcon(symbol(tab.getString("icon")));
                }
            }
            bar.setSelectedItemId(wanted.getInt("selected"));
        }

        /** A drawing of Scion's, which the bar tints. */
        private Drawable symbol(String data) {
            if (data.isEmpty()) {
                return null;
            }
            Path path = PathParser.createPathFromPathData(data);
            path.offset(0f, 960f);
            ShapeDrawable drawn = new ShapeDrawable(new PathShape(path, 960f, 960f));
            drawn.setIntrinsicWidth(dp(bar, 24f));
            drawn.setIntrinsicHeight(dp(bar, 24f));
            return drawn;
        }
    }

    private static final class Progress extends Control {
        private static final int WHOLE = 1000;
        private final LinearProgressIndicator bar;

        Progress(Context context) {
            super(new LinearProgressIndicator(context));
            bar = (LinearProgressIndicator) view;
            bar.setMax(WHOLE);
            bar.setWaveAmplitude(dp(bar, 3f));
            bar.setWavelength(dp(bar, 40f));
        }

        @Override
        void show(JSONObject wanted) throws JSONException {
            if (!wanted.isNull("fraction")) {
                bar.setProgressCompat((int) Math.round(wanted.getDouble("fraction") * WHOLE), true);
            } else if (!bar.isIndeterminate()) {
                // The library throws when a bar that is on screen is told that nobody knows.
                bar.setVisibility(View.INVISIBLE);
                bar.setIndeterminate(true);
                bar.setVisibility(View.VISIBLE);
            }
        }
    }

    private static final class Loading extends Control {
        Loading(Context context) {
            super(new LoadingIndicator(context));
        }

        @Override
        void show(JSONObject wanted) {}
    }

    private void choose(Call call) throws JSONException {
        Activity activity = activity();
        if (activity == null || activity.isFinishing()) {
            call.blocked("no_activity", "there is no activity to show a sheet on");
            return;
        }
        JSONObject args = new JSONObject(call.args);
        JSONObject look = args.getJSONObject("look");
        Context context = themed(activity, look);
        BottomSheetDialog sheet = new BottomSheetDialog(context);
        LinearLayout rows = new LinearLayout(context);
        rows.setOrientation(LinearLayout.VERTICAL);
        rows.setLayoutDirection(look.getBoolean("rtl") ? View.LAYOUT_DIRECTION_RTL : View.LAYOUT_DIRECTION_LTR);
        int edge = dp(rows, 24f);
        rows.setPadding(edge, edge, edge, edge);
        String title = args.getString("title");
        if (!title.isEmpty()) {
            TextView head = new TextView(context, null, R.attr.textAppearanceTitleLarge);
            head.setText(title);
            head.setPadding(0, 0, 0, dp(rows, 12f));
            if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.P) {
                head.setAccessibilityHeading(true);
            }
            rows.addView(head);
        }
        JSONArray labels = args.getJSONArray("labels");
        for (int i = 0; i < labels.length(); i++) {
            int index = i;
            MaterialButton choice = new MaterialButton(context, null, R.attr.materialButtonTonalStyle);
            choice.setText(labels.getString(i));
            choice.setOnClickListener(tapped -> {
                // The first end of a call counts, so the dismissal that follows says nothing more.
                call.pass("{\"index\":" + index + "}");
                sheet.dismiss();
            });
            rows.addView(choice, new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        }
        ScrollView scroll = new ScrollView(context);
        scroll.addView(rows);
        sheet.setContentView(scroll);
        sheet.setOnDismissListener(gone -> call.notExecuted("dismissed", "the sheet was closed without a choice"));
        call.onStop(sheet::dismiss);
        sheet.show();
    }
}
