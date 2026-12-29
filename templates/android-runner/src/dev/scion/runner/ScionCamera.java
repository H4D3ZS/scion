package dev.scion.runner;

import android.content.Context;
import android.graphics.ImageFormat;
import android.graphics.SurfaceTexture;
import android.hardware.camera2.CameraAccessException;
import android.hardware.camera2.CameraCaptureSession;
import android.hardware.camera2.CameraCharacteristics;
import android.hardware.camera2.CameraDevice;
import android.hardware.camera2.CameraManager;
import android.hardware.camera2.CaptureFailure;
import android.hardware.camera2.CaptureRequest;
import android.hardware.camera2.params.StreamConfigurationMap;
import android.media.Image;
import android.media.ImageReader;
import android.os.Handler;
import android.os.HandlerThread;
import android.util.Range;
import android.util.Size;
import android.view.Surface;
import android.view.TextureView;

import java.io.File;
import java.io.FileOutputStream;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

/**
 * Zero-dependency Camera2 helper: a {@link TextureView} preview, a YUV {@link ImageReader} whose
 * luma plane is pushed to Rust for pure-Rust QR decoding (no MLKit / Play Services), and a JPEG
 * {@link ImageReader} for still capture. Torch, front/back switching and zoom (crop region) are
 * supported; movie recording is not (reported unavailable to the SDK).
 *
 * <p>Owned by {@link ScionHost}, which exposes the SDK entry points and the native callbacks.
 */
final class ScionCamera {
    private final Context context;
    private final ScionHost host;
    private final CameraManager manager;

    private HandlerThread thread;
    private Handler handler;
    private TextureView textureView;
    private CameraDevice device;
    private CameraCaptureSession session;
    private ImageReader qrReader;
    private ImageReader jpegReader;
    private Size previewSize = new Size(1280, 720);
    private boolean frontFacing = false;
    private boolean torchOn = false;
    private float zoom = 1.0f;
    private String cameraId;
    private CaptureRequest.Builder previewBuilder;
    /** Bumped by every close: what an earlier open still delivers is closed on arrival. */
    private int generation;
    /** {@code openCamera} calls the system has not answered. */
    private int opening;
    private int captures;
    /** The capture that has not been reported, or 0. */
    private int pendingCapture;

    ScionCamera(Context context, ScionHost host) {
        this.context = context;
        this.host = host;
        this.manager = (CameraManager) context.getSystemService(Context.CAMERA_SERVICE);
    }

    /** Builds the preview surface; opening is deferred until the texture is ready. */
    synchronized TextureView createPreview() {
        startThread();
        final TextureView view = new TextureView(context);
        textureView = view;
        view.setSurfaceTextureListener(new TextureView.SurfaceTextureListener() {
            @Override public void onSurfaceTextureAvailable(SurfaceTexture st, int w, int h) { openCamera(); }
            @Override public void onSurfaceTextureSizeChanged(SurfaceTexture st, int w, int h) {}
            @Override public boolean onSurfaceTextureDestroyed(SurfaceTexture st) {
                boolean current;
                synchronized (ScionCamera.this) { current = view == textureView; }
                if (current) { closeCamera(); }
                return true;
            }
            @Override public void onSurfaceTextureUpdated(SurfaceTexture st) {}
        });
        return view;
    }

    private void startThread() {
        if (thread == null) {
            thread = new HandlerThread("ScionCamera");
            thread.start();
            handler = new Handler(thread.getLooper());
        }
    }

    private String pickCameraId(boolean front) {
        try {
            for (String id : manager.getCameraIdList()) {
                CameraCharacteristics cc = manager.getCameraCharacteristics(id);
                Integer facing = cc.get(CameraCharacteristics.LENS_FACING);
                if (facing == null) { continue; }
                boolean isFront = facing == CameraCharacteristics.LENS_FACING_FRONT;
                if (isFront == front) {
                    StreamConfigurationMap map = cc.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP);
                    if (map != null) {
                        Size[] sizes = map.getOutputSizes(ImageFormat.YUV_420_888);
                        if (sizes != null && sizes.length > 0) {
                            previewSize = chooseSize(sizes);
                        }
                    }
                    return id;
                }
            }
        } catch (CameraAccessException | IllegalArgumentException e) {
            // fall through
        }
        return null;
    }

    private Size chooseSize(Size[] sizes) {
        Size best = sizes[0];
        for (Size s : sizes) {
            long area = (long) s.getWidth() * s.getHeight();
            if (area >= 1280L * 720L && area < (long) best.getWidth() * best.getHeight()) {
                best = s;
            }
        }
        return best;
    }

    /** Opens the camera for a mounted preview that could not: the permission came later. */
    void openIfClosed() {
        synchronized (this) {
            if (device != null || opening > 0) { return; }
        }
        openCamera();
    }

    private void openCamera() {
        int unfinished;
        synchronized (this) {
            unfinished = closeDevice();
            openDevice();
        }
        finishCapture(unfinished, "");
    }

    /** Callers hold the monitor. */
    @SuppressWarnings("MissingPermission")
    private void openDevice() {
        if (textureView == null || !textureView.isAvailable()) { return; }
        cameraId = pickCameraId(frontFacing);
        if (cameraId == null) { return; }
        try {
            qrReader = ImageReader.newInstance(previewSize.getWidth(), previewSize.getHeight(), ImageFormat.YUV_420_888, 2);
            qrReader.setOnImageAvailableListener(this::onQrFrame, handler);
            jpegReader = ImageReader.newInstance(previewSize.getWidth(), previewSize.getHeight(), ImageFormat.JPEG, 1);
            manager.openCamera(cameraId, new DeviceCallback(generation), handler);
            opening++;
        } catch (CameraAccessException | SecurityException | IllegalArgumentException | IllegalStateException e) {
            // Preview unavailable; the caller reports a capture the old camera left.
            closeDevice();
        }
    }

    /** Follows one {@code openCamera}: its camera may arrive after the preview went away. */
    private final class DeviceCallback extends CameraDevice.StateCallback {
        private final int openedFor;
        private boolean settled;

        DeviceCallback(int openedFor) {
            this.openedFor = openedFor;
        }

        @Override public void onOpened(CameraDevice d) {
            synchronized (ScionCamera.this) {
                settle();
                if (openedFor == generation) {
                    device = d;
                    startSession();
                } else {
                    d.close();
                }
                quitWhenReleased();
            }
        }

        @Override public void onDisconnected(CameraDevice d) { lost(d); }

        @Override public void onError(CameraDevice d, int error) { lost(d); }

        private void lost(CameraDevice d) {
            int unfinished;
            synchronized (ScionCamera.this) {
                settle();
                d.close();
                unfinished = openedFor == generation ? closeDevice() : 0;
                quitWhenReleased();
            }
            finishCapture(unfinished, "");
        }

        private void settle() {
            if (!settled) {
                settled = true;
                opening--;
            }
        }
    }

    /** Stops the camera thread, unless a camera it must close is still on its way. */
    private void quitWhenReleased() {
        if (textureView == null && opening == 0 && thread != null) {
            thread.quitSafely();
            thread = null;
            handler = null;
        }
    }

    /** The host is going away. */
    void release() {
        int unfinished;
        synchronized (this) {
            textureView = null;
            unfinished = closeDevice();
            quitWhenReleased();
        }
        finishCapture(unfinished, "");
    }

    private void startSession() {
        final int startedFor = generation;
        try {
            SurfaceTexture st = textureView.getSurfaceTexture();
            if (st == null || device == null) { return; }
            st.setDefaultBufferSize(previewSize.getWidth(), previewSize.getHeight());
            Surface previewSurface = new Surface(st);
            previewBuilder = device.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW);
            previewBuilder.addTarget(previewSurface);
            previewBuilder.addTarget(qrReader.getSurface());
            List<Surface> outputs = new ArrayList<>(Arrays.asList(previewSurface, qrReader.getSurface(), jpegReader.getSurface()));
            device.createCaptureSession(outputs, new CameraCaptureSession.StateCallback() {
                @Override public void onConfigured(CameraCaptureSession s) {
                    synchronized (ScionCamera.this) {
                        if (startedFor != generation) {
                            s.close();
                            return;
                        }
                        session = s;
                        applyControls();
                        repeatPreview();
                    }
                }
                @Override public void onConfigureFailed(CameraCaptureSession s) {}
            }, handler);
        } catch (CameraAccessException | IllegalArgumentException | IllegalStateException e) {
            // session failed
        }
    }

    private void repeatPreview() {
        try {
            if (session != null && previewBuilder != null) {
                session.setRepeatingRequest(previewBuilder.build(), null, handler);
            }
        } catch (CameraAccessException | IllegalStateException e) {
            // ignore
        }
    }

    private void applyControls() {
        if (previewBuilder == null) { return; }
        previewBuilder.set(CaptureRequest.FLASH_MODE, torchOn ? CaptureRequest.FLASH_MODE_TORCH : CaptureRequest.FLASH_MODE_OFF);
        applyZoom(previewBuilder);
    }

    private void applyZoom(CaptureRequest.Builder builder) {
        try {
            CameraCharacteristics cc = manager.getCameraCharacteristics(cameraId);
            android.graphics.Rect active = cc.get(CameraCharacteristics.SENSOR_INFO_ACTIVE_ARRAY_SIZE);
            Float maxZoom = cc.get(CameraCharacteristics.SCALER_AVAILABLE_MAX_DIGITAL_ZOOM);
            if (active == null) { return; }
            float z = Math.max(1.0f, Math.min(zoom, maxZoom == null ? 1.0f : maxZoom));
            int cropW = (int) (active.width() / z);
            int cropH = (int) (active.height() / z);
            int dx = (active.width() - cropW) / 2;
            int dy = (active.height() - cropH) / 2;
            builder.set(CaptureRequest.SCALER_CROP_REGION, new android.graphics.Rect(dx, dy, dx + cropW, dy + cropH));
        } catch (CameraAccessException | IllegalArgumentException e) {
            // ignore
        }
    }

    private void onQrFrame(ImageReader reader) {
        try (Image image = reader.acquireLatestImage()) {
            if (image == null) { return; }
            Image.Plane[] planes = image.getPlanes();
            if (planes.length > 0) {
                ByteBuffer buf = planes[0].getBuffer();
                int rowStride = planes[0].getRowStride();
                int w = image.getWidth();
                int h = image.getHeight();
                byte[] luma = new byte[w * h];
                for (int row = 0; row < h; row++) {
                    buf.position(row * rowStride);
                    buf.get(luma, row * w, w);
                }
                host.nativeOnQrLumaFrame(w, h, luma, System.currentTimeMillis());
            }
        } catch (IllegalStateException e) {
            // frame dropped
        }
    }

    void capturePhoto() {
        int capture;
        synchronized (this) {
            capture = ++captures;
            pendingCapture = capture;
            if (startCapture(capture)) { return; }
        }
        finishCapture(capture, "");
    }

    /** Callers hold the monitor. */
    private boolean startCapture(final int capture) {
        if (device == null || session == null) { return false; }
        try {
            final File dest = new File(context.getCacheDir(), "scion-photo-" + System.nanoTime() + ".jpg");
            jpegReader.setOnImageAvailableListener(r -> {
                boolean ok = false;
                try (Image img = r.acquireLatestImage()) {
                    if (img != null) {
                        ByteBuffer bytes = img.getPlanes()[0].getBuffer();
                        byte[] data = new byte[bytes.remaining()];
                        bytes.get(data);
                        try (FileOutputStream out = new FileOutputStream(dest)) { out.write(data); ok = true; }
                    }
                } catch (Exception e) {
                    ok = false;
                }
                finishCapture(capture, ok ? dest.getAbsolutePath() : "");
            }, handler);
            CaptureRequest.Builder cap = device.createCaptureRequest(CameraDevice.TEMPLATE_STILL_CAPTURE);
            cap.addTarget(jpegReader.getSurface());
            cap.set(CaptureRequest.FLASH_MODE, torchOn ? CaptureRequest.FLASH_MODE_TORCH : CaptureRequest.FLASH_MODE_OFF);
            applyZoom(cap);
            session.capture(cap.build(), new CameraCaptureSession.CaptureCallback() {
                @Override public void onCaptureFailed(CameraCaptureSession s, CaptureRequest request, CaptureFailure failure) {
                    finishCapture(capture, "");
                }
            }, handler);
            return true;
        } catch (CameraAccessException | IllegalArgumentException | IllegalStateException e) {
            return false;
        }
    }

    /**
     * Reports capture {@code capture} once ({@code ""} is a failure), whichever of the image, the
     * failure or the closing camera comes first. Callers do not hold the monitor: this runs app code.
     */
    private void finishCapture(int capture, String path) {
        synchronized (this) {
            if (capture == 0 || pendingCapture != capture) { return; }
            pendingCapture = 0;
        }
        host.nativeOnCameraCapture(path);
    }

    synchronized void setTorch(boolean on) {
        torchOn = on;
        // Prefer the preview request; fall back to the lightweight CameraManager torch API.
        if (previewBuilder != null && session != null) {
            applyControls();
            repeatPreview();
        } else if (cameraId != null) {
            try { manager.setTorchMode(cameraId, on); } catch (CameraAccessException | IllegalArgumentException e) { /* ignore */ }
        }
    }

    synchronized void setZoom(float factor) {
        zoom = factor;
        if (previewBuilder != null && session != null) {
            applyZoom(previewBuilder);
            repeatPreview();
        }
    }

    void switchCamera(boolean front) {
        synchronized (this) {
            if (frontFacing == front) { return; }
            frontFacing = front;
        }
        openCamera();
    }

    private void closeCamera() {
        int unfinished;
        synchronized (this) {
            unfinished = closeDevice();
        }
        finishCapture(unfinished, "");
    }

    /** Callers hold the monitor, and report the returned capture (0 for none) without it. */
    private int closeDevice() {
        generation++;
        if (session != null) { session.close(); session = null; }
        if (device != null) { device.close(); device = null; }
        if (qrReader != null) { qrReader.close(); qrReader = null; }
        if (jpegReader != null) { jpegReader.close(); jpegReader = null; }
        return pendingCapture;
    }
}
