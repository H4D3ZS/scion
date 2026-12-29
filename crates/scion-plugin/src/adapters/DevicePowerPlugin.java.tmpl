// Android half of the `device-power` plugin. `scion plugin add device-power` writes it, and `scion dev` and
// `scion ship` compile it into the app.
//
// `level` is a part of 1, and is absent when the device does not know it. `charging` is also true for a full
// battery on power, as Android's own documentation has it. `thermal` is one of `nominal`, `fair`, `serious`,
// `critical` and `unknown`, the words of `sdk::device::ThermalState`; before Android 10 it is `unknown`.
//
// Do not change a line of the table here alone: the Rust half has the same one, from the plugin catalog.

package dev.scion.plugin.device_power;

import android.app.Activity;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.os.BatteryManager;
import android.os.Build;
import android.os.PowerManager;
import android.view.WindowManager;
import dev.scion.runner.ScionPlugin;
import org.json.JSONException;
import org.json.JSONObject;

public final class DevicePowerPlugin extends ScionPlugin {
    public DevicePowerPlugin() {
        super("device-power");
        method("battery_state call -> level:float? charging:bool low_power:bool thermal:text", call -> call.pass(state()));
        method("keep_awake call on:bool -> nothing", this::keepAwake);
        method("watch_power_state stream -> level:float? charging:bool low_power:bool thermal:text", this::watch);
    }

    /** It is the window that keeps the screen on, so it lasts as long as the activity that is up now. */
    private void keepAwake(Call call) throws JSONException {
        boolean on = new JSONObject(call.args).getBoolean("on");
        Activity activity = activity();
        if (activity == null) {
            call.blocked("no_activity", "there is no window to keep on");
            return;
        }
        if (on) {
            activity.getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        } else {
            activity.getWindow().clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        }
        call.pass();
    }

    /** One event at once, because Android keeps the last battery broadcast, and one for every change. */
    private void watch(Call call) {
        Context context = context();
        BroadcastReceiver receiver = new BroadcastReceiver() {
            @Override
            public void onReceive(Context context, Intent intent) {
                call.event(state());
            }
        };
        // Both are sent by the system alone, so neither needs a word on who else may send them.
        IntentFilter changes = new IntentFilter(Intent.ACTION_BATTERY_CHANGED);
        changes.addAction(PowerManager.ACTION_POWER_SAVE_MODE_CHANGED);
        context.registerReceiver(receiver, changes);
        Runnable heat = Build.VERSION.SDK_INT >= 29 ? Heat.watch(power(), () -> call.event(state())) : () -> {};
        call.onStop(() -> {
            context.unregisterReceiver(receiver);
            heat.run();
            call.pass();
        });
    }

    private String state() {
        Intent battery = context().registerReceiver(null, new IntentFilter(Intent.ACTION_BATTERY_CHANGED));
        int level = battery == null ? -1 : battery.getIntExtra(BatteryManager.EXTRA_LEVEL, -1);
        int scale = battery == null ? -1 : battery.getIntExtra(BatteryManager.EXTRA_SCALE, -1);
        int status = battery == null ? -1 : battery.getIntExtra(BatteryManager.EXTRA_STATUS, -1);
        boolean charging = status == BatteryManager.BATTERY_STATUS_CHARGING || status == BatteryManager.BATTERY_STATUS_FULL;
        return "{\"level\":" + (level < 0 || scale <= 0 ? "null" : String.valueOf(level / (double) scale))
                + ",\"charging\":" + charging
                + ",\"low_power\":" + power().isPowerSaveMode()
                + ",\"thermal\":" + quote(Build.VERSION.SDK_INT >= 29 ? Heat.word(power()) : "unknown") + "}";
    }

    private PowerManager power() {
        return (PowerManager) context().getSystemService(Context.POWER_SERVICE);
    }

    /** What Android 10 added, in a class of its own that an older one never loads. */
    private static final class Heat {
        /** Runs {@code changed} on the main thread, now and at every change, until the answer is run. */
        static Runnable watch(PowerManager power, Runnable changed) {
            PowerManager.OnThermalStatusChangedListener listener = status -> changed.run();
            power.addThermalStatusListener(listener);
            return () -> power.removeThermalStatusListener(listener);
        }

        /** As `ScionHost.scionThermalState` reads it, so that `sdk::device` and this say the same. */
        static String word(PowerManager power) {
            switch (power.getCurrentThermalStatus()) {
                case PowerManager.THERMAL_STATUS_NONE:
                case PowerManager.THERMAL_STATUS_LIGHT:
                    return "nominal";
                case PowerManager.THERMAL_STATUS_MODERATE:
                    return "fair";
                case PowerManager.THERMAL_STATUS_SEVERE:
                    return "serious";
                case PowerManager.THERMAL_STATUS_CRITICAL:
                case PowerManager.THERMAL_STATUS_EMERGENCY:
                case PowerManager.THERMAL_STATUS_SHUTDOWN:
                    return "critical";
                default:
                    return "unknown";
            }
        }
    }
}
