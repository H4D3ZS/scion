//! Cross-language Rust -> JVM roundtrip and malformed-buffer guard tests for
//! `scion_android::wire` and `templates/android-runner/src/dev/scion/runner/ScionWireDecoder.java`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use scion_android::pack::{PackedBatch, StringInterner};
use scion_android::wire::{HEADER_BYTES, encode_frame};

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
    if output.status.success() {
        let s = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if !s.is_empty() {
            return Some(PathBuf::from(s));
        }
    }
    None
}

#[test]
fn jvm_wire_decoder_roundtrips_rust_frames_and_rejects_malformed_buffers() {
    let Some(javac) = find_jdk_bin("javac") else {
        assert!(
            std::env::var_os("SCION_REQUIRE_JVM").is_none(),
            "SCION_REQUIRE_JVM is set and no JDK was found. This check runs the runner's own Java \
             against Rust; skipping it reports `ok` while proving nothing. Point JAVA_HOME at a \
             working JDK -- a JDK that crashes is a failure, not a skip."
        );
        eprintln!("skipping JVM wire test: javac not found (SCION_REQUIRE_JVM=1 makes this a failure)");
        return;
    };
    let Some(java) = find_jdk_bin("java") else {
        assert!(
            std::env::var_os("SCION_REQUIRE_JVM").is_none(),
            "SCION_REQUIRE_JVM is set and no JDK was found. This check runs the runner's own Java \
             against Rust; skipping it reports `ok` while proving nothing. Point JAVA_HOME at a \
             working JDK -- a JDK that crashes is a failure, not a skip."
        );
        eprintln!("skipping JVM wire test: java not found (SCION_REQUIRE_JVM=1 makes this a failure)");
        return;
    };

    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let decoder_src = repo_root
        .join("templates/android-runner/src/dev/scion/runner/ScionWireDecoder.java");
    assert!(decoder_src.is_file(), "missing {}", decoder_src.display());

    let work = std::env::temp_dir().join(format!("scion-wire-jvm-{}", std::process::id()));
    let _ = fs::remove_dir_all(&work);
    let classes = work.join("classes");
    let fixtures = work.join("fixtures");
    fs::create_dir_all(&classes).unwrap();
    fs::create_dir_all(&fixtures).unwrap();

    // Frame 1: new strings (including duplicate "Hello" in the same frame & UTF-8) + blobs.
    let batch1 = PackedBatch {
        opcodes: vec![1, 2, -3, i32::MAX, i32::MIN, 0],
        floats: vec![0.0, 1.5, -2.25, std::f32::consts::PI, f32::MAX],
        strings: vec![
            "Hello".to_string(),
            "wörld 🚀".to_string(),
            "Hello".to_string(),
            String::new(),
        ],
        blobs: vec![vec![1, 2, 3, 255], Vec::new()],
        pictures: Vec::new(),
    };
    let mut interner = StringInterner::new();
    let ids1 = interner.encode_table(&batch1.strings);
    let mut frame1 = Vec::new();
    encode_frame(&batch1, &ids1, &mut frame1);
    fs::write(fixtures.join("frame1.bin"), &frame1).unwrap();

    // Frame 2: all cached strings from Frame 1 + one new string, no blobs.
    let batch2 = PackedBatch {
        opcodes: vec![7, 8],
        floats: vec![42.0],
        strings: vec!["wörld 🚀".to_string(), "Hello".to_string(), "third".to_string()],
        blobs: Vec::new(),
        pictures: Vec::new(),
    };
    let ids2 = interner.encode_table(&batch2.strings);
    let mut frame2 = Vec::new();
    encode_frame(&batch2, &ids2, &mut frame2);
    fs::write(fixtures.join("frame2.bin"), &frame2).unwrap();

    // Frame 3: empty batch (bare header).
    let mut frame3 = Vec::new();
    encode_frame(&PackedBatch::default(), &[], &mut frame3);
    fs::write(fixtures.join("frame3.bin"), &frame3).unwrap();

    // Frame 4: simulates StringInterner::reset() reusing id 0 with a new string + same-frame ref.
    let batch4 = PackedBatch {
        opcodes: vec![9],
        floats: vec![],
        strings: vec!["replaced".to_string(), "replaced".to_string()],
        blobs: Vec::new(),
        pictures: Vec::new(),
    };
    let mut fresh_interner = StringInterner::new();
    let ids4 = fresh_interner.encode_table(&batch4.strings);
    let mut frame4 = Vec::new();
    encode_frame(&batch4, &ids4, &mut frame4);
    fs::write(fixtures.join("frame4.bin"), &frame4).unwrap();

    // Malformed fixtures matching wire.rs tests.
    let mut bad_magic = frame1.clone();
    bad_magic[0] = b'X';
    fs::write(fixtures.join("bad_magic.bin"), &bad_magic).unwrap();

    let mut bad_version = frame1.clone();
    bad_version[4] = 9;
    fs::write(fixtures.join("bad_version.bin"), &bad_version).unwrap();

    let mut huge_ops = frame1.clone();
    huge_ops[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
    fs::write(fixtures.join("bad_huge_ops.bin"), &huge_ops).unwrap();

    let mut huge_strings = frame1.clone();
    huge_strings[16..20].copy_from_slice(&1_000_000u32.to_le_bytes());
    fs::write(fixtures.join("bad_huge_strings.bin"), &huge_strings).unwrap();

    let string_len_at = HEADER_BYTES + batch1.opcodes.len() * 4 + batch1.floats.len() * 4 + 4;
    let mut long_string = frame1.clone();
    long_string[string_len_at..string_len_at + 4].copy_from_slice(&5_000u32.to_le_bytes());
    fs::write(fixtures.join("bad_long_string.bin"), &long_string).unwrap();

    let mut bad_utf8 = frame1.clone();
    bad_utf8[string_len_at + 4] = 0xFF;
    fs::write(fixtures.join("bad_utf8.bin"), &bad_utf8).unwrap();

    let mut trailing = frame1.clone();
    trailing.push(0);
    fs::write(fixtures.join("bad_trailing.bin"), &trailing).unwrap();

    let harness_src = work.join("WireJvmHarness.java");
    fs::write(
        &harness_src,
        r#"
import dev.scion.runner.ScionWireDecoder;
import java.nio.ByteBuffer;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Arrays;

public final class WireJvmHarness {
    private static ByteBuffer direct(byte[] bytes) {
        ByteBuffer buf = ByteBuffer.allocateDirect(Math.max(1, bytes.length));
        buf.put(bytes);
        buf.flip();
        return buf;
    }

    private static void check(boolean cond, String msg) {
        if (!cond) {
            throw new AssertionError(msg);
        }
    }

    private static void expectReject(ScionWireDecoder dec, ByteBuffer buf, int len, String label) {
        try {
            dec.decode(buf, len);
        } catch (IllegalArgumentException expected) {
            return;
        }
        throw new AssertionError("expected IllegalArgumentException for " + label);
    }

    public static void main(String[] args) throws Exception {
        Path dir = Path.of(args[0]);
        ScionWireDecoder dec = new ScionWireDecoder();

        // 1. Frame 1 roundtrip
        byte[] b1 = Files.readAllBytes(dir.resolve("frame1.bin"));
        ScionWireDecoder.DecodedFrame f1 = dec.decode(direct(b1), b1.length);
        check(f1.opcodeCount == 6, "f1 opcodeCount");
        check(Arrays.equals(Arrays.copyOf(f1.opcodes, f1.opcodeCount),
                new int[]{1, 2, -3, Integer.MAX_VALUE, Integer.MIN_VALUE, 0}), "f1 opcodes");
        check(f1.floatCount == 5, "f1 floatCount");
        check(f1.floats[0] == 0.0f && f1.floats[1] == 1.5f && f1.floats[2] == -2.25f
                && Math.abs(f1.floats[3] - 3.1415927f) < 1e-6f
                && f1.floats[4] == Float.MAX_VALUE, "f1 floats");
        check(f1.stringCount == 4, "f1 stringCount");
        check("Hello".equals(f1.strings[0]), "f1 s0=" + f1.strings[0]);
        check("wörld \uD83D\uDE80".equals(f1.strings[1]), "f1 s1=" + f1.strings[1]);
        check("Hello".equals(f1.strings[2]), "f1 s2 same-frame intern=" + f1.strings[2]);
        check("".equals(f1.strings[3]), "f1 s3 empty");
        check(f1.blobCount == 2, "f1 blobCount");
        check(Arrays.equals(f1.blobs[0], new byte[]{1, 2, 3, (byte) 255}), "f1 blob0");
        check(f1.blobs[1].length == 0, "f1 blob1 empty");

        // 2. Malformed frames must reject and must not poison intern cache!
        expectReject(dec, null, 24, "null buffer");
        expectReject(dec, direct(b1), b1.length + 1, "length > capacity");
        for (int cut = 0; cut < b1.length; cut++) {
            expectReject(dec, direct(Arrays.copyOf(b1, cut)), cut, "cut=" + cut);
        }
        for (String name : new String[]{
            "bad_magic.bin", "bad_version.bin", "bad_huge_ops.bin",
            "bad_huge_strings.bin", "bad_long_string.bin", "bad_utf8.bin", "bad_trailing.bin"
        }) {
            byte[] bad = Files.readAllBytes(dir.resolve(name));
            expectReject(dec, direct(bad), bad.length, name);
        }

        // 3. Frame 2 uses cached strings from Frame 1 (proving malformed frames did not poison cache)
        byte[] b2 = Files.readAllBytes(dir.resolve("frame2.bin"));
        ScionWireDecoder.DecodedFrame f2 = dec.decode(direct(b2), b2.length);
        check(f2.opcodeCount == 2 && f2.opcodes[0] == 7 && f2.opcodes[1] == 8, "f2 opcodes");
        check(f2.floatCount == 1 && f2.floats[0] == 42.0f, "f2 floats");
        check(f2.stringCount == 3, "f2 stringCount");
        check("wörld \uD83D\uDE80".equals(f2.strings[0]), "f2 cached s0");
        check("Hello".equals(f2.strings[1]), "f2 cached s1");
        check("third".equals(f2.strings[2]), "f2 new s2");
        check(f2.blobCount == 0, "f2 blobCount");

        // 4. Frame 3 empty batch
        byte[] b3 = Files.readAllBytes(dir.resolve("frame3.bin"));
        ScionWireDecoder.DecodedFrame f3 = dec.decode(direct(b3), b3.length);
        check(f3.opcodeCount == 0 && f3.floatCount == 0 && f3.stringCount == 0 && f3.blobCount == 0,
                "f3 empty");

        // 5. Frame 4 interner reset reusing id 0 in same frame
        byte[] b4 = Files.readAllBytes(dir.resolve("frame4.bin"));
        ScionWireDecoder.DecodedFrame f4 = dec.decode(direct(b4), b4.length);
        check(f4.stringCount == 2, "f4 stringCount");
        check("replaced".equals(f4.strings[0]) && "replaced".equals(f4.strings[1]),
                "f4 reset id 0=" + f4.strings[0] + "," + f4.strings[1]);
    }
}
"#,
    )
    .unwrap();

    let compile = Command::new(&javac)
        .args(["--release", "11", "-d"])
        .arg(&classes)
        .arg(&decoder_src)
        .arg(&harness_src)
        .output()
        .expect("invoke javac");
    assert!(
        compile.status.success(),
        "javac failed:\n{}\n{}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );

    let run = Command::new(&java)
        .arg("-cp")
        .arg(&classes)
        .arg("WireJvmHarness")
        .arg(&fixtures)
        .output()
        .expect("invoke java");
    let _ = fs::remove_dir_all(&work);
    assert!(
        run.status.success(),
        "JVM wire harness failed:\n{}\n{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
}
