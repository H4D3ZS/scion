//! Runs `ScionNet.java` on a desktop JVM against a local server: its WebSocket client, and how a request ends that
//! got no answer. The connections are the JDK's, not Android's.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn find_jdk_bin(tool: &str) -> Option<PathBuf> {
    if let Ok(home) = std::env::var("JAVA_HOME") {
        let p = Path::new(&home).join("bin").join(tool);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        let jvms = Path::new(&home).join("Library/Java/JavaVirtualMachines");
        if let Ok(entries) = fs::read_dir(jvms) {
            let mut candidates: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path().join("Contents/Home/bin").join(tool))
                .filter(|p| p.is_file())
                .collect();
            candidates.sort();
            if let Some(p) = candidates.pop() {
                return Some(p);
            }
        }
    }
    let output = Command::new("which").arg(tool).output().ok()?;
    let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (output.status.success() && !path.is_empty()).then(|| PathBuf::from(path))
}

const HARNESS: &str = r#"
package dev.scion.runner;

import java.io.ByteArrayOutputStream;
import java.io.DataInputStream;
import java.io.IOException;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.InetAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.net.SocketTimeoutException;
import java.net.URL;
import java.net.URLConnection;
import java.net.URLStreamHandler;
import java.nio.charset.StandardCharsets;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.TimeUnit;

public final class NetJvmHarness {
    static final LinkedBlockingQueue<String> EVENTS = new LinkedBlockingQueue<>();

    static void check(boolean cond, String msg) {
        if (!cond) throw new AssertionError(msg);
    }

    static String line(DataInputStream in) throws Exception {
        StringBuilder sb = new StringBuilder();
        for (int c = in.read(); c != '\n'; c = in.read()) {
            check(c >= 0, "request ended early");
            if (c != '\r') sb.append((char) c);
        }
        return sb.toString();
    }

    static void event(String want) throws Exception {
        String got = EVENTS.poll(60, TimeUnit.SECONDS);
        check(want.equals(got), "expected event " + want + ", got " + got);
    }

    static Socket accept(ServerSocket server, long id) throws Exception {
        return accept(server, id, new byte[0]);
    }

    /** Opens socket {@code id}; {@code first} follows the handshake reply in the same write. */
    static Socket accept(ServerSocket server, long id, byte[] first) throws Exception {
        ScionNet.wsOpen(id, "ws://127.0.0.1:" + server.getLocalPort() + "/",
                new String[] {"Authorization", "Bearer t" + id, "X-Empty", ""});
        Socket s = server.accept();
        s.setSoTimeout(10_000);
        DataInputStream in = new DataInputStream(s.getInputStream());
        String key = null;
        boolean authorized = false;
        boolean empty = false;
        for (String l = line(in); !l.isEmpty(); l = line(in)) {
            if (l.startsWith("Sec-WebSocket-Key: ")) key = l.substring(19);
            authorized |= l.equals("Authorization: Bearer t" + id);
            empty |= l.equals("X-Empty: ");
        }
        check(authorized && empty, "the handshake carries the app's headers");
        check(EVENTS.isEmpty(), "nothing is reported before the handshake ends: " + EVENTS);
        ByteArrayOutputStream reply = new ByteArrayOutputStream();
        reply.write(("HTTP/1.1 101 Switching Protocols\r\nSec-WebSocket-Accept: "
                + ScionNet.expectedAccept(key) + "\r\n\r\n").getBytes(StandardCharsets.UTF_8));
        reply.write(first);
        s.getOutputStream().write(reply.toByteArray());
        s.getOutputStream().flush();
        event(id + ":4");
        return s;
    }

    /** One client frame as "opcode:payload" (a close frame shows its code), or "eof". */
    static String frame(DataInputStream in) throws Exception {
        int b0 = in.read();
        if (b0 < 0) return "eof";
        int len = in.readUnsignedByte() & 0x7f;
        if (len == 126) len = in.readUnsignedShort();
        else if (len == 127) len = (int) in.readLong();
        byte[] mask = new byte[4];
        in.readFully(mask);
        byte[] data = new byte[len];
        in.readFully(data);
        for (int i = 0; i < len; i++) data[i] ^= mask[i & 3];
        int op = b0 & 0x0f;
        if (op == 8) return "8:" + (((data[0] & 0xff) << 8) | (data[1] & 0xff));
        return op + ":" + new String(data, StandardCharsets.UTF_8);
    }

    static void expect(DataInputStream in, String want) throws Exception {
        String got = frame(in);
        check(want.equals(got), "expected " + want + ", got " + got);
    }

    static void request(long id, String url, byte[] body) {
        ScionNet.start(id, "POST", url + "?ticket=s3cret", new String[0], body, 10_000, false);
    }

    /** A server that was never reached is told apart from one that may have the request. */
    static void requests() throws Exception {
        byte[] body = "pay".getBytes(StandardCharsets.UTF_8);
        int port;
        try (ServerSocket server = new ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))) {
            port = server.getLocalPort();
            request(10, "http://127.0.0.1:" + port + "/", body);
            try (Socket s = server.accept()) {
                DataInputStream in = new DataInputStream(s.getInputStream());
                while (!line(in).isEmpty()) {}
                in.readFully(new byte[body.length]);
                s.getOutputStream().write("HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n".getBytes(StandardCharsets.UTF_8));
            }
            event("10:200:-1");

            request(11, "http://127.0.0.1:" + port + "/", body);
            try (Socket s = server.accept()) {
                DataInputStream in = new DataInputStream(s.getInputStream());
                while (!line(in).isEmpty()) {}
                in.readFully(new byte[body.length]);
            }
            event("11:0:" + ScionNet.ERR_TRANSPORT);
        }
        request(12, "http://127.0.0.1:" + port + "/", body);
        event("12:0:" + ScionNet.ERR_UNREACHABLE);
        request(13, "nothing", body);
        event("13:0:" + ScionNet.ERR_UNSUPPORTED + ":not a valid URL");
        request(14, "file:///tmp/x", body);
        event("14:0:" + ScionNet.ERR_UNSUPPORTED + ":file: not http or https");
    }

    /** A request that is cancelled before there is a connection sends nothing and reports nothing. */
    static void cancelledWhileConnecting() throws Exception {
        CountDownLatch connecting = new CountDownLatch(1);
        CountDownLatch cancelled = new CountDownLatch(1);
        CountDownLatch over = new CountDownLatch(1);
        LinkedBlockingQueue<String> sent = new LinkedBlockingQueue<>();
        // The last test, since this replaces the connections of every request in the process.
        URL.setURLStreamHandlerFactory(protocol -> !"http".equals(protocol) ? null : new URLStreamHandler() {
            @Override protected URLConnection openConnection(URL u) {
                return new HttpURLConnection(u) {
                    @Override public void connect() throws IOException {
                        connecting.countDown();
                        try {
                            cancelled.await();
                        } catch (InterruptedException e) {
                            throw new IOException(e);
                        }
                    }
                    @Override public OutputStream getOutputStream() {
                        sent.add("body");
                        return new ByteArrayOutputStream();
                    }
                    @Override public int getResponseCode() {
                        sent.add("request");
                        return 200;
                    }
                    /** By {@code cancel}, and again at the end. */
                    @Override public void disconnect() {
                        if (cancelled.getCount() == 0) over.countDown();
                    }
                    @Override public boolean usingProxy() { return false; }
                };
            }
        });
        request(15, "http://slow.example/", new byte[] {1});
        check(connecting.await(60, TimeUnit.SECONDS), "it never connects");
        ScionNet.cancel(15);
        cancelled.countDown();
        check(over.await(60, TimeUnit.SECONDS), "it never ends");
        check(sent.isEmpty(), "a cancelled request was sent: " + sent);
        check(EVENTS.isEmpty(), "a cancelled request reported: " + EVENTS);
    }

    public static void main(String[] args) throws Exception {
        ScionNet.sink = new ScionNet.Sink() {
            @Override public void chunk(long id, byte[] data) {}
            @Override public void done(long id, int status, String[] headers, byte[] body, int error, String message) {
                if (String.valueOf(message).contains("s3cret")) message = "a message with the query in it";
                EVENTS.add(id + ":" + status + ":" + error + (error == ScionNet.ERR_UNSUPPORTED ? ":" + message : ""));
            }
            @Override public void ws(long id, int kind, byte[] data, String reason) { EVENTS.add(id + ":" + kind); }
        };
        try (ServerSocket server = new ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))) {
            // Messages keep their order, and the close frame comes after all of them.
            Socket s = accept(server, 1);
            DataInputStream in = new DataInputStream(s.getInputStream());
            for (int i = 0; i < 200; i++) {
                ScionNet.wsSend(1, true, ("m" + i).getBytes(StandardCharsets.UTF_8));
                if (i == 0) expect(in, "1:m0");
            }
            ScionNet.wsClose(1);
            for (int i = 1; i < 200; i++) expect(in, "1:m" + i);
            expect(in, "8:1000");
            expect(in, "eof");
            s.close();

            // Pings and a close from the peer are answered before the socket closes.
            s = accept(server, 2);
            in = new DataInputStream(s.getInputStream());
            OutputStream out = s.getOutputStream();
            out.write(new byte[] {(byte) 0x89, 2, 'h', 'i'});
            out.write(new byte[] {(byte) 0x88, 2, 0x03, (byte) 0xE9});
            out.flush();
            expect(in, "10:hi");
            expect(in, "8:1001");
            expect(in, "eof");
            event("2:2");
            s.close();

            // A peer that does not read never blocks the caller.
            s = accept(server, 3);
            ScionNet.wsSend(3, true, "first".getBytes(StandardCharsets.UTF_8));
            in = new DataInputStream(s.getInputStream());
            expect(in, "1:first");
            byte[] payload = new byte[1 << 20];
            Thread caller = new Thread(() -> {
                for (int i = 0; i < 32; i++) ScionNet.wsSend(3, false, payload);
                ScionNet.wsClose(3);
            });
            caller.setDaemon(true);
            caller.start();
            caller.join(60_000);
            check(!caller.isAlive(), "wsSend or wsClose waited for the peer");
            s.close();
            check(EVENTS.isEmpty(), "a socket the app closed reports nothing: " + EVENTS);

            // A message that arrives together with the handshake reply comes after the open event.
            s = accept(server, 4, new byte[] {(byte) 0x81, 2, 'h', 'i'});
            event("4:0");
            ScionNet.wsClose(4);
            s.close();

            // A line break in a header would smuggle in another one: nothing is sent.
            String url = "ws://127.0.0.1:" + server.getLocalPort() + "/";
            ScionNet.wsOpen(5, url, new String[] {"X-Token", "a\r\nX-Admin: 1"});
            event("5:3");
            ScionNet.wsOpen(6, url, new String[] {"X-Token\nX-Admin", "1"});
            event("6:3");
            server.setSoTimeout(200);
            try {
                server.accept();
                check(false, "a refused header still opened a connection");
            } catch (SocketTimeoutException expected) {
            }

            // A refused handshake is reported, never opened, and closes the connection.
            server.setSoTimeout(10_000);
            ScionNet.wsOpen(7, url, new String[0]);
            s = server.accept();
            s.setSoTimeout(10_000);
            in = new DataInputStream(s.getInputStream());
            while (!line(in).isEmpty()) {}
            s.getOutputStream().write("HTTP/1.1 403 Forbidden\r\n\r\n".getBytes(StandardCharsets.UTF_8));
            s.getOutputStream().flush();
            event("7:3");
            check(in.read() < 0, "a refused socket is closed");
            s.close();
        }
        requests();
        cancelledWhileConnecting();
        System.exit(0);
    }
}
"#;

#[test]
fn sockets_keep_their_order_and_a_request_without_an_answer_says_whether_it_left() {
    let (Some(javac), Some(java)) = (find_jdk_bin("javac"), find_jdk_bin("java")) else {
        assert!(
            std::env::var_os("SCION_REQUIRE_JVM").is_none(),
            "SCION_REQUIRE_JVM is set and no JDK was found. This check runs the runner's own Java \
             against Rust; skipping it reports `ok` while proving nothing. Point JAVA_HOME at a \
             working JDK -- a JDK that crashes is a failure, not a skip."
        );
        eprintln!("skipping JVM net test: no JDK found (SCION_REQUIRE_JVM=1 makes this a failure)");
        return;
    };
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../templates/android-runner/src/dev/scion/runner/ScionNet.java");
    let work = std::env::temp_dir().join(format!("scion-net-jvm-{}", std::process::id()));
    let _ = fs::remove_dir_all(&work);
    let classes = work.join("classes");
    fs::create_dir_all(&classes).unwrap();
    let harness = work.join("NetJvmHarness.java");
    fs::write(&harness, HARNESS).unwrap();

    let compile = Command::new(&javac)
        .args(["--release", "11", "-d"])
        .arg(&classes)
        .arg(&source)
        .arg(&harness)
        .output()
        .expect("invoke javac");
    assert!(
        compile.status.success(),
        "javac failed:\n{}",
        String::from_utf8_lossy(&compile.stderr)
    );

    let run = Command::new(&java)
        .arg("-cp")
        .arg(&classes)
        .arg("dev.scion.runner.NetJvmHarness")
        .output()
        .expect("invoke java");
    let _ = fs::remove_dir_all(&work);
    assert!(
        run.status.success(),
        "harness failed:\n{}",
        String::from_utf8_lossy(&run.stderr)
    );
}
