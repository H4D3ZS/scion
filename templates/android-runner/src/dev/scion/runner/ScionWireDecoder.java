package dev.scion.runner;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.CharBuffer;
import java.nio.charset.CharacterCodingException;
import java.nio.charset.CharsetDecoder;
import java.nio.charset.CodingErrorAction;
import java.nio.charset.StandardCharsets;
import java.util.HashMap;

/**
 * Decodes the little-endian binary frame protocol produced by {@code scion_android::wire}
 * ({@code ScionViewMounter.applyFrame(ByteBuffer, int)}).
 *
 * <p>Pure standard Java (no {@code android.*} imports) so the exact production decoder is tested
 * on the host JVM against Rust-encoded and malformed frames.
 *
 * <pre>
 * u32 magic "SCNW"   u16 version = 1   u16 flags = 0
 * u32 opcode_count   u32 float_count   u32 string_count   u32 blob_count
 * i32 opcodes[opcode_count]
 * f32 floats[float_count]
 * string_count x { i32 id ; if id >= 0: u32 byte_len, utf8[byte_len] }
 * blob_count   x { u32 byte_len, bytes[byte_len] }
 * </pre>
 */
public final class ScionWireDecoder {
    /** {@code "SCNW"} as a little-endian 32-bit integer. */
    public static final int MAGIC = 0x574E4353;
    /** Protocol version supported by this decoder. */
    public static final int VERSION = 1;
    /** Fixed header size in bytes. */
    public static final int HEADER_BYTES = 24;

    private static final int FAST_STRING_TABLE_LIMIT = 65536;
    private static final byte[][] EMPTY_BLOBS = new byte[0][];

    /**
     * Decoded frame payload owned by the decoder and reused across frames to avoid per-frame
     * primitive array allocations. Valid until the next call to {@link #decode}.
     */
    public static final class DecodedFrame {
        public int[] opcodes = new int[0];
        public int opcodeCount;
        public float[] floats = new float[0];
        public int floatCount;
        public String[] strings = new String[0];
        public int stringCount;
        public byte[][] blobs = EMPTY_BLOBS;
        public int blobCount;
    }

    private final DecodedFrame frame = new DecodedFrame();
    private final CharsetDecoder utf8 =
            StandardCharsets.UTF_8
                    .newDecoder()
                    .onMalformedInput(CodingErrorAction.REPORT)
                    .onUnmappableCharacter(CodingErrorAction.REPORT);

    /** Fast O(1) dense string intern table for sequential ids; overflow falls back to a map. */
    private String[] fastIntern = new String[256];
    private int maxFastId = -1;
    private final HashMap<Integer, String> overflowIntern = new HashMap<>();

    private byte[] utf8Scratch = new byte[256];
    private int[] pendingIds = new int[32];
    private int[] pendingSlots = new int[32];
    private int prevStringCount;
    private int prevBlobCount;

    /**
     * Validates and decodes {@code length} bytes from {@code buffer} (starting at offset 0) into
     * the reusable {@link DecodedFrame}. Every malformed shape throws
     * {@link IllegalArgumentException} without mutating the intern cache or throwing an
     * out-of-bounds / out-of-memory error.
     */
    public DecodedFrame decode(ByteBuffer buffer, int length) {
        if (buffer == null) {
            throw new IllegalArgumentException("null frame buffer");
        }
        if (length < HEADER_BYTES || length > buffer.capacity()) {
            throw new IllegalArgumentException(
                    "frame truncated: length " + length + ", capacity " + buffer.capacity());
        }

        // Duplicate to avoid mutating the caller's byte order / position / limit.
        ByteBuffer view = buffer.duplicate();
        view.order(ByteOrder.LITTLE_ENDIAN);
        view.position(0);
        view.limit(length);

        int magic = view.getInt();
        if (magic != MAGIC) {
            throw new IllegalArgumentException(
                    String.format("bad frame magic 0x%08x", magic));
        }
        int version = view.getShort() & 0xFFFF;
        if (version != VERSION) {
            throw new IllegalArgumentException("unsupported frame protocol version " + version);
        }
        // flags (reserved)
        view.getShort();

        long opcodeCountL = view.getInt() & 0xFFFFFFFFL;
        long floatCountL = view.getInt() & 0xFFFFFFFFL;
        long stringCountL = view.getInt() & 0xFFFFFFFFL;
        long blobCountL = view.getInt() & 0xFFFFFFFFL;

        // First validate primitive section sizes against remaining bytes before allocating.
        checkSectionFits("opcodes", opcodeCountL, 4L, view.remaining());
        int opcodeCount = (int) opcodeCountL;
        int opcodesStart = view.position();
        view.position(opcodesStart + opcodeCount * 4);

        checkSectionFits("floats", floatCountL, 4L, view.remaining());
        int floatCount = (int) floatCountL;
        int floatsStart = view.position();
        view.position(floatsStart + floatCount * 4);

        checkSectionFits("strings", stringCountL, 4L, view.remaining());
        int stringCount = (int) stringCountL;

        // Validate and decode strings into a temporary table before updating persistent cache so
        // a malformed frame midway through never pollutes interned state.
        String[] resolvedStrings = ensureStringCapacity(stringCount);
        int pendingCount = 0;

        for (int slot = 0; slot < stringCount; slot++) {
            if (view.remaining() < 4) {
                clearStringTail(0);
                throw new IllegalArgumentException("frame truncated at string id slot " + slot);
            }
            int id = view.getInt();
            if (id >= 0) {
                if (view.remaining() < 4) {
                    clearStringTail(0);
                    throw new IllegalArgumentException("frame truncated at string length slot " + slot);
                }
                long byteLenL = view.getInt() & 0xFFFFFFFFL;
                if (byteLenL > view.remaining()) {
                    clearStringTail(0);
                    throw new IllegalArgumentException(
                            "frame truncated: string slot " + slot + " needs " + byteLenL
                                    + " bytes, " + view.remaining() + " available");
                }
                int byteLen = (int) byteLenL;
                String decoded = decodeUtf8(view, byteLen, slot);
                resolvedStrings[slot] = decoded;
                if (pendingCount == pendingIds.length) {
                    int next = pendingIds.length * 2;
                    int[] nextIds = new int[next];
                    int[] nextSlots = new int[next];
                    System.arraycopy(pendingIds, 0, nextIds, 0, pendingCount);
                    System.arraycopy(pendingSlots, 0, nextSlots, 0, pendingCount);
                    pendingIds = nextIds;
                    pendingSlots = nextSlots;
                }
                pendingIds[pendingCount] = id;
                pendingSlots[pendingCount] = slot;
                pendingCount++;
            } else {
                int cachedId = -(id + 1);
                String found = null;
                // Check strings introduced earlier in this same frame first (handles both
                // same-frame duplicates and StringInterner::reset() reusing an id).
                for (int p = pendingCount - 1; p >= 0; p--) {
                    if (pendingIds[p] == cachedId) {
                        found = resolvedStrings[pendingSlots[p]];
                        break;
                    }
                }
                resolvedStrings[slot] = found != null ? found : lookupIntern(cachedId);
            }
        }

        checkSectionFits("blobs", blobCountL, 4L, view.remaining());
        int blobCount = (int) blobCountL;
        byte[][] blobs = blobCount > 0 ? ensureBlobCapacity(blobCount) : EMPTY_BLOBS;
        for (int i = 0; i < blobCount; i++) {
            if (view.remaining() < 4) {
                clearStringTail(0);
                clearBlobTail(0);
                throw new IllegalArgumentException("frame truncated at blob length " + i);
            }
            long byteLenL = view.getInt() & 0xFFFFFFFFL;
            if (byteLenL > view.remaining()) {
                clearStringTail(0);
                clearBlobTail(0);
                throw new IllegalArgumentException(
                        "frame truncated: blob " + i + " needs " + byteLenL
                                + " bytes, " + view.remaining() + " available");
            }
            int byteLen = (int) byteLenL;
            byte[] data = new byte[byteLen];
            if (byteLen > 0) {
                view.get(data);
            }
            blobs[i] = data;
        }

        if (view.remaining() > 0) {
            clearStringTail(0);
            clearBlobTail(0);
            throw new IllegalArgumentException(
                    view.remaining() + " trailing bytes after the last blob");
        }

        // Frame is 100% valid: bulk-copy opcodes/floats and commit new interned strings.
        if (opcodeCount > 0) {
            int[] opcodes = ensureOpcodeCapacity(opcodeCount);
            view.position(opcodesStart);
            view.asIntBuffer().get(opcodes, 0, opcodeCount);
        }
        if (floatCount > 0) {
            float[] floats = ensureFloatCapacity(floatCount);
            view.position(floatsStart);
            view.asFloatBuffer().get(floats, 0, floatCount);
        }
        for (int p = 0; p < pendingCount; p++) {
            putIntern(pendingIds[p], resolvedStrings[pendingSlots[p]]);
        }

        clearStringTail(stringCount);
        clearBlobTail(blobCount);
        frame.opcodeCount = opcodeCount;
        frame.floatCount = floatCount;
        frame.stringCount = stringCount;
        frame.blobCount = blobCount;
        if (blobCount == 0) {
            frame.blobs = EMPTY_BLOBS;
        }
        return frame;
    }

    private static void checkSectionFits(String section, long count, long bytesEach, int remaining) {
        if (count > Integer.MAX_VALUE || count * bytesEach > remaining) {
            throw new IllegalArgumentException(
                    section + " count " + count + " does not fit in the frame");
        }
    }

    private String decodeUtf8(ByteBuffer view, int byteLen, int slot) {
        if (byteLen == 0) {
            return "";
        }
        if (utf8Scratch.length < byteLen) {
            int cap = utf8Scratch.length;
            while (cap < byteLen) {
                cap = Math.max(cap * 2, byteLen);
            }
            utf8Scratch = new byte[cap];
        }
        view.get(utf8Scratch, 0, byteLen);
        utf8.reset();
        try {
            CharBuffer chars = utf8.decode(ByteBuffer.wrap(utf8Scratch, 0, byteLen));
            return chars.toString();
        } catch (CharacterCodingException e) {
            throw new IllegalArgumentException("string slot " + slot + " is not UTF-8", e);
        }
    }

    private void putIntern(int id, String value) {
        if (id >= 0 && id < FAST_STRING_TABLE_LIMIT && id <= maxFastId + 1024) {
            if (id >= fastIntern.length) {
                int next = fastIntern.length;
                while (next <= id) {
                    next = Math.min(FAST_STRING_TABLE_LIMIT, next * 2);
                }
                String[] grown = new String[next];
                System.arraycopy(fastIntern, 0, grown, 0, fastIntern.length);
                fastIntern = grown;
            }
            fastIntern[id] = value;
            if (id > maxFastId) {
                maxFastId = id;
            }
        } else {
            overflowIntern.put(id, value);
        }
    }

    private String lookupIntern(int id) {
        if (id >= 0 && id < fastIntern.length) {
            String s = fastIntern[id];
            if (s != null) {
                return s;
            }
        }
        return overflowIntern.get(id);
    }

    private int[] ensureOpcodeCapacity(int count) {
        if (frame.opcodes.length < count) {
            frame.opcodes = new int[nextPow2(count)];
        }
        return frame.opcodes;
    }

    private float[] ensureFloatCapacity(int count) {
        if (frame.floats.length < count) {
            frame.floats = new float[nextPow2(count)];
        }
        return frame.floats;
    }

    private String[] ensureStringCapacity(int count) {
        if (frame.strings.length < count) {
            frame.strings = new String[nextPow2(count)];
        }
        return frame.strings;
    }

    private byte[][] ensureBlobCapacity(int count) {
        if (frame.blobs.length < count) {
            frame.blobs = new byte[count][];
        }
        return frame.blobs;
    }

    private void clearStringTail(int from) {
        for (int i = from; i < prevStringCount && i < frame.strings.length; i++) {
            frame.strings[i] = null;
        }
        prevStringCount = from;
    }

    private void clearBlobTail(int from) {
        for (int i = from; i < prevBlobCount && i < frame.blobs.length; i++) {
            frame.blobs[i] = null;
        }
        prevBlobCount = from;
    }

    private static int nextPow2(int n) {
        int cap = Math.max(16, n);
        int highest = Integer.highestOneBit(cap - 1);
        int pow = highest << 1;
        return pow > 0 ? pow : n;
    }
}
