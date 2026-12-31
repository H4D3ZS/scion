package dev.scion.runner;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.icu.util.Calendar;
import android.os.Build;
import android.text.format.DateFormat;
import java.lang.ref.WeakReference;
import java.text.DecimalFormat;
import java.text.DecimalFormatSymbols;
import java.text.NumberFormat;
import java.text.SimpleDateFormat;
import java.util.Locale;
import java.util.TimeZone;

/**
 * Tells Rust how the owner of this phone writes numbers, dates and times, and how far its clock is from UTC: before the
 * application is built, and whenever the settings, the time zone or the day change.
 */
final class ScionRegion {
    /** The host that shows the application now. One receiver serves them all, for as long as the process runs. */
    private static WeakReference<ScionHost> shown = new WeakReference<>(null);
    private static boolean listens = false;

    private ScionRegion() {}

    /** Says it now, and from now on whenever it changes. {@code host} is built again if it shows a day or an amount. */
    static void follow(ScionHost host) {
        shown = new WeakReference<>(host);
        tell(host);
        if (listens) {
            return;
        }
        listens = true;
        IntentFilter changes = new IntentFilter(Intent.ACTION_DATE_CHANGED);
        // Also when the clock is switched between 12 and 24 hours.
        changes.addAction(Intent.ACTION_TIME_CHANGED);
        changes.addAction(Intent.ACTION_TIMEZONE_CHANGED);
        changes.addAction(Intent.ACTION_LOCALE_CHANGED);
        BroadcastReceiver receiver = new BroadcastReceiver() {
            @Override
            public void onReceive(Context context, Intent intent) {
                ScionHost host = shown.get();
                if (host != null) {
                    tell(host);
                    host.nativeFlushFrame();
                }
            }
        };
        Context process = host.getApplicationContext();
        if (Build.VERSION.SDK_INT >= 33) {
            process.registerReceiver(receiver, changes, Context.RECEIVER_NOT_EXPORTED);
        } else {
            process.registerReceiver(receiver, changes);
        }
    }

    private static void tell(Context context) {
        Locale locale = context.getResources().getConfiguration().getLocales().get(0);
        DecimalFormatSymbols signs = DecimalFormatSymbols.getInstance(locale);
        NumberFormat numbers = NumberFormat.getInstance(locale);
        // "#,##,##0.###": two figures between the first two signs.
        boolean inTwos = numbers instanceof DecimalFormat && ((DecimalFormat) numbers).toPattern().contains(",##,");
        char[] order = DateFormat.getDateFormatOrder(context);
        java.text.DateFormat dates = DateFormat.getDateFormat(context);
        String pattern = dates instanceof SimpleDateFormat ? ((SimpleDateFormat) dates).toPattern() : "";
        nativeTell(
                signs.getDecimalSeparator(),
                signs.getGroupingSeparator(),
                inTwos,
                // Counted from 1, which is a Sunday.
                (Calendar.getInstance(locale).getFirstDayOfWeek() + 5) % 7,
                DateFormat.is24HourFormat(context),
                order.length > 0 ? order[0] : 'd',
                signIn(pattern),
                TimeZone.getDefault().getOffset(System.currentTimeMillis()) / 60_000);
    }

    /** The first sign between the parts of a date in figures. */
    static int signIn(String pattern) {
        for (int i = 0; i < pattern.length(); i++) {
            char c = pattern.charAt(i);
            if (c == '/' || c == '.' || c == '-') {
                return c;
            }
        }
        return '/';
    }

    private static native void nativeTell(
            int decimal, int grouping, boolean groupsInTwos, int firstWeekday, boolean is24Hour, int order, int dateSign, int utcOffsetMinutes);
}
