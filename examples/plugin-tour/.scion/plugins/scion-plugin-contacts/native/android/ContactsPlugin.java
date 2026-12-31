// Android half of the `contacts` plugin. `scion plugin add contacts` writes it, and every Scion build of the app compiles it.
//
// A contact has `id`, `given`, `family`, and the lists `phones` and `emails`.
//
// Do not change a line of the table here alone: the Rust half has the same one, from the plugin catalog.

package dev.scion.plugin.contacts;

import android.Manifest;
import android.content.ContentProviderOperation;
import android.content.ContentProviderResult;
import android.content.ContentResolver;
import android.content.ContentUris;
import android.content.pm.PackageManager;
import android.database.Cursor;
import android.net.Uri;
import android.provider.ContactsContract;
import android.provider.ContactsContract.CommonDataKinds.Email;
import android.provider.ContactsContract.CommonDataKinds.Phone;
import android.provider.ContactsContract.CommonDataKinds.StructuredName;
import android.provider.ContactsContract.Contacts;
import android.provider.ContactsContract.Data;
import android.provider.ContactsContract.RawContacts;
import dev.scion.runner.ScionPlugin;
import java.util.ArrayList;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

public final class ContactsPlugin extends ScionPlugin {
    public ContactsPlugin() {
        super("contacts");
        permission("contacts", Manifest.permission.READ_CONTACTS, Manifest.permission.WRITE_CONTACTS);
        method("list_contacts call limit:int -> contacts:json[]", call -> read(call, Contacts.CONTENT_URI, new JSONObject(call.args).getInt("limit")));
        method("search_contacts call name:text -> contacts:json[]", call -> {
            String name = new JSONObject(call.args).getString("name");
            read(call, Uri.withAppendedPath(Contacts.CONTENT_FILTER_URI, Uri.encode(name)), Integer.MAX_VALUE);
        });
        method("create_contact call given:text family:text phone:text? email:text? -> id:text", this::create);
        method("delete_contact call id:text -> nothing", call -> {
            if (!may(call, Manifest.permission.WRITE_CONTACTS)) {
                return;
            }
            // An id is a number here. Anything else is the id of nobody.
            String id = new JSONObject(call.args).getString("id");
            if (id.matches("[0-9]{1,18}") && resolver().delete(ContentUris.withAppendedId(Contacts.CONTENT_URI, Long.parseLong(id)), null, null) > 0) {
                call.pass();
            } else {
                call.fail("not_found", "there is no such contact");
            }
        });
        missing("pick_contact call -> contact:json", "the runner does not hand the answer of another activity to a plugin yet");
    }

    private ContentResolver resolver() {
        return context().getContentResolver();
    }

    private boolean may(Call call, String permission) {
        if (context().checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED) {
            return true;
        }
        call.blocked("permission", "the app may not use the contacts");
        return false;
    }

    private void read(Call call, Uri from, int limit) throws JSONException {
        if (!may(call, Manifest.permission.READ_CONTACTS)) {
            return;
        }
        JSONArray found = new JSONArray();
        String[] columns = {Contacts._ID};
        try (Cursor contacts = resolver().query(from, columns, null, null, Contacts.DISPLAY_NAME_PRIMARY)) {
            while (contacts != null && found.length() < limit && contacts.moveToNext()) {
                found.put(contact(contacts.getLong(0)));
            }
        }
        call.pass(new JSONObject().put("contacts", found).toString());
    }

    private JSONObject contact(long id) throws JSONException {
        JSONArray phones = new JSONArray();
        JSONArray emails = new JSONArray();
        JSONObject contact = new JSONObject().put("id", String.valueOf(id)).put("given", "").put("family", "").put("phones", phones).put("emails", emails);
        String[] columns = {Data.MIMETYPE, Data.DATA1, StructuredName.GIVEN_NAME, StructuredName.FAMILY_NAME};
        try (Cursor data = resolver().query(Data.CONTENT_URI, columns, Data.CONTACT_ID + " = ?", new String[] {String.valueOf(id)}, null)) {
            while (data != null && data.moveToNext()) {
                switch (data.getString(0)) {
                    case Phone.CONTENT_ITEM_TYPE:
                        phones.put(data.getString(1));
                        break;
                    case Email.CONTENT_ITEM_TYPE:
                        emails.put(data.getString(1));
                        break;
                    case StructuredName.CONTENT_ITEM_TYPE:
                        contact.put("given", data.isNull(2) ? "" : data.getString(2)).put("family", data.isNull(3) ? "" : data.getString(3));
                        break;
                    default:
                }
            }
        }
        return contact;
    }

    private void create(Call call) throws Exception {
        if (!may(call, Manifest.permission.WRITE_CONTACTS)) {
            return;
        }
        JSONObject args = new JSONObject(call.args);
        ArrayList<ContentProviderOperation> work = new ArrayList<>();
        // Android would join it to somebody of the same name who is there already. The id would then be that person's, and who deletes
        // what was made here would delete them.
        work.add(ContentProviderOperation.newInsert(RawContacts.CONTENT_URI).withValue(RawContacts.ACCOUNT_TYPE, null)
                .withValue(RawContacts.ACCOUNT_NAME, null).withValue(RawContacts.AGGREGATION_MODE, RawContacts.AGGREGATION_MODE_DISABLED).build());
        work.add(row(StructuredName.CONTENT_ITEM_TYPE).withValue(StructuredName.GIVEN_NAME, args.getString("given"))
                .withValue(StructuredName.FAMILY_NAME, args.getString("family")).build());
        if (!args.isNull("phone")) {
            work.add(row(Phone.CONTENT_ITEM_TYPE).withValue(Phone.NUMBER, args.getString("phone")).withValue(Phone.TYPE, Phone.TYPE_MOBILE).build());
        }
        if (!args.isNull("email")) {
            work.add(row(Email.CONTENT_ITEM_TYPE).withValue(Email.ADDRESS, args.getString("email")).withValue(Email.TYPE, Email.TYPE_HOME).build());
        }
        ContentProviderResult[] made = resolver().applyBatch(ContactsContract.AUTHORITY, work);
        String[] columns = {RawContacts.CONTACT_ID};
        try (Cursor raw = resolver().query(made[0].uri, columns, null, null, null)) {
            if (raw != null && raw.moveToFirst()) {
                call.pass(new JSONObject().put("id", String.valueOf(raw.getLong(0))).toString());
                return;
            }
        }
        call.inconclusive("no_id", "the contact was written, and the phone does not say which it is");
    }

    private static ContentProviderOperation.Builder row(String type) {
        return ContentProviderOperation.newInsert(Data.CONTENT_URI).withValueBackReference(Data.RAW_CONTACT_ID, 0).withValue(Data.MIMETYPE, type);
    }
}
