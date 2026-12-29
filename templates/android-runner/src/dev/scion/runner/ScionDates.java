package dev.scion.runner;

import java.util.Calendar;

/**
 * Calendar days as Rust sends them: whole days since 1970-01-01, with no time zone. Nothing here
 * touches an Android class, so {@code native_tests.rs} runs it on a desktop JVM.
 */
final class ScionDates {
    static final long DAY_MS = 86_400_000L;

    private ScionDates() {}

    /** {@code {year, month, day}}, with months from 1. */
    static int[] civil(long days) {
        long z = days + 719_468;
        long era = Math.floorDiv(z, 146_097L);
        long ofEra = z - era * 146_097;
        long year = (ofEra - ofEra / 1460 + ofEra / 36_524 - ofEra / 146_096) / 365;
        long ofYear = ofEra - (365 * year + year / 4 - year / 100);
        long march = (5 * ofYear + 2) / 153;
        int month = (int) (march < 10 ? march + 3 : march - 9);
        return new int[] {
            (int) (year + era * 400 + (month <= 2 ? 1 : 0)), month, (int) (ofYear - (153 * march + 2) / 5 + 1)
        };
    }

    static long days(int year, int month, int day) {
        long y = month <= 2 ? year - 1L : year;
        long era = Math.floorDiv(y, 400L);
        long ofEra = y - era * 400;
        long ofYear = (153L * (month > 2 ? month - 3 : month + 9) + 2) / 5 + day - 1;
        return era * 146_097 + ofEra * 365 + ofEra / 4 - ofEra / 100 + ofYear - 719_468;
    }

    /**
     * Noon of the day where the phone is, for the platform's pickers, which take an instant and show
     * the day it falls on there. No change to summer time moves noon to another day.
     */
    static long localNoon(long days) {
        int[] date = civil(days);
        Calendar at = Calendar.getInstance();
        at.clear();
        at.set(date[0], date[1] - 1, date[2], 12, 0, 0);
        return at.getTimeInMillis();
    }
}
