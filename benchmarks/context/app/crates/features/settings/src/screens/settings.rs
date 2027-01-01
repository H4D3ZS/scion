use scion::prelude::*;

const KEY: &str = "settings.v1";

/// What the user chose.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Settings {
    /// Whether to notify.
    pub notifications: bool,
    /// 0 is the system's appearance, 1 light, 2 dark.
    pub appearance: usize,
}

impl Settings {
    /// What was saved, or the defaults.
    #[must_use]
    pub fn load() -> Self {
        storage::kv().get(KEY).ok().flatten().unwrap_or(Self { notifications: true, appearance: 0 })
    }

    /// For `rt.set_appearance`, first thing in `build_app`.
    #[must_use]
    pub fn chosen(&self) -> Appearance {
        match self.appearance {
            1 => Appearance::Light,
            2 => Appearance::Dark,
            _ => Appearance::System,
        }
    }
}

/// A switch and a choice, saved when they change.
pub fn settings_screen<'a>(cx: &'a mut UiContext<'_>, theme: Theme) -> NodeBuilder<'a> {
    let saved = Settings::load();
    let notifications = cx.use_state(saved.notifications);
    let appearance = cx.use_state(saved.appearance);
    let last = cx.use_state(saved);
    cx.use_effect(move || {
        let now = Settings { notifications: notifications.get(), appearance: appearance.get() };
        if last.get_untracked() == now {
            return;
        }
        // Settings that cannot be read are still there, so nothing is saved over them.
        if storage::kv().get::<Settings>(KEY).is_err() {
            eprintln!("the saved settings cannot be read, so these are not saved");
        } else if let Err(why) = storage::kv().set(KEY, &now) {
            eprintln!("settings not saved: {why}");
        }
        if last.get_untracked().appearance != now.appearance {
            request_rebuild();
        }
        last.set(now);
    });
    cx.vstack(move |cx| {
        app_bar(cx, "Settings", theme);
        toggle_switch(cx, "Notifications", notifications, theme).test_id("notifications");
        SegmentedControl::new(&["System", "Light", "Dark"], theme).mount_native(cx, "Appearance", appearance);
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}
