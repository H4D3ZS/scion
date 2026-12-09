package dev.scion.runner;

import java.io.BufferedInputStream;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.InetSocketAddress;
import java.net.Socket;
import java.net.SocketTimeoutException;
import java.net.URI;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.security.SecureRandom;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

import javax.net.ssl.HttpsURLConnection;
import javax.net.ssl.SSLParameters;
import javax.net.ssl.SSLSocket;
import javax.net.ssl.SSLSocketFactory;

/**
 * The Android transport behind {@code scion::net}: {@link HttpURLConnection} for fetch and
 * Server-Sent Events (platform TLS, HTTP/2, the app's network security config), and a small
 * RFC 6455 client over the platform {@link SSLSocket} for WebSockets. Rust calls the static
 * methods on any thread; results go back through the {@code nativeOn*} callbacks, from worker
 * threads. A cancelled request or app-closed socket never calls back.
 */
public final class ScionNet {
    /** {@code NetError} kinds. */
    static final int ERR_UNSUPPORTED = 0, ERR_TRANSPORT = 1, ERR_TIMEOUT = 2;
    /** Socket event kinds. */
    static final int WS_TEXT = 0, WS_BINARY = 1, WS_CLOSED = 2, WS_FAILED = 3;

    /** Receives results; {@link #NATIVE} forwards them to Rust. Replaceable for JVM tests. */
    interface Sink {
        void chunk(long id, byte[] data);
        void done(long id, int status, String[] headers, byte[] body, int error, String message);
        void ws(long id, int kind, byte[] data, String reason);
    }

    static final Sink NATIVE = new Sink() {
        @Override public void chunk(long id, byte[] data) { nativeOnChunk(id, data); }
        @Override public void done(long id, int status, String[] headers, byte[] body, int error, String message) {
            nativeOnDone(id, status, headers, body, error, message);
        }
        @Override public void ws(long id, int kind, byte[] data, String reason) { nativeOnWsEvent(id, kind, data, reason); }
    };

    static volatile Sink sink = NATIVE;

    private static final ExecutorService POOL = Executors.newCachedThreadPool(r -> {
        Thread t = new Thread(r, "scion-net");
        t.setDaemon(true);
        return t;
    });
    private static final ConcurrentHashMap<Long, HttpURLConnection> CALLS = new ConcurrentHashMap<>();
    private static final ConcurrentHashMap<Long, WebSocket> SOCKETS = new ConcurrentHashMap<>();
    private static final SecureRandom RANDOM = new SecureRandom();

    private ScionNet() {}

    // ---------------------------------------------------------------------------------------
    // HTTP
    // ---------------------------------------------------------------------------------------

    /** Starts request {@code id}; {@code headers} alternate name, value. */
    public static void start(long id, String method, String url, String[] headers, byte[] body, int timeoutMs, boolean stream) {
        // Registered before the worker runs, so a cancel that comes first is never missed.
        CALLS.put(id, PENDING);
        POOL.execute(() -> run(id, method, url, headers, body, timeoutMs, stream));
    }

    /** Cancels request {@code id}: it will not call back. */
    public static void cancel(long id) {
        HttpURLConnection conn = CALLS.remove(id);
        if (conn != null && conn != PENDING) {
            conn.disconnect();
        }
    }

    /** Placeholder for a request whose connection is not open yet. */
    private static final HttpURLConnection PENDING = new HttpURLConnection(null) {
        @Override public void disconnect() {}
        @Override public boolean usingProxy() { return false; }
        @Override public void connect() {}
    };

    private static boolean live(long id) {
        return CALLS.containsKey(id);
    }

    private static void run(long id, String method, String url, String[] headers, byte[] body, int timeoutMs, boolean stream) {
        HttpURLConnection conn = null;
        try {
            URL u = new URL(url);
            String scheme = u.getProtocol();
            if (!"https".equals(scheme) && !"http".equals(scheme)) {
                finish(id, 0, null, null, ERR_UNSUPPORTED, url + ": not an http(s) URL");
                return;
            }
            conn = (HttpURLConnection) u.openConnection();
            // Cancelled while queued or opening: stop without calling back.
            if (!CALLS.replace(id, PENDING, conn)) {
                conn.disconnect();
                return;
            }
            conn.setRequestMethod(method);
            conn.setConnectTimeout(timeoutMs);
            conn.setReadTimeout(timeoutMs);
            conn.setUseCaches(false);
            conn.setInstanceFollowRedirects(true);
            for (int i = 0; i + 1 < headers.length; i += 2) {
                conn.addRequestProperty(headers[i], headers[i + 1]);
            }
            if (body.length > 0) {
                conn.setDoOutput(true);
                conn.setFixedLengthStreamingMode(body.length);
                try (OutputStream out = conn.getOutputStream()) {
                    out.write(body);
                }
            }
            int status = conn.getResponseCode();
            InputStream in = status >= 400 ? conn.getErrorStream() : conn.getInputStream();
            ByteArrayOutputStream collected = new ByteArrayOutputStream();
            if (in != null) {
                try (InputStream stream_ = in) {
                    byte[] buf = new byte[16 * 1024];
                    int n;
                    while ((n = stream_.read(buf)) != -1 && live(id)) {
                        if (stream) {
                            sink.chunk(id, java.util.Arrays.copyOf(buf, n));
                        } else {
                            collected.write(buf, 0, n);
                        }
                    }
                }
            }
            List<String> flat = new ArrayList<>();
            for (Map.Entry<String, List<String>> e : conn.getHeaderFields().entrySet()) {
                if (e.getKey() == null) continue; // the status line
                for (String v : e.getValue()) {
                    flat.add(e.getKey());
                    flat.add(v);
                }
            }
            finish(id, status, flat.toArray(new String[0]), collected.toByteArray(), -1, null);
        } catch (SocketTimeoutException e) {
            finish(id, 0, null, null, ERR_TIMEOUT, String.valueOf(e.getMessage()));
        } catch (IOException | RuntimeException e) {
            finish(id, 0, null, null, ERR_TRANSPORT, String.valueOf(e.getMessage()));
        } finally {
            CALLS.remove(id);
            if (conn != null) conn.disconnect();
        }
    }

    /** Reports {@code id} unless it was cancelled. */
    private static void finish(long id, int status, String[] headers, byte[] body, int error, String message) {
        if (CALLS.remove(id) != null) {
            sink.done(id, status, headers, body, error, message);
        }
    }

    // ---------------------------------------------------------------------------------------
    // WebSockets
    // ---------------------------------------------------------------------------------------

    /** Opens socket {@code id} to a {@code wss://} or {@code ws://} URL. */
    public static void wsOpen(long id, String url) {
        WebSocket ws = new WebSocket(id, url);
        SOCKETS.put(id, ws);
        POOL.execute(ws);
    }

    /** Sends on socket {@code id}. */
    public static void wsSend(long id, boolean text, byte[] data) {
        WebSocket ws = SOCKETS.get(id);
        if (ws != null) ws.send(text ? 0x1 : 0x2, data);
    }

    /** Closes socket {@code id}: no event follows. */
    public static void wsClose(long id) {
        WebSocket ws = SOCKETS.remove(id);
        if (ws != null) ws.close();
    }

    static final class WebSocket implements Runnable {
        private static final String GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
        private final long id;
        private final String url;
        private final List<Object[]> queued = new ArrayList<>();
        private Socket socket;
        private OutputStream out;
        private boolean closed;

        WebSocket(long id, String url) {
            this.id = id;
            this.url = url;
        }

        @Override public void run() {
            String failure;
            try {
                InputStream in = connect();
                failure = readLoop(in);
            } catch (IOException | RuntimeException e) {
                failure = String.valueOf(e.getMessage());
            }
            synchronized (this) {
                if (closed) return;
                closed = true;
                closeQuietly();
            }
            if (SOCKETS.remove(id) != null) {
                sink.ws(id, failure == null ? WS_CLOSED : WS_FAILED, null, failure);
            }
        }

        private InputStream connect() throws IOException {
            URI uri = URI.create(url);
            boolean secure = "wss".equals(uri.getScheme());
            if (!secure && !"ws".equals(uri.getScheme())) throw new IOException(url + ": not a ws(s) URL");
            String host = uri.getHost();
            int port = uri.getPort() != -1 ? uri.getPort() : (secure ? 443 : 80);
            Socket s;
            if (secure) {
                SSLSocket ssl = (SSLSocket) SSLSocketFactory.getDefault().createSocket(host, port);
                // Raw SSLSockets do not check the hostname on their own.
                SSLParameters params = ssl.getSSLParameters();
                params.setEndpointIdentificationAlgorithm("HTTPS");
                ssl.setSSLParameters(params);
                ssl.startHandshake();
                if (!HttpsURLConnection.getDefaultHostnameVerifier().verify(host, ssl.getSession())) {
                    ssl.close();
                    throw new IOException("certificate does not match " + host);
                }
                s = ssl;
            } else {
                s = new Socket();
                s.connect(new InetSocketAddress(host, port), 30_000);
            }
            byte[] nonce = new byte[16];
            RANDOM.nextBytes(nonce);
            String key = base64(nonce);
            String path = (uri.getRawPath() == null || uri.getRawPath().isEmpty() ? "/" : uri.getRawPath())
                    + (uri.getRawQuery() == null ? "" : "?" + uri.getRawQuery());
            String authority = uri.getPort() == -1 ? host : host + ":" + port;
            OutputStream o = s.getOutputStream();
            o.write(("GET " + path + " HTTP/1.1\r\nHost: " + authority + "\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
                    + "Sec-WebSocket-Key: " + key + "\r\nSec-WebSocket-Version: 13\r\n\r\n").getBytes(StandardCharsets.UTF_8));
            o.flush();
            InputStream in = new BufferedInputStream(s.getInputStream());
            String status = readLine(in);
            String[] parts = status.split(" ");
            if (parts.length < 2 || !"101".equals(parts[1])) throw new IOException("handshake refused: " + status);
            String accept = null;
            for (String line = readLine(in); !line.isEmpty(); line = readLine(in)) {
                int colon = line.indexOf(':');
                if (colon > 0 && line.substring(0, colon).trim().equalsIgnoreCase("Sec-WebSocket-Accept")) {
                    accept = line.substring(colon + 1).trim();
                }
            }
            if (!expectedAccept(key).equals(accept)) throw new IOException("bad Sec-WebSocket-Accept");
            synchronized (this) {
                if (closed) {
                    s.close();
                    throw new IOException("closed");
                }
                socket = s;
                out = o;
                for (Object[] m : queued) writeFrame((Integer) m[0], (byte[]) m[1]);
                queued.clear();
            }
            return in;
        }

        /** Reads frames until close; returns the failure, or null for a clean close. */
        private String readLoop(InputStream in) throws IOException {
            ByteArrayOutputStream partial = null;
            int partialOp = 0;
            while (true) {
                int b0 = in.read(), b1 = in.read();
                if (b0 < 0 || b1 < 0) return "connection lost";
                boolean fin = (b0 & 0x80) != 0;
                int op = b0 & 0x0f;
                long len = b1 & 0x7f;
                if (len == 126) len = (readByte(in) << 8) | readByte(in);
                else if (len == 127) {
                    len = 0;
                    for (int i = 0; i < 8; i++) len = (len << 8) | readByte(in);
                }
                if (len < 0 || len > (64 << 20)) return "frame too large";
                byte[] payload = readFully(in, (int) len);
                switch (op) {
                    case 0x8: {
                        int code = payload.length >= 2 ? ((payload[0] & 0xff) << 8) | (payload[1] & 0xff) : 1000;
                        synchronized (this) {
                            if (!closed) writeFrame(0x8, new byte[] {(byte) (code >> 8), (byte) code});
                        }
                        return code == 1000 || code == 1001 ? null : "closed with code " + code;
                    }
                    case 0x9:
                        synchronized (this) {
                            if (!closed) writeFrame(0xA, payload);
                        }
                        break;
                    case 0xA:
                        break;
                    case 0x0: case 0x1: case 0x2: {
                        if (op == 0x0) {
                            if (partial == null) return "unexpected continuation";
                            partial.write(payload);
                        } else {
                            partial = new ByteArrayOutputStream();
                            partial.write(payload);
                            partialOp = op;
                        }
                        if (fin) {
                            byte[] data = partial.toByteArray();
                            partial = null;
                            if (SOCKETS.containsKey(id)) sink.ws(id, partialOp == 0x1 ? WS_TEXT : WS_BINARY, data, null);
                        }
                        break;
                    }
                    default:
                        return "unknown opcode " + op;
                }
            }
        }

        synchronized void send(int opcode, byte[] data) {
            if (closed) return;
            if (out == null) {
                queued.add(new Object[] {opcode, data});
                return;
            }
            try {
                writeFrame(opcode, data);
            } catch (IOException e) {
                // The reader sees the broken connection and reports it.
                closeQuietly();
            }
        }

        synchronized void close() {
            if (closed) return;
            closed = true;
            if (out != null) {
                try {
                    writeFrame(0x8, new byte[] {0x03, (byte) 0xE8});
                } catch (IOException ignored) {
                }
            }
            closeQuietly();
        }

        private void closeQuietly() {
            try {
                if (socket != null) socket.close();
            } catch (IOException ignored) {
            }
        }

        /** One final, masked client frame. Callers hold the monitor. */
        private void writeFrame(int opcode, byte[] payload) throws IOException {
            ByteArrayOutputStream f = new ByteArrayOutputStream(payload.length + 14);
            f.write(0x80 | opcode);
            if (payload.length < 126) {
                f.write(0x80 | payload.length);
            } else if (payload.length <= 0xFFFF) {
                f.write(0x80 | 126);
                f.write(payload.length >> 8);
                f.write(payload.length);
            } else {
                f.write(0x80 | 127);
                for (int i = 7; i >= 0; i--) f.write((int) ((long) payload.length >> (8 * i)));
            }
            byte[] mask = new byte[4];
            RANDOM.nextBytes(mask);
            f.write(mask);
            for (int i = 0; i < payload.length; i++) f.write(payload[i] ^ mask[i & 3]);
            out.write(f.toByteArray());
            out.flush();
        }
    }

    static String expectedAccept(String key) {
        try {
            MessageDigest sha1 = MessageDigest.getInstance("SHA-1");
            return base64(sha1.digest((key + WebSocket.GUID).getBytes(StandardCharsets.US_ASCII)));
        } catch (java.security.NoSuchAlgorithmException e) {
            throw new IllegalStateException(e);
        }
    }

    private static final char[] B64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/".toCharArray();

    /** Standard padded base64 ({@code java.util.Base64} needs API 26). */
    static String base64(byte[] data) {
        StringBuilder sb = new StringBuilder((data.length + 2) / 3 * 4);
        for (int i = 0; i < data.length; i += 3) {
            int n = (data[i] & 0xff) << 16
                    | (i + 1 < data.length ? (data[i + 1] & 0xff) << 8 : 0)
                    | (i + 2 < data.length ? data[i + 2] & 0xff : 0);
            sb.append(B64[n >> 18 & 63]).append(B64[n >> 12 & 63])
                    .append(i + 1 < data.length ? B64[n >> 6 & 63] : '=')
                    .append(i + 2 < data.length ? B64[n & 63] : '=');
        }
        return sb.toString();
    }

    private static String readLine(InputStream in) throws IOException {
        ByteArrayOutputStream line = new ByteArrayOutputStream();
        for (int c = in.read(); c != '\n'; c = in.read()) {
            if (c < 0) throw new IOException("connection closed during handshake");
            if (c != '\r') line.write(c);
            if (line.size() > 8192) throw new IOException("handshake line too long");
        }
        return line.toString("UTF-8");
    }

    private static int readByte(InputStream in) throws IOException {
        int b = in.read();
        if (b < 0) throw new IOException("connection lost");
        return b;
    }

    private static byte[] readFully(InputStream in, int len) throws IOException {
        byte[] buf = new byte[len];
        for (int off = 0; off < len; ) {
            int n = in.read(buf, off, len - off);
            if (n < 0) throw new IOException("connection lost");
            off += n;
        }
        return buf;
    }

    static native void nativeOnChunk(long id, byte[] data);
    static native void nativeOnDone(long id, int status, String[] headers, byte[] body, int error, String message);
    static native void nativeOnWsEvent(long id, int kind, byte[] data, String reason);
}
