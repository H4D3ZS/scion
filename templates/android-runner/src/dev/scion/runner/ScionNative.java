package dev.scion.runner;

import android.app.Activity;
import android.app.AlertDialog;
import android.app.DatePickerDialog;
import android.app.Dialog;
import android.app.TimePickerDialog;
import android.content.Context;
import android.content.res.ColorStateList;
import android.graphics.drawable.Drawable;
import android.os.Build;
import android.text.Spannable;
import android.text.SpannableString;
import android.text.format.DateFormat;
import android.text.style.ForegroundColorSpan;
import android.util.Log;
import android.util.TypedValue;
import android.view.ContextThemeWrapper;
import android.view.Menu;
import android.view.MenuItem;
import android.view.View;
import android.view.ViewGroup;
import android.view.accessibility.AccessibilityNodeInfo;
import android.widget.AdapterView;
import android.widget.ArrayAdapter;
import android.widget.Button;
import android.widget.CalendarView;
import android.widget.FrameLayout;
import android.widget.PopupMenu;
import android.widget.Spinner;
import java.util.Arrays;
import java.util.Date;
import java.util.LinkedHashMap;
import java.util.TimeZone;

/**
 * The platform's own dialogs, menus and pickers, for the {@code scion:native:*} nodes Rust reads and
 * sends as {@code OP_NATIVE} (scion-android {@code native.rs}).
 *
 * <p>Rust's value is the truth. What the user does runs one handler, and Rust then sends the request
 * again even when nothing in it changed, so a control the app overruled goes back.
 */
final class ScionNative {
    // The rows of section 6 of native-request-tags.md, as in `scion_android::native::COMPONENTS`.
    static final int ALERT = 1;
    static final int ACTION_SHEET = 2;
    static final int MENU = 3;
    static final int CONTEXT_MENU = 4;
    static final int SELECT = 5;
    static final int DATE = 6;
    static final int TIME = 7;
    static final int CALENDAR = 8;

    static final int FLAG_VALUE = 1;
    static final int FLAG_PERSISTENT = 2;
    static final int FLAG_ENABLED = 4;
    static final int FLAG_DARK = 8;

    static final int ITEM_CANCEL = 1;
    static final int ITEM_DESTRUCTIVE = 2;
    static final int ITEM_SEPARATED = 4;
    static final int ITEM_BACK = 8;
    static final int ITEM_ENABLED = 16;
    static final int ITEM_SELECTED = 32;

    private static final String TAG = "Scion";

    static final class Item {
        String label;
        String spoken;
        String symbol;
        int flags;
        long tap;

        boolean is(int flag) {
            return (flags & flag) != 0;
        }
    }

    static final class Request {
        long id;
        int component;
        int flags;
        /** 1 or 0, or -1 for a component that is not presented. */
        int open;
        long openHandler;
        long valueHandler;
        float value;
        float min;
        float max;
        int tintArgb;
        String tag;
        String label;
        String hint;
        String title;
        String message;
        /** 0 without one. */
        long anchor;
        Item[] items;

        boolean is(int flag) {
            return (flags & flag) != 0;
        }

        boolean presented() {
            return component <= CONTEXT_MENU;
        }

        int selected() {
            for (int i = 0; i < items.length; i++) {
                if (items[i].is(ITEM_SELECTED)) {
                    return i;
                }
            }
            return -1;
        }
    }

    /** A control inside its request's own view. */
    private static final class Embedded {
        View control;
        boolean dark;
        /** Position or day the control shows, so that its own reports of it are not taken for the user's. */
        long shown;
        String[] labels;
        int[] flags;
        long min;
        long max;
    }

    private final ScionHost host;
    private final ScionViewMounter mounter;
    private final View root;
    /** In the order they were mounted, which is the order they are presented in. */
    private final LinkedHashMap<Long, Request> requests = new LinkedHashMap<>();
    private final LinkedHashMap<Long, Embedded> embedded = new LinkedHashMap<>();
    /** The one window that is up, and the request it belongs to. */
    private Runnable close;
    private AlertDialog alert;
    private long showing;
    private boolean released;

    ScionNative(ScionHost host, ScionViewMounter mounter, View root) {
        this.host = host;
        this.mounter = mounter;
        this.root = root;
    }

    /** Whether {@code id}'s view holds a control. */
    boolean holds(long id) {
        return embedded.containsKey(id);
    }

    void apply(Request request) {
        requests.put(request.id, request);
        if (request.presented()) {
            settleLater();
            return;
        }
        View view = mounter.viewForNode(request.id);
        if (!(view instanceof FrameLayout)) {
            return;
        }
        Embedded own = embedded.get(request.id);
        if (own != null && own.dark != request.is(FLAG_DARK)) {
            // A control takes its colours from the theme it was made with.
            ((ViewGroup) view).removeView(own.control);
            own = null;
        }
        if (own == null) {
            own = new Embedded();
            own.dark = request.is(FLAG_DARK);
            own.control = control(request);
            // The root is pinned left-to-right for positioning, so what it holds opts back in.
            own.control.setLayoutDirection(
                    mounter.isRightToLeft() ? View.LAYOUT_DIRECTION_RTL : View.LAYOUT_DIRECTION_LTR);
            embedded.put(request.id, own);
            // Rust frames the container, and the control fills it.
            ((FrameLayout) view).addView(own.control, new FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        }
        show(request, own);
    }

    /** The node is gone: takes down what it presented, telling nobody. */
    void forget(long id) {
        requests.remove(id);
        embedded.remove(id);
        if (showing == id && close != null) {
            close.run();
        }
    }

    /** The activity is going, and a window left open would leak it. */
    void release() {
        released = true;
        requests.clear();
        embedded.clear();
        if (close != null) {
            close.run();
        }
    }

    // --- presented: one window at a time ---

    /** Windows open and close outside the frame being applied: they move focus, and that calls Rust. */
    private void settleLater() {
        root.post(this::settle);
    }

    private void settle() {
        if (close != null) {
            Request current = requests.get(showing);
            if (current == null || (current.presented() && current.open != 1)) {
                close.run();
            } else if (alert != null) {
                alert.setTitle(current.title);
                alert.setMessage(current.message);
            }
            return;
        }
        for (Request request : requests.values()) {
            if (request.open == 1 && ready()) {
                present(request);
                return;
            }
        }
    }

    private boolean ready() {
        Activity activity = host.activity();
        return !released && !activity.isFinishing() && !activity.isDestroyed();
    }

    private void present(Request request) {
        // The keyboard would cover it, and focus does not come back to the field afterwards.
        mounter.dropFocus();
        if (request.component == MENU || request.component == CONTEXT_MENU) {
            openMenu(request);
        } else {
            openDialog(request);
        }
    }

    /** What is showing has gone, by whichever way. */
    private void closed() {
        close = null;
        alert = null;
        showing = 0;
        settleLater();
    }

    /** Runs choice {@code index} as it is now: a window that is up keeps the labels it opened with. */
    private void pick(long id, int index) {
        Request request = requests.get(id);
        if (request == null || index >= request.items.length) {
            return;
        }
        // A handler that leaves it open sends it again; without one it would open again at once.
        request.open = 0;
        if (request.items[index].tap != 0) {
            host.dispatchClick(request.items[index].tap);
        }
    }

    private void dismissed(long id) {
        Request request = requests.get(id);
        if (request == null) {
            return;
        }
        request.open = 0;
        if (request.openHandler != 0) {
            host.dispatchValue(request.openHandler, 0f);
        }
    }

    private void openDialog(Request request) {
        AlertDialog.Builder builder = new AlertDialog.Builder(host.activity(), dialogTheme(request));
        Context themed = builder.getContext();
        if (request.title != null && !request.title.isEmpty()) {
            builder.setTitle(request.title);
        }
        Item[] items = request.items;
        int confirm = -1;
        int cancel = -1;
        if (request.component == ALERT) {
            builder.setMessage(request.message);
            for (int i = 0; i < items.length; i++) {
                Item item = items[i];
                if (item.is(ITEM_CANCEL)) {
                    cancel = i;
                } else if (confirm < 0) {
                    confirm = i;
                } else {
                    Log.w(TAG, request.tag + ": an alert has two buttons; \"" + item.label + "\" is left out");
                }
            }
        } else {
            CharSequence[] labels = new CharSequence[items.length];
            int[] choices = new int[items.length];
            int count = 0;
            for (int i = 0; i < items.length; i++) {
                Item item = items[i];
                if (item.is(ITEM_CANCEL)) {
                    cancel = i;
                } else {
                    choices[count] = i;
                    labels[count++] = item.is(ITEM_DESTRUCTIVE) ? inError(themed, request, item.label) : item.label;
                }
            }
            builder.setItems(Arrays.copyOf(labels, count), (dialog, which) -> pick(request.id, choices[which]));
        }
        if (confirm >= 0) {
            int index = confirm;
            builder.setPositiveButton(items[index].label, (dialog, which) -> pick(request.id, index));
        }
        if (cancel >= 0) {
            int index = cancel;
            builder.setNegativeButton(items[index].label, (dialog, which) -> pick(request.id, index));
        }
        AlertDialog dialog = builder.create();
        dialog.setCancelable(!request.is(FLAG_PERSISTENT));
        dialog.setOnCancelListener(cancelled -> dismissed(request.id));
        show(request.id, dialog);
        alert = request.component == ALERT ? dialog : null;
        // They exist only once the dialog shows.
        style(dialog.getButton(AlertDialog.BUTTON_POSITIVE), request, confirm, themed);
        style(dialog.getButton(AlertDialog.BUTTON_NEGATIVE), request, cancel, themed);
    }

    private void show(long id, Dialog dialog) {
        dialog.setOnDismissListener(gone -> closed());
        showing = id;
        close = dialog::dismiss;
        dialog.show();
    }

    private static void style(Button button, Request request, int index, Context themed) {
        if (button == null || index < 0) {
            return;
        }
        Item item = request.items[index];
        if (item.is(ITEM_DESTRUCTIVE)) {
            button.setTextColor(errorColor(themed, request));
        } else if (request.tintArgb != 0) {
            button.setTextColor(request.tintArgb);
        }
        button.setContentDescription(item.spoken);
        button.setEnabled(item.is(ITEM_ENABLED));
    }

    private void openMenu(Request request) {
        View anchor = mounter.viewForNode(request.anchor);
        if (anchor == null || !anchor.isAttachedToWindow()) {
            Log.w(TAG, request.tag + " refused: its anchor is not on screen");
            dismissed(request.id);
            return;
        }
        Context themed = new ContextThemeWrapper(host.activity(), controlTheme(request));
        PopupMenu popup = new PopupMenu(themed, anchor);
        Menu menu = popup.getMenu();
        boolean symbols = false;
        int group = 0;
        for (int i = 0; i < request.items.length; i++) {
            Item item = request.items[i];
            group += item.is(ITEM_SEPARATED) ? 1 : 0;
            boolean destructive = item.is(ITEM_DESTRUCTIVE);
            MenuItem row = menu.add(
                    group, i, i, destructive ? inError(themed, request, item.label) : item.label);
            row.setEnabled(item.is(ITEM_ENABLED));
            if (item.is(ITEM_SELECTED)) {
                row.setCheckable(true).setChecked(true);
            }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                row.setContentDescription(item.spoken);
            }
            ScionSymbol symbol = new ScionSymbol();
            if (item.symbol != null && symbol.show(item.symbol)) {
                symbol.style(destructive ? errorColor(themed, request) : textColor(themed, request), 400);
                symbol.size = Math.round(24f * themed.getResources().getDisplayMetrics().density);
                row.setIcon(symbol);
                symbols = true;
            }
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            menu.setGroupDividerEnabled(true);
        }
        if (symbols && Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            popup.setForceShowIcon(true);
        }
        boolean[] picked = {false};
        popup.setOnMenuItemClickListener(row -> {
            picked[0] = true;
            pick(request.id, row.getItemId());
            return true;
        });
        popup.setOnDismissListener(gone -> {
            Request latest = requests.get(request.id);
            // Neither picked from nor closed by Rust: the user tapped outside.
            if (!picked[0] && latest != null && latest.open == 1) {
                dismissed(request.id);
            }
            closed();
        });
        showing = request.id;
        close = popup::dismiss;
        popup.show();
    }

    // --- embedded: a control in the request's own frame ---

    private View control(Request request) {
        Context themed = new ContextThemeWrapper(host.activity(), controlTheme(request));
        long id = request.id;
        switch (request.component) {
            case SELECT: {
                Spinner spinner = new Spinner(themed, Spinner.MODE_DROPDOWN);
                spinner.setOnItemSelectedListener(new AdapterView.OnItemSelectedListener() {
                    @Override
                    public void onItemSelected(AdapterView<?> parent, View row, int position, long rowId) {
                        Request latest = requests.get(id);
                        Embedded own = embedded.get(id);
                        // It also reports the selection it was given.
                        if (latest == null || own == null || own.shown == position
                                || position >= latest.items.length) {
                            return;
                        }
                        own.shown = position;
                        if (latest.items[position].tap != 0) {
                            host.dispatchClick(latest.items[position].tap);
                        }
                    }

                    @Override
                    public void onNothingSelected(AdapterView<?> parent) {}
                });
                return spinner;
            }
            case CALENDAR: {
                CalendarView calendar = new CalendarView(themed);
                calendar.setOnDateChangeListener((view, year, month, day) -> {
                    Embedded own = embedded.get(id);
                    long days = ScionDates.days(year, month + 1, day);
                    if (own != null && own.shown != days) {
                        own.shown = days;
                        report(id, days);
                    }
                });
                return calendar;
            }
            default: {
                Button button = new Button(themed);
                button.setAllCaps(false);
                button.setOnClickListener(pressed -> openPicker(id));
                return button;
            }
        }
    }

    private void show(Request request, Embedded own) {
        own.control.setEnabled(request.component == SELECT || request.is(FLAG_ENABLED));
        if (own.control instanceof Spinner) {
            showChoices(request, own);
        } else if (own.control instanceof CalendarView) {
            CalendarView calendar = (CalendarView) own.control;
            long min = ScionDates.localNoon((long) request.min);
            long max = ScionDates.localNoon((long) request.max);
            if (own.min != min || own.max != max) {
                own.min = min;
                own.max = max;
                own.shown = Long.MIN_VALUE;
                calendar.setMaxDate(max);
                calendar.setMinDate(min);
            }
            if (own.shown != (long) request.value) {
                own.shown = (long) request.value;
                calendar.setDate(ScionDates.localNoon(own.shown), false, true);
            }
            name(request, own.control, null);
        } else {
            Button button = (Button) own.control;
            String text = text(request);
            if (!text.contentEquals(button.getText())) {
                button.setText(text);
            }
            if (request.tintArgb != 0) {
                button.setTextColor(request.tintArgb);
            }
            name(request, button, text);
        }
    }

    private void showChoices(Request request, Embedded own) {
        Spinner spinner = (Spinner) own.control;
        String[] labels = new String[request.items.length];
        int[] flags = new int[labels.length];
        for (int i = 0; i < labels.length; i++) {
            labels[i] = request.items[i].label;
            flags[i] = request.items[i].flags & ITEM_ENABLED;
        }
        // A spinner always shows a choice; it cannot be asked to show that there is none.
        int selected = Math.max(0, request.selected());
        boolean refilled = !Arrays.equals(labels, own.labels) || !Arrays.equals(flags, own.flags);
        if (refilled) {
            own.labels = labels;
            own.flags = flags;
            ArrayAdapter<String> rows = new ArrayAdapter<String>(
                    spinner.getContext(), android.R.layout.simple_spinner_item, labels) {
                @Override
                public boolean areAllItemsEnabled() {
                    return false;
                }

                @Override
                public boolean isEnabled(int position) {
                    return flags[position] != 0;
                }
            };
            rows.setDropDownViewResource(android.R.layout.simple_spinner_dropdown_item);
            spinner.setAdapter(rows);
        }
        if (labels.length > 0 && (refilled || spinner.getSelectedItemPosition() != selected)) {
            own.shown = selected;
            spinner.setSelection(selected);
        }
        if (request.tintArgb != 0) {
            spinner.setBackgroundTintList(ColorStateList.valueOf(request.tintArgb));
        }
        name(request, spinner, labels.length > 0 ? labels[selected] : null);
    }

    /** One control is one element: its name, then its value. The role is the platform's own. */
    private static void name(Request request, View control, String value) {
        String name = request.label;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            control.setStateDescription(value);
        } else if (value != null) {
            name = name == null ? value : name + ", " + value;
        }
        control.setContentDescription(name);
        if (request.hint == null || Build.VERSION.SDK_INT < Build.VERSION_CODES.O) {
            return;
        }
        String hint = request.hint;
        control.setAccessibilityDelegate(new View.AccessibilityDelegate() {
            @Override
            public void onInitializeAccessibilityNodeInfo(View view, AccessibilityNodeInfo info) {
                super.onInitializeAccessibilityNodeInfo(view, info);
                info.setHintText(hint);
            }
        });
    }

    /** The value as the user's language, calendar and clock write it. */
    private String text(Request request) {
        boolean time = request.component == TIME;
        java.text.DateFormat format = time
                ? DateFormat.getTimeFormat(host.activity())
                : DateFormat.getMediumDateFormat(host.activity());
        // A day and a time of day belong to no time zone, so they are read back in the one they are in.
        format.setTimeZone(TimeZone.getTimeZone("UTC"));
        return format.format(new Date((long) request.value * (time ? 60_000L : ScionDates.DAY_MS)));
    }

    private void openPicker(long id) {
        Request request = requests.get(id);
        if (request == null || close != null || !ready()) {
            return;
        }
        mounter.dropFocus();
        Activity activity = host.activity();
        int value = (int) request.value;
        if (request.component == TIME) {
            show(id, new TimePickerDialog(activity, dialogTheme(request),
                    (view, hour, minute) -> report(id, hour * 60 + minute),
                    value / 60, value % 60, DateFormat.is24HourFormat(activity)));
            return;
        }
        int[] date = ScionDates.civil(value);
        DatePickerDialog dialog = new DatePickerDialog(activity, dialogTheme(request),
                (view, year, month, day) -> report(id, ScionDates.days(year, month + 1, day)),
                date[0], date[1] - 1, date[2]);
        dialog.getDatePicker().setMaxDate(ScionDates.localNoon((long) request.max));
        dialog.getDatePicker().setMinDate(ScionDates.localNoon((long) request.min));
        show(id, dialog);
    }

    private void report(long id, float value) {
        Request request = requests.get(id);
        if (request != null && request.valueHandler != 0) {
            host.dispatchValue(request.valueHandler, value);
        }
    }

    // --- colours and themes: the app's light or dark, which may not be the system's ---

    private static int dialogTheme(Request request) {
        return request.is(FLAG_DARK)
                ? android.R.style.Theme_DeviceDefault_Dialog_Alert
                : android.R.style.Theme_DeviceDefault_Light_Dialog_Alert;
    }

    private static int controlTheme(Request request) {
        return request.is(FLAG_DARK)
                ? android.R.style.Theme_DeviceDefault
                : android.R.style.Theme_DeviceDefault_Light;
    }

    private static CharSequence inError(Context themed, Request request, String label) {
        SpannableString text = new SpannableString(label);
        text.setSpan(new ForegroundColorSpan(errorColor(themed, request)), 0, label.length(),
                Spannable.SPAN_EXCLUSIVE_EXCLUSIVE);
        return text;
    }

    private static int errorColor(Context themed, Request request) {
        int fallback = request.is(FLAG_DARK) ? 0xFFF2B8B5 : 0xFFB3261E;
        return Build.VERSION.SDK_INT >= Build.VERSION_CODES.O
                ? color(themed, android.R.attr.colorError, fallback)
                : fallback;
    }

    private static int textColor(Context themed, Request request) {
        return color(themed, android.R.attr.textColorPrimary, request.is(FLAG_DARK) ? 0xFFFFFFFF : 0xFF000000);
    }

    private static int color(Context themed, int attribute, int fallback) {
        TypedValue found = new TypedValue();
        if (!themed.getTheme().resolveAttribute(attribute, found, true)) {
            return fallback;
        }
        return found.resourceId != 0 ? themed.getColor(found.resourceId) : found.data;
    }
}
