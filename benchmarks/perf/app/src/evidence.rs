//! What kind of machine this process runs on, as facts and as the class those facts allow.
//!
//! The class is derived here from what the binary was compiled for and what the OS says about itself.
//! No flag, variable or launch argument can set it. The facts travel with it, and `perf.py` derives the
//! class again from them and refuses a report where the two differ.

use serde_json::{Value, json};

/// The four classes, weakest first. `unknown` is a fifth answer and is never reportable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// A desktop process with no display and no native views.
    Host,
    /// An Android Emulator.
    Emulator,
    /// An iOS Simulator.
    Simulator,
    /// A phone or a tablet.
    Device,
    /// The facts do not settle it.
    Unknown,
}

impl Class {
    /// The name in reports.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Host => "host",
            Self::Emulator => "emulator",
            Self::Simulator => "simulator",
            Self::Device => "device",
            Self::Unknown => "unknown",
        }
    }
}

/// System properties that tell an Android Emulator from a phone.
pub const ANDROID_FACTS: [&str; 7] = [
    "ro.kernel.qemu",
    "ro.boot.qemu",
    "ro.hardware",
    "ro.product.model",
    "ro.product.manufacturer",
    "ro.build.fingerprint",
    "ro.build.version.sdk",
];

/// The class of an Android system from its properties. A phone has to look like one: a model, a
/// fingerprint, and no trace of the emulator.
#[must_use]
pub fn android_class(get: impl Fn(&str) -> String) -> Class {
    let qemu = get("ro.kernel.qemu") == "1" || get("ro.boot.qemu") == "1";
    let hardware = ["ranchu", "goldfish", "cutf_cvm", "vsoc"].iter().any(|h| get("ro.hardware").contains(h));
    let model = get("ro.product.model");
    let fingerprint = get("ro.build.fingerprint");
    let generic = ["sdk_gphone", "sdk_phone", "generic", "emulator", "emu64", "vsoc"]
        .iter()
        .any(|name| fingerprint.contains(name) || model.to_lowercase().contains(name))
        || model.contains("Android SDK built for");
    if qemu || hardware || generic {
        Class::Emulator
    } else if model.is_empty() || fingerprint.is_empty() {
        Class::Unknown
    } else {
        Class::Device
    }
}

/// The class of this process, and the facts behind it.
#[must_use]
pub fn collect() -> (Class, Value) {
    #[cfg(target_os = "android")]
    {
        let get = |name: &str| {
            std::process::Command::new("/system/bin/getprop")
                .arg(name)
                .output()
                .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
                .unwrap_or_default()
        };
        let facts: serde_json::Map<String, Value> =
            ANDROID_FACTS.iter().map(|name| ((*name).to_owned(), Value::String(get(name)))).collect();
        let class = android_class(|name| facts.get(name).and_then(Value::as_str).unwrap_or_default().to_owned());
        (class, json!({ "os": "android", "arch": std::env::consts::ARCH, "properties": facts }))
    }
    #[cfg(target_os = "ios")]
    {
        // The simulator is another compile target, so this cannot be wrong at run time.
        let simulator = cfg!(target_abi = "sim") || cfg!(target_arch = "x86_64");
        let class = if simulator { Class::Simulator } else { Class::Device };
        (class, json!({ "os": "ios", "arch": std::env::consts::ARCH, "simulator_target": simulator }))
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        (Class::Host, json!({ "os": std::env::consts::OS, "arch": std::env::consts::ARCH }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn class(facts: &[(&str, &str)]) -> Class {
        android_class(|name| facts.iter().find(|(n, _)| *n == name).map(|(_, v)| (*v).to_owned()).unwrap_or_default())
    }

    #[test]
    fn a_phone_has_to_look_like_a_phone() {
        let pixel = [("ro.product.model", "Pixel 8"), ("ro.build.fingerprint", "google/shiba/shiba:16/BP1A/1:user/release-keys"), ("ro.hardware", "shiba")];
        assert_eq!(class(&pixel), Class::Device);
        assert_eq!(class(&[]), Class::Unknown, "no facts is not a phone");
        assert_eq!(class(&[("ro.product.model", "Pixel 8")]), Class::Unknown);
    }

    #[test]
    fn one_trace_of_the_emulator_is_enough() {
        let base = [("ro.product.model", "Pixel 8"), ("ro.build.fingerprint", "google/shiba/shiba:16")];
        for trace in [("ro.boot.qemu", "1"), ("ro.kernel.qemu", "1"), ("ro.hardware", "ranchu")] {
            let mut facts = vec![trace];
            facts.extend(base);
            assert_eq!(class(&facts), Class::Emulator, "{trace:?}");
        }
        assert_eq!(class(&[("ro.product.model", "Android SDK built for arm64"), ("ro.build.fingerprint", "x")]), Class::Emulator);
    }

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    #[test]
    fn a_desktop_is_never_more_than_a_host() {
        assert_eq!(collect().0, Class::Host);
    }
}
