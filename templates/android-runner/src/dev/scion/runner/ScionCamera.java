package dev.scion.runner;

import android.content.Context;
import android.graphics.ImageFormat;
import android.graphics.SurfaceTexture;
import android.hardware.camera2.CameraAccessException;
import android.hardware.camera2.CameraCaptureSession;
import android.hardware.camera2.CameraCharacteristics;
import android.hardware.camera2.CameraDevice;
import android.hardware.camera2.CameraManager;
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

    ScionCamera(Context context, ScionHost host) {
        this.context = context;
        this.host = host;
        this.manager = (CameraManager) context.getSystemService(Context.CAMERA_SERVICE);
    }

    /** Builds the preview surface; opening is deferred until the texture is ready. */
    synchronized TextureView createPreview() {
        startThread();
        textureView = new TextureView(context);
        textureView.setSurfaceTextureListener(new TextureView.SurfaceTextureListener() {
            @Override public void onSurfaceTextureAvailable(SurfaceTexture st, int w, int h) { openCamera(); }
            @Override public void onSurfaceTextureSizeChanged(SurfaceTexture st, int w, int h) {}
            @Override public boolean onSurfaceTextureDestroyed(SurfaceTexture st) { closeCamera(); return true; }
            @Override public void onSurfaceTextureUpdated(SurfaceTexture st) {}
        });
        return textureView;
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

    @SuppressWarnings("MissingPermission")
    private synchronized void openCamera() {
        if (textureView == null || !textureView.isAvailable()) { return; }
        cameraId = pickCameraId(frontFacing);
        if (cameraId == null) { return; }
        try {
            qrReader = ImageReader.newInstance(previewSize.getWidth(), previewSize.getHeight(), ImageFormat.YUV_420_888, 2);
            qrReader.setOnImageAvailableListener(this::onQrFrame, handler);
            jpegReader = ImageReader.newInstance(previewSize.getWidth(), previewSize.getHeight(), ImageFormat.JPEG, 1);
            manager.openCamera(cameraId, new CameraDevice.StateCallback() {
                @Override public void onOpened(CameraDevice d) { device = d; startSession(); }
                @Override public void onDisconnected(CameraDevice d) { d.close(); device = null; }
                @Override public void onError(CameraDevice d, int e) { d.close(); device = null; }
            }, handler);
        } catch (CameraAccessException | SecurityException | IllegalStateException e) {
            // preview unavailable
        }
    }

    private void startSession() {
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
                    session = s;
                    applyControls();
                    repeatPreview();
                }
                @Override public void onConfigureFailed(CameraCaptureSession s) {}
            }, handler);
        } catch (CameraAccessException | IllegalStateException e) {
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
        Image image = reader.acquireLatestImage();
        if (image == null) { return; }
        try {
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
        } finally {
            image.close();
        }
    }

    synchronized void capturePhoto() {
        if (device == null || session == null) {
            host.nativeOnCameraCapture("");
            return;
        }
        try {
            final File dest = new File(context.getCacheDir(), "scion-photo-" + System.nanoTime() + ".jpg");
            jpegReader.setOnImageAvailableListener(r -> {
                Image img = r.acquireLatestImage();
                boolean ok = false;
                if (img != null) {
                    try {
                        ByteBuffer bytes = img.getPlanes()[0].getBuffer();
                        byte[] data = new byte[bytes.remaining()];
                        bytes.get(data);
                        try (FileOutputStream out = new FileOutputStream(dest)) { out.write(data); ok = true; }
                    } catch (Exception e) {
                        ok = false;
                    } finally {
                        img.close();
                    }
                }
                host.nativeOnCameraCapture(ok ? dest.getAbsolutePath() : "");
            }, handler);
            CaptureRequest.Builder cap = device.createCaptureRequest(CameraDevice.TEMPLATE_STILL_CAPTURE);
            cap.addTarget(jpegReader.getSurface());
            cap.set(CaptureRequest.FLASH_MODE, torchOn ? CaptureRequest.FLASH_MODE_TORCH : CaptureRequest.FLASH_MODE_OFF);
            applyZoom(cap);
            session.capture(cap.build(), null, handler);
        } catch (CameraAccessException | IllegalStateException e) {
            host.nativeOnCameraCapture("");
        }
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

    synchronized void switchCamera(boolean front) {
        if (frontFacing == front) { return; }
        frontFacing = front;
        closeCamera();
        openCamera();
    }

    private synchronized void closeCamera() {
        if (session != null) { session.close(); session = null; }
        if (device != null) { device.close(); device = null; }
        if (qrReader != null) { qrReader.close(); qrReader = null; }
        if (jpegReader != null) { jpegReader.close(); jpegReader = null; }
    }
}
