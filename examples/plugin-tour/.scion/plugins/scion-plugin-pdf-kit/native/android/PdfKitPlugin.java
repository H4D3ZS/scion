// Android half of the `pdf-kit` plugin. `scion plugin add pdf-kit` writes it, and every Scion build of the app compiles it.
//
// A page is counted from 0. The parameters of the `document` view are a JSON object with `path`, and `page` if it
// should open somewhere else than at the beginning.
//
// Do not change a line of the table here alone: the Rust half has the same one, from the plugin catalog.

package dev.scion.plugin.pdf_kit;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.graphics.pdf.PdfRenderer;
import android.net.Uri;
import android.os.Build;
import android.os.ParcelFileDescriptor;
import android.util.Base64;
import android.view.View;
import android.view.ViewGroup;
import android.widget.AbsListView;
import android.widget.BaseAdapter;
import android.widget.ImageView;
import android.widget.ListView;
import dev.scion.runner.ScionPlugin;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.IOException;
import java.util.Collections;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;
import org.json.JSONException;
import org.json.JSONObject;

public final class PdfKitPlugin extends ScionPlugin {
    private interface Read {
        void run(PdfRenderer document) throws Exception;
    }

    private static final Set<Call> WATCHERS = Collections.newSetFromMap(new ConcurrentHashMap<>());

    public PdfKitPlugin() {
        super("pdf-kit");
        method("page_count call path:text -> pages:int", call -> open(call, document -> call.pass("{\"pages\":" + document.getPageCount() + "}")));
        String text = "page_text call path:text page:int -> text:text";
        if (Build.VERSION.SDK_INT >= 35) {
            method(text, call -> page(call, page -> call.pass(new JSONObject().put("text", Text.of(page)).toString())));
        } else {
            missing(text, "needs Android 15");
        }
        method("render_page call path:text page:int width:int -> png:bytes width:int height:int", call -> {
            int width = Math.min(Math.max(new JSONObject(call.args).getInt("width"), 1), 8192);
            page(call, page -> {
                Bitmap drawn = picture(page, width);
                ByteArrayOutputStream png = new ByteArrayOutputStream();
                drawn.compress(Bitmap.CompressFormat.PNG, 100, png);
                call.pass(new JSONObject().put("png", Base64.encodeToString(png.toByteArray(), Base64.NO_WRAP))
                        .put("width", drawn.getWidth()).put("height", drawn.getHeight()).toString());
            });
        });
        method("watch_document stream -> page:int pages:int", call -> {
            WATCHERS.add(call);
            call.onStop(() -> {
                WATCHERS.remove(call);
                call.pass();
            });
        });
        view("document", new ViewMaker() {
            @Override
            public View make(Context context, String params) {
                Pages pages = new Pages(context);
                pages.show(params);
                return pages;
            }

            @Override
            public void update(View view, String params) {
                ((Pages) view).show(params);
            }

            @Override
            public void remove(View view) {
                ((Pages) view).close();
            }
        });
    }

    private static File file(String path) {
        return new File(path.startsWith("file:") ? String.valueOf(Uri.parse(path).getPath()) : path);
    }

    private static PdfRenderer read(String path) throws IOException {
        return new PdfRenderer(ParcelFileDescriptor.open(file(path), ParcelFileDescriptor.MODE_READ_ONLY));
    }

    private static void open(Call call, Read read) throws Exception {
        String path = new JSONObject(call.args).getString("path");
        PdfRenderer document;
        try {
            document = read(path);
        } catch (SecurityException e) {
            call.blocked("locked", "the document has a password");
            return;
        } catch (IOException e) {
            call.fail("no_document", "there is no PDF at " + path);
            return;
        }
        try {
            read.run(document);
        } finally {
            document.close();
        }
    }

    private interface ReadPage {
        void run(PdfRenderer.Page page) throws Exception;
    }

    private static void page(Call call, ReadPage read) throws Exception {
        int index = new JSONObject(call.args).getInt("page");
        open(call, document -> {
            if (index < 0 || index >= document.getPageCount()) {
                call.fail("no_page", "the document has " + document.getPageCount() + " pages, and none at " + index);
                return;
            }
            try (PdfRenderer.Page page = document.openPage(index)) {
                read.run(page);
            }
        });
    }

    private static Bitmap picture(PdfRenderer.Page page, int width) {
        int height = Math.max(Math.round((float) width * page.getHeight() / Math.max(page.getWidth(), 1)), 1);
        Bitmap drawn = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888);
        drawn.eraseColor(Color.WHITE);
        page.render(drawn, null, null, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY);
        return drawn;
    }

    /** What Android 15 added, in a class of its own that an older one never loads. */
    private static final class Text {
        static String of(PdfRenderer.Page page) {
            StringBuilder text = new StringBuilder();
            page.getTextContents().forEach(part -> text.append(part.getText()));
            return text.toString();
        }
    }

    /** The pages one below the other. Only those on screen are drawn. */
    private static final class Pages extends ListView {
        private PdfRenderer document;
        private String path = "";
        private int told = -1;

        Pages(Context context) {
            super(context);
            setOnScrollListener(new OnScrollListener() {
                @Override
                public void onScrollStateChanged(AbsListView view, int state) {}

                @Override
                public void onScroll(AbsListView view, int first, int visible, int total) {
                    if (total > 0 && first != told) {
                        told = first;
                        for (Call watcher : WATCHERS) {
                            watcher.event("{\"page\":" + first + ",\"pages\":" + total + "}");
                        }
                    }
                }
            });
        }

        void show(String params) {
            try {
                JSONObject wanted = new JSONObject(params);
                if (!path.equals(wanted.optString("path"))) {
                    close();
                    path = wanted.optString("path");
                    document = read(path);
                    setAdapter(new Drawn());
                }
                if (wanted.has("page")) {
                    setSelection(wanted.getInt("page"));
                }
            } catch (IOException | JSONException | SecurityException e) {
                android.util.Log.e("Scion", "pdf-kit shows nothing: " + e.getMessage());
            }
        }

        void close() {
            setAdapter(null);
            path = "";
            if (document != null) {
                document.close();
                document = null;
            }
        }

        private final class Drawn extends BaseAdapter {
            @Override
            public int getCount() {
                return document == null ? 0 : document.getPageCount();
            }

            @Override
            public Object getItem(int index) {
                return index;
            }

            @Override
            public long getItemId(int index) {
                return index;
            }

            @Override
            public View getView(int index, View reused, ViewGroup parent) {
                ImageView view = reused instanceof ImageView ? (ImageView) reused : new ImageView(getContext());
                view.setAdjustViewBounds(true);
                try (PdfRenderer.Page page = document.openPage(index)) {
                    view.setImageBitmap(picture(page, Math.max(parent.getWidth(), 1)));
                }
                return view;
            }
        }
    }
}
