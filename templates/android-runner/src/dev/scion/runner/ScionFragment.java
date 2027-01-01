package dev.scion.runner;

import android.app.Fragment;
import android.content.Intent;
import android.content.res.Configuration;
import android.os.Bundle;
import android.view.LayoutInflater;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;

/**
 * Embeds one registered Scion screen inside an existing Android app (brownfield), without owning
 * the activity, its navigation or its back stack.
 *
 * <pre>{@code
 * ScionHost.loadNativeLibrary(context, "my_app");              // once, the app's Rust cdylib
 * ScionFragment f = ScionFragment.newInstance("checkout", "{\"cart_id\":42}");
 * f.setEventListener((name, json) -> { if (name.equals("navigate")) { ... } });
 * getFragmentManager().beginTransaction().replace(R.id.container, f).commit();
 * }</pre>
 *
 * <p>The screen reads its props with {@code cx.host_props()} and emits events with
 * {@code scion_core::host::emit_event}. Day 1: one Scion runtime per process, so one fragment (or
 * {@link ScionActivity}) at a time; the runtime is re-created when a new one initializes.
 */
public class ScionFragment extends Fragment {
    private static final String ARG_ENTRY = "scion.entry";
    private static final String ARG_PROPS = "scion.props";

    private ScionHost host;
    private ScionHost.EventListener listener;

    /** A fragment for the screen registered as {@code entry}, built with {@code propsJson}. */
    public static ScionFragment newInstance(String entry, String propsJson) {
        ScionFragment fragment = new ScionFragment();
        Bundle args = new Bundle();
        args.putString(ARG_ENTRY, entry);
        args.putString(ARG_PROPS, propsJson);
        fragment.setArguments(args);
        return fragment;
    }

    /** Where the screen's events go. */
    public void setEventListener(ScionHost.EventListener listener) {
        this.listener = listener;
        if (host != null) {
            host.setEventListener(listener);
        }
    }

    @Override
    public View onCreateView(LayoutInflater inflater, ViewGroup container, Bundle savedInstanceState) {
        FrameLayout root = new FrameLayout(getActivity());
        Bundle args = getArguments();
        String entry = args == null ? "" : args.getString(ARG_ENTRY, "");
        String props = args == null ? "" : args.getString(ARG_PROPS, "");
        host = new ScionHost(getActivity(), root, entry, props);
        host.setEventListener(listener);
        host.setOwner(this);
        return root;
    }

    /** The host driving this fragment's Scion screen ({@code null} before the view exists). */
    public ScionHost host() {
        return host;
    }

    @Override
    public void onResume() {
        super.onResume();
        if (host != null) {
            host.resume();
        }
    }

    @Override
    public void onPause() {
        if (host != null) {
            host.pause();
        }
        super.onPause();
    }

    @Override
    public void onStop() {
        if (host != null) {
            host.stop();
        }
        super.onStop();
    }

    @Override
    public void onDestroyView() {
        if (host != null) {
            host.destroy();
            host = null;
        }
        super.onDestroyView();
    }

    @Override
    public void onRequestPermissionsResult(int requestCode, String[] permissions, int[] grantResults) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults);
        if (host != null) {
            host.deliverPermissionResult(requestCode, permissions, grantResults);
        }
    }

    @Override
    public void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (host != null) {
            host.deliverActivityResult(requestCode, resultCode);
            host.handleActivityResultData(requestCode, resultCode, data);
        }
    }

    @Override
    public void onLowMemory() {
        super.onLowMemory();
        if (host != null) {
            host.lowMemory();
        }
    }

    @Override
    public void onTrimMemory(int level) {
        super.onTrimMemory(level);
        if (host != null) {
            host.trimMemory(level);
        }
    }

    @Override
    public void onConfigurationChanged(Configuration newConfig) {
        super.onConfigurationChanged(newConfig);
        if (host != null) {
            host.configurationChanged(newConfig);
        }
    }
}
