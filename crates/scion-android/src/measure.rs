//! Native Android `android.text.StaticLayout` leaf text measurement over JNI.
//!
//! Each measurement crosses into Java, so the JNI bridge answers repeats from a
//! [`scion_layout::GlyphRunCache`].

use jni::Env;
use jni::objects::{JObject, JString, JValue};
use jni::{jni_sig, jni_str};
use scion_core::FontWeight;
use scion_layout::rich::{self, RichSpan};
use scion_layout::{TextMeasurer, TextTraits};

/// Native Android [`TextMeasurer`] delegating to `ScionViewMounter.measureText`,
/// backed by `android.text.StaticLayout` for accurate Dynamic Font Scale wrapping.
///
/// Packs `(width_dp, height_dp)` into a single `jlong` return value to avoid allocating
/// a Java `float[]` array on every text measurement call.
pub struct AndroidTextMeasurer<'a, 'local> {
    env: &'a mut Env<'local>,
    mounter: &'a JObject<'local>,
}

impl<'a, 'local> AndroidTextMeasurer<'a, 'local> {
    /// Creates an [`AndroidTextMeasurer`] borrowing the active JNI `Env` and `ScionViewMounter`.
    pub fn new(env: &'a mut Env<'local>, mounter: &'a JObject<'local>) -> Self {
        Self { env, mounter }
    }
}

impl TextMeasurer for AndroidTextMeasurer<'_, '_> {
    fn measure(
        &mut self,
        text: &str,
        font_size: f32,
        weight: u16,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        self.measure_with_traits(text, font_size, weight, TextTraits::default(), max_width)
    }

    fn measure_with_traits(
        &mut self,
        text: &str,
        font_size: f32,
        weight: u16,
        traits: TextTraits,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        // Java decodes the same string it gets with the view's style, so both agree.
        let family = if traits.affects_metrics() { traits.encode() } else { None };
        let null = JObject::null();
        let (Ok(j_text), Ok(j_family)) = (
            JString::from_str(self.env, text),
            family.map(|family| JString::from_str(self.env, family)).transpose(),
        ) else {
            self.env.exception_clear();
            return (0.0, font_size * 1.25);
        };
        let max_w = max_width.filter(|w| w.is_finite() && *w >= 0.0).unwrap_or(-1.0);

        #[cfg(feature = "motion-acceptance")]
        scion_core::motion_probe::count(|c| c.jni_calls += 1);
        let result = self.env.call_method(
            self.mounter,
            jni_str!("measureText"),
            jni_sig!("(Ljava/lang/String;FIFLjava/lang/String;)J"),
            &[
                JValue::Object(j_text.as_ref()),
                JValue::Float(font_size),
                JValue::Int(weight as i32),
                JValue::Float(max_w),
                JValue::Object(j_family.as_ref().map_or(&null, |family| family.as_ref())),
            ],
        );

        match result.and_then(|val| val.j()) {
            Ok(packed) => {
                let raw = packed as u64;
                let width = f32::from_bits((raw >> 32) as u32);
                let height = f32::from_bits((raw & 0xFFFF_FFFF) as u32);
                (width.max(0.0), height.max(0.0))
            }
            Err(_) => {
                self.env.exception_clear();
                (0.0, (font_size * 1.25).max(1.0))
            }
        }
    }

    fn measure_rich(
        &mut self,
        spans: &[RichSpan],
        font_size: f32,
        weight: u16,
        traits: TextTraits,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        self.measure_with_traits(&rich::encode(spans), font_size, weight, traits, max_width)
    }

    fn register_font(&mut self, family: &str, weight: FontWeight, bytes: &[u8]) {
        let registered = JString::from_str(self.env, family).and_then(|family| {
            let bytes = self.env.byte_array_from_slice(bytes)?;
            self.env.call_method(
                self.mounter,
                jni_str!("registerFont"),
                jni_sig!("(Ljava/lang/String;I[B)V"),
                &[
                    JValue::Object(family.as_ref()),
                    JValue::Int(i32::from(weight.to_numeric())),
                    JValue::Object(bytes.as_ref()),
                ],
            )
        });
        if registered.is_err() {
            self.env.exception_clear();
        }
    }
}
