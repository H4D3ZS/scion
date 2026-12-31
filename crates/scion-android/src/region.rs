//! Takes from `ScionRegion.java` how the owner of this phone writes numbers, dates and times, and gives it to
//! [`scion_core::region`].

use jni::EnvUnowned;
use jni::errors::ThrowRuntimeExAndDefault;
use jni::objects::JClass;
use jni::sys::{jboolean, jint};
use scion_core::region::{DateOrder, Region, set_region};

/// The region as the settings of the phone have it now. The signs are code points, and 0 is none. `order` is the first letter of a
/// date: `d`, `M` or `y`. Called on the main thread, before the application is built and whenever one of them changes.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionRegion_nativeTell<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    decimal: jint,
    grouping: jint,
    groups_in_twos: jboolean,
    first_weekday: jint,
    is_24_hour: jboolean,
    order: jint,
    date_sign: jint,
    utc_offset_minutes: jint,
) {
    let outcome = unowned_env.with_env(|_| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeTell", || Ok(()), || {
            let sign = |code: jint| u32::try_from(code).ok().filter(|code| *code != 0).and_then(char::from_u32);
            set_region(Region {
                decimal: sign(decimal).unwrap_or('.'),
                grouping: sign(grouping),
                groups_in_twos,
                first_weekday: first_weekday.rem_euclid(7) as u8,
                is_24_hour,
                date_order: DateOrder::of_pattern(&sign(order).map(String::from).unwrap_or_default()),
                date_sign: sign(date_sign).unwrap_or('/'),
                utc_offset_minutes,
            });
            Ok(())
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}
