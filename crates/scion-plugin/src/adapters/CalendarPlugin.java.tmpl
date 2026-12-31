// Android half of the `calendar` plugin. `scion plugin add calendar` writes it, and every Scion build of the app compiles it.
//
// An event has `id`, `title`, `starts_ms`, `ends_ms`, `is_all_day`, `place` and `calendar`. Times are milliseconds
// since 1970, in UTC.
//
// Do not change a line of the table here alone: the Rust half has the same one, from the plugin catalog.

package dev.scion.plugin.calendar;

import android.Manifest;
import android.content.ContentResolver;
import android.content.ContentUris;
import android.content.ContentValues;
import android.content.pm.PackageManager;
import android.database.Cursor;
import android.net.Uri;
import android.provider.CalendarContract.Calendars;
import android.provider.CalendarContract.Events;
import android.provider.CalendarContract.Instances;
import dev.scion.runner.ScionPlugin;
import java.util.TimeZone;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

public final class CalendarPlugin extends ScionPlugin {
    public CalendarPlugin() {
        super("calendar");
        permission("calendar", Manifest.permission.READ_CALENDAR, Manifest.permission.WRITE_CALENDAR);
        method("list_events call from_ms:int to_ms:int -> events:json[]", this::list);
        method("create_event call title:text starts_ms:int ends_ms:int place:text? notes:text? -> id:text", this::create);
        method("delete_event call id:text -> nothing", this::delete);
    }

    private ContentResolver resolver() {
        return context().getContentResolver();
    }

    private boolean may(Call call) {
        for (String permission : new String[] {Manifest.permission.READ_CALENDAR, Manifest.permission.WRITE_CALENDAR}) {
            if (context().checkSelfPermission(permission) != PackageManager.PERMISSION_GRANTED) {
                call.blocked("permission", "the app may not use the calendar");
                return false;
            }
        }
        return true;
    }

    /** Each time a repeated event happens is one of them, as on iOS. */
    private void list(Call call) throws JSONException {
        if (!may(call)) {
            return;
        }
        JSONObject args = new JSONObject(call.args);
        String[] columns = {
            Instances.EVENT_ID, Instances.TITLE, Instances.BEGIN, Instances.END, Instances.ALL_DAY, Instances.EVENT_LOCATION, Instances.CALENDAR_DISPLAY_NAME,
        };
        JSONArray events = new JSONArray();
        try (Cursor found = Instances.query(resolver(), columns, args.getLong("from_ms"), args.getLong("to_ms"))) {
            while (found != null && found.moveToNext()) {
                events.put(new JSONObject().put("id", String.valueOf(found.getLong(0))).put("title", text(found, 1)).put("starts_ms", found.getLong(2))
                        .put("ends_ms", found.getLong(3)).put("is_all_day", found.getInt(4) == 1).put("place", text(found, 5)).put("calendar", text(found, 6)));
            }
        }
        call.pass(new JSONObject().put("events", events).toString());
    }

    private static String text(Cursor row, int column) {
        return row.isNull(column) ? "" : row.getString(column);
    }

    private void delete(Call call) throws JSONException {
        if (!may(call)) {
            return;
        }
        // An id is a number here. Anything else is the id of nothing.
        String id = new JSONObject(call.args).getString("id");
        Uri event = id.matches("[0-9]{1,18}") ? ContentUris.withAppendedId(Events.CONTENT_URI, Long.parseLong(id)) : null;
        String[] columns = {Events.DELETED, Events.RRULE, Events.RDATE, Events.ORIGINAL_ID, Events.ORIGINAL_SYNC_ID};
        try (Cursor found = event == null ? null : resolver().query(event, columns, null, null, null)) {
            // One of an account stays, marked as deleted, until its server has heard of it.
            if (found == null || !found.moveToFirst() || found.getInt(0) != 0) {
                call.fail("not_found", "there is no such event");
                return;
            }
            // The id is that of the whole series, and every time it happens has the same. The last two are of one date that was
            // changed by itself: without it the old date would be back.
            for (int column = 1; column < columns.length; column++) {
                if (!text(found, column).isEmpty()) {
                    call.unsupported("repeats", "the event repeats, and its id does not say which time is meant");
                    return;
                }
            }
        }
        if (resolver().delete(event, null, null) > 0) {
            call.pass();
        } else {
            call.fail("not_found", "there is no such event");
        }
    }

    private void create(Call call) throws JSONException {
        if (!may(call)) {
            return;
        }
        JSONObject args = new JSONObject(call.args);
        if (args.getLong("ends_ms") < args.getLong("starts_ms")) {
            call.fail("calendar", "the event ends before it starts");
            return;
        }
        long calendar = -1;
        String mayWrite = Calendars.CALENDAR_ACCESS_LEVEL + " >= " + Calendars.CAL_ACCESS_CONTRIBUTOR;
        String[] columns = {Calendars._ID};
        try (Cursor found = resolver().query(Calendars.CONTENT_URI, columns, mayWrite, null, Calendars.IS_PRIMARY + " DESC")) {
            if (found != null && found.moveToFirst()) {
                calendar = found.getLong(0);
            }
        }
        if (calendar < 0) {
            call.blocked("no_calendar", "this device has no calendar to write to");
            return;
        }
        ContentValues event = new ContentValues();
        event.put(Events.CALENDAR_ID, calendar);
        event.put(Events.TITLE, args.getString("title"));
        event.put(Events.DTSTART, args.getLong("starts_ms"));
        event.put(Events.DTEND, args.getLong("ends_ms"));
        event.put(Events.EVENT_TIMEZONE, TimeZone.getDefault().getID());
        if (!args.isNull("place")) {
            event.put(Events.EVENT_LOCATION, args.getString("place"));
        }
        if (!args.isNull("notes")) {
            event.put(Events.DESCRIPTION, args.getString("notes"));
        }
        Uri made = resolver().insert(Events.CONTENT_URI, event);
        if (made == null) {
            call.fail("calendar", "the calendar took no event");
        } else {
            call.pass(new JSONObject().put("id", String.valueOf(ContentUris.parseId(made))).toString());
        }
    }
}
