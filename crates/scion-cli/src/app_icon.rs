//! An app's icon and the colour it starts on, made from one PNG for both platforms.

use std::fs;
use std::path::Path;
use std::process::Command;

use crate::app_identity::Splash;
use crate::paths::{find_tool_in_path, scion_home};
use crate::plugin::sha256_hex;
use crate::png::Image;
use crate::release::run_logged;
use crate::ship::{MIN_IOS_VERSION, ShipOptions, TempDirGuard};
use crate::xcode::write_file;

/// Side of the icon a store takes, and of every icon here before it is scaled down.
const SIDE: usize = 1024;

/// The asset catalog's name for the splash colour, which `Info.plist` refers to.
pub(crate) const SPLASH_COLOUR: &str = "SplashBackground";

/// The theme and icon `AndroidManifest.xml` names.
pub(crate) const ANDROID_THEME: &str = "@style/ScionTheme";
pub(crate) const ANDROID_ICON: &str = "@mipmap/ic_launcher";

/// What a backup may take, for the manifest: the rules of Android 11 and older, and those of 12 and newer. Both
/// are needed while the app runs on the older ones.
pub(crate) const ANDROID_BACKUP: &str = "@xml/scion_backup";
pub(crate) const ANDROID_EXTRACTION: &str = "@xml/scion_extraction";

/// The rules those two name. `scripts/package-android-apk.sh` packages the same files.
const BACKUP_RULES: [(&str, &str); 2] = [
    ("xml/scion_backup.xml", include_str!("../bundled/android-runner/scion_backup.xml")),
    ("xml/scion_extraction.xml", include_str!("../bundled/android-runner/scion_extraction.xml")),
];

/// The icon of the app `opts` ships, 1024 pixels square: its own, or the default one.
pub(crate) fn source(opts: &ShipOptions) -> Result<Image, String> {
    let Some(path) = &opts.icon else {
        return Ok(default_icon(&opts.package));
    };
    let fail = |e: String| format!("the icon {} cannot be used: {e}", path.display());
    let bytes = fs::read(path).map_err(|e| fail(e.to_string()))?;
    let icon = Image::decode(&bytes).map_err(fail)?;
    if icon.width != icon.height || icon.width < SIDE {
        return Err(fail(format!(
            "it is {} x {} pixels, and has to be a square of {SIDE} or more",
            icon.width, icon.height
        )));
    }
    Ok(if icon.width == SIDE { icon } else { icon.scaled(SIDE) })
}

/// The icon of an app that has none: a sprout, on a colour picked by the app's name.
fn default_icon(package: &str) -> Image {
    let hash = package.bytes().fold(5381_u32, |hash, byte| hash.wrapping_mul(33) ^ u32::from(byte));
    let hue = (hash % 360) as f32;
    let leaves = [Leaf::new((0.49, 0.60), (0.22, 0.37)), Leaf::new((0.51, 0.52), (0.80, 0.21))];
    Image::square(SIDE, |x, y| {
        let point = ((x as f32 + 0.5) / SIDE as f32, (y as f32 + 0.5) / SIDE as f32);
        let background = rgb(hue, 0.62, 0.50 - 0.14 * point.1);
        let stem = to_segment(point, (0.5, 0.50), (0.5, 0.80)) - 0.022;
        let distance = leaves.iter().map(|leaf| leaf.distance(point)).fold(stem, f32::min);
        let covered = (0.5 - distance * SIDE as f32).clamp(0.0, 1.0);
        let [r, g, b] = background.map(|c| ((c + (1.0 - c) * covered) * 255.0).round() as u8);
        [r, g, b, 255]
    })
}

/// A leaf: where two circles overlap.
struct Leaf {
    centre: (f32, f32),
    /// Unit vector from its base to its tip.
    axis: (f32, f32),
    half_length: f32,
}

impl Leaf {
    fn new(base: (f32, f32), tip: (f32, f32)) -> Self {
        let (dx, dy) = (tip.0 - base.0, tip.1 - base.1);
        let length = dx.hypot(dy);
        Self {
            centre: (f32::midpoint(base.0, tip.0), f32::midpoint(base.1, tip.1)),
            axis: (dx / length, dy / length),
            half_length: length / 2.0,
        }
    }

    /// How far `point` is outside the leaf; negative inside.
    fn distance(&self, point: (f32, f32)) -> f32 {
        let (dx, dy) = (point.0 - self.centre.0, point.1 - self.centre.1);
        let along = (dx * self.axis.0 + dy * self.axis.1).abs();
        let across = (dx * self.axis.1 - dy * self.axis.0).abs();
        // Half as wide as it is long.
        let offset = self.half_length * 0.75;
        let radius = self.half_length * 1.25;
        if (along - self.half_length) * offset > across * self.half_length {
            across.hypot(along - self.half_length)
        } else {
            (across + offset).hypot(along) - radius
        }
    }
}

fn to_segment(point: (f32, f32), from: (f32, f32), to: (f32, f32)) -> f32 {
    let (px, py, dx, dy) = (point.0 - from.0, point.1 - from.1, to.0 - from.0, to.1 - from.1);
    let along = ((px * dx + py * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    (px - dx * along).hypot(py - dy * along)
}

/// Red, green and blue from 0 to 1 of a hue in degrees, a saturation and a lightness.
fn rgb(hue: f32, saturation: f32, lightness: f32) -> [f32; 3] {
    let reach = saturation * lightness.min(1.0 - lightness);
    [0.0, 8.0, 4.0].map(|n| {
        let k = (n + hue / 30.0) % 12.0;
        lightness - reach * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    })
}

/// The average colour of the icon's edge, or white if that is transparent: what goes behind an icon
/// where a platform shows more than the icon.
fn edge_colour(icon: &Image) -> [u8; 3] {
    let (mut sum, mut count) = ([0_u64; 3], 0);
    for i in 0..icon.width {
        let last = icon.width - 1;
        for (x, y) in [(i, 0), (i, last), (0, i), (last, i)] {
            let pixel = icon.pixels[y * icon.width + x];
            if pixel[3] < 255 {
                return [255; 3];
            }
            for (sum, value) in sum.iter_mut().zip(pixel) {
                *sum += u64::from(value);
            }
            count += 1;
        }
    }
    sum.map(|sum| (sum / count) as u8)
}

fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// Writes the resources of an Android app to `res`: its launcher icon, adaptive and for versions
/// before 8, its theme with the splash colour, and what a backup may take.
pub(crate) fn write_android_resources(res: &Path, icon: &Image, splash: Option<Splash>) -> Result<(), String> {
    let write = |path: &str, contents: &[u8]| write_file(&res.join(path), contents);
    for (path, rules) in BACKUP_RULES {
        write(path, rules.as_bytes())?;
    }
    for (density, side) in [("mdpi", 48), ("hdpi", 72), ("xhdpi", 96), ("xxhdpi", 144), ("xxxhdpi", 192)] {
        let small = rounded(icon.scaled(side));
        write(&format!("mipmap-{density}/ic_launcher.png"), &small.encode()?)?;
    }
    // A launcher shows the middle 72 of 108 units, in a shape of its own.
    const FOREGROUND: usize = 432;
    const SHOWN: usize = 288;
    const MARGIN: usize = (FOREGROUND - SHOWN) / 2;
    let shown = icon.scaled(SHOWN);
    let foreground = Image::square(FOREGROUND, |x, y| {
        let inside = MARGIN..MARGIN + SHOWN;
        if inside.contains(&x) && inside.contains(&y) {
            shown.pixels[(y - MARGIN) * SHOWN + x - MARGIN]
        } else {
            [0; 4]
        }
    });
    write("mipmap-xxxhdpi/ic_launcher_foreground.png", &foreground.encode()?)?;
    write(
        "mipmap-anydpi-v26/ic_launcher.xml",
        b"<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
          <adaptive-icon xmlns:android=\"http://schemas.android.com/apk/res/android\">\n    \
          <background android:drawable=\"@color/ic_launcher_background\" />\n    \
          <foreground android:drawable=\"@mipmap/ic_launcher_foreground\" />\n\
          </adaptive-icon>\n",
    )?;

    // For the status bar, which the runner asks for by this name. One size: the system scales it down.
    write("drawable-xxxhdpi/scion_notification.png", &one_colour(icon, 96).encode()?)?;

    let resources = |items: &str| {
        format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<resources>\n{items}</resources>\n").into_bytes()
    };
    let colour = |name: &str, rgb| format!("    <color name=\"{name}\">{}</color>\n", hex(rgb));
    let theme = |items: &str| {
        resources(&format!(
            "    <style name=\"ScionTheme\" parent=\"@android:style/Theme.DeviceDefault.Light.NoActionBar\">\n\
             {items}    </style>\n"
        ))
    };
    let mut colours = colour("ic_launcher_background", edge_colour(icon));
    let mut items = String::new();
    if let Some(splash) = splash {
        colours.push_str(&colour("scion_splash", splash.light));
        write("values-night/colors.xml", &resources(&colour("scion_splash", splash.dark)))?;
        items.push_str("        <item name=\"android:windowBackground\">@color/scion_splash</item>\n");
        // Android 12 draws its own splash, and does not take a colour from the window.
        let own = "        <item name=\"android:windowSplashScreenBackground\">@color/scion_splash</item>\n";
        write("values-v31/themes.xml", &theme(&format!("{items}{own}")))?;
    }
    write("values/colors.xml", &resources(&colours))?;
    write("values/themes.xml", &theme(&items))
}

/// What stands out in `icon`, in white and `side` pixels square: the status bar of Android draws the opaque part of a
/// picture in a colour of its own, and an icon that fills its square would be a white square there.
fn one_colour(icon: &Image, side: usize) -> Image {
    let icon = icon.scaled(side * 2);
    let is_cut_out = icon.pixels.iter().any(|pixel| pixel[3] < 128);
    let ground = edge_colour(&icon);
    let far = |pixel: &[u8; 4]| pixel.iter().zip(ground).map(|(a, b)| a.abs_diff(b)).max().unwrap_or(0);
    let most = icon.pixels.iter().map(far).max().unwrap_or(0);
    // Half of the greatest difference is the drawing, and a shade of the ground is not.
    let covers = |at: usize| match &icon.pixels[at] {
        pixel if is_cut_out => f32::from(pixel[3]) / 255.0,
        pixel => ((f32::from(far(pixel)) / f32::from(most.max(1)) - 0.25) * 4.0).clamp(0.0, 1.0),
    };
    let width = icon.width;
    let drawn: Vec<(usize, usize)> = (0..width * width).filter(|at| covers(*at) > 0.5).map(|at| (at % width, at / width)).collect();
    let edges = |of: fn(&(usize, usize)) -> usize| {
        let (low, high) = (drawn.iter().map(of).min()?, drawn.iter().map(of).max()?);
        Some((low, high + 1))
    };
    let (Some((left, right)), Some((top, bottom)), true) = (edges(|it| it.0), edges(|it| it.1), most > 24 || is_cut_out) else {
        // One colour all over: a dot says at least that there is something.
        let middle = side as f32 / 2.0;
        return Image::square(side, |x, y| {
            let from_middle = (x as f32 + 0.5 - middle).hypot(y as f32 + 0.5 - middle);
            [255, 255, 255, ((middle * 0.75 - from_middle + 0.5).clamp(0.0, 1.0) * 255.0) as u8]
        });
    };
    // As large as it goes, with a margin of a twelfth, as Android draws its own.
    let scale = (right - left).max(bottom - top) as f32 / (side as f32 * 10.0 / 12.0);
    let (across, down) = ((left + right) as f32 / 2.0, (top + bottom) as f32 / 2.0);
    Image::square(side, |x, y| {
        // Four points of each pixel, so that a slanted edge has no steps.
        let middle = side as f32 / 2.0;
        let sum: f32 = [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)]
            .iter()
            .map(|(dx, dy)| {
                let (from_x, from_y) = ((x as f32 + dx - middle) * scale + across, (y as f32 + dy - middle) * scale + down);
                let is_inside = from_x >= 0.0 && from_y >= 0.0 && from_x < width as f32 && from_y < width as f32;
                if is_inside { covers(from_y as usize * width + from_x as usize) } else { 0.0 }
            })
            .sum();
        [255, 255, 255, (sum / 4.0 * 255.0).round() as u8]
    })
}

/// `icon` with the rounded corners Android expected before launchers cut them.
fn rounded(mut icon: Image) -> Image {
    let side = icon.width as f32;
    let radius = side * 0.18;
    for (i, pixel) in icon.pixels.iter_mut().enumerate() {
        let (x, y) = ((i % icon.width) as f32 + 0.5, (i / icon.width) as f32 + 0.5);
        let into_corner = |at: f32| (radius - at).max(at - (side - radius)).max(0.0);
        let covered = (radius - into_corner(x).hypot(into_corner(y)) + 0.5).clamp(0.0, 1.0);
        pixel[3] = (f32::from(pixel[3]) * covered).round() as u8;
    }
    icon
}

/// `icon` as iOS takes it: without transparency.
fn opaque(icon: &Image) -> Image {
    icon.over(edge_colour(icon))
}

/// Writes an asset catalog with the icon, which Xcode scales to every size, and the splash colour.
pub(crate) fn write_ios_catalog(catalog: &Path, icon: &Image, splash: Option<Splash>) -> Result<(), String> {
    let info = r#""info": { "author": "scion", "version": 1 }"#;
    write_file(&catalog.join("Contents.json"), format!("{{ {info} }}\n").as_bytes())?;
    let set = catalog.join("AppIcon.appiconset");
    write_file(&set.join("icon.png"), &opaque(icon).encode()?)?;
    let contents = format!(
        "{{ \"images\": [{{ \"filename\": \"icon.png\", \"idiom\": \"universal\", \
         \"platform\": \"ios\", \"size\": \"1024x1024\" }}], {info} }}\n"
    );
    write_file(&set.join("Contents.json"), contents.as_bytes())?;

    let colours = catalog.join(format!("{SPLASH_COLOUR}.colorset"));
    let Some(splash) = splash else {
        // One the app no longer has must not stay.
        let _ = fs::remove_dir_all(&colours);
        return Ok(());
    };
    let colour = |[r, g, b]: [u8; 3]| {
        format!(
            "\"color\": {{ \"color-space\": \"srgb\", \"components\": {{ \"red\": \"0x{r:02X}\", \
             \"green\": \"0x{g:02X}\", \"blue\": \"0x{b:02X}\", \"alpha\": \"1.000\" }} }}, \"idiom\": \"universal\""
        )
    };
    let contents = format!(
        "{{ \"colors\": [{{ {} }}, {{ \"appearances\": [{{ \"appearance\": \"luminosity\", \
         \"value\": \"dark\" }}], {} }}], {info} }}\n",
        colour(splash.light),
        colour(splash.dark)
    );
    write_file(&colours.join("Contents.json"), contents.as_bytes())
}

/// Adds the icon and splash colour to the staged iOS app `app`, whose `Info.plist` is written, for
/// the SDK `sdk` (`iphoneos` or `iphonesimulator`). Returns what the app does without, if anything.
pub(crate) fn brand_ios_app(
    app: &Path,
    icon: &Image,
    splash: Option<Splash>,
    sdk: &str,
) -> Result<Option<String>, String> {
    let has_actool = find_tool_in_path("xcrun").is_some_and(|xcrun| {
        Command::new(xcrun).args(["--find", "actool"]).output().is_ok_and(|out| out.status.success())
    });
    if has_actool {
        let compiled = compiled_catalog(&scion_home().join("cache/ios-icons"), icon, splash, sdk)?;
        for entry in fs::read_dir(&compiled).map_err(|e| format!("cannot read {}: {e}", compiled.display()))?.flatten() {
            fs::copy(entry.path(), app.join(entry.file_name()))
                .map_err(|e| format!("failed to copy the app icon to {}: {e}", app.display()))?;
        }
    } else {
        // What actool leaves outside its archive, which is enough for a Home Screen.
        for (name, side) in [("AppIcon60x60@2x.png", 120), ("AppIcon76x76@2x~ipad.png", 152)] {
            write_file(&app.join(name), &opaque(icon).scaled(side).encode()?)?;
        }
    }
    let path = app.join("Info.plist");
    let plist = fs::read_to_string(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    write_file(&path, with_icon_keys(plist, has_actool).as_bytes())?;
    Ok((!has_actool).then(|| {
        "no Xcode, whose actool compiles an asset catalog: the app has its Home Screen icons, but \
         neither the icon the App Store needs nor a splash colour"
            .to_string()
    }))
}

/// Compiles the asset catalog, unless `cache` has it, and returns the directory with the files that
/// go in the app.
fn compiled_catalog(cache: &Path, icon: &Image, splash: Option<Splash>, sdk: &str) -> Result<std::path::PathBuf, String> {
    let mut key = format!("{} {sdk} {splash:?} ", env!("CARGO_PKG_VERSION")).into_bytes();
    key.extend(icon.pixels.as_flattened());
    let compiled = cache.join(sha256_hex(&key));
    if compiled.join("Assets.car").is_file() {
        return Ok(compiled);
    }
    let work = TempDirGuard::new("ios_icon")?;
    let (catalog, out) = (work.path().join("Assets.xcassets"), work.path().join("out"));
    write_ios_catalog(&catalog, icon, splash)?;
    fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    run_logged(
        Command::new("xcrun")
            .args(["actool", "--output-format", "human-readable-text", "--errors", "--warnings", "--compile"])
            .arg(&out)
            .args(["--platform", sdk, "--minimum-deployment-target", MIN_IOS_VERSION])
            .args(["--app-icon", "AppIcon", "--target-device", "iphone", "--target-device", "ipad"])
            .arg("--output-partial-info-plist")
            .arg(work.path().join("partial.plist"))
            .arg(&catalog),
        "actool",
    )?;
    if !out.join("Assets.car").is_file() {
        return Err("actool made no Assets.car from the app icon".to_string());
    }
    // Copied under another name first: a command that is stopped must not leave half of it.
    let partial = cache.join(format!("{}.partial", std::process::id()));
    let fail = |e: std::io::Error| format!("failed to write {}: {e}", compiled.display());
    fs::create_dir_all(&partial).map_err(fail)?;
    for entry in fs::read_dir(&out).map_err(fail)?.flatten() {
        fs::copy(entry.path(), partial.join(entry.file_name())).map_err(fail)?;
    }
    let _ = fs::remove_dir_all(&compiled);
    fs::rename(&partial, &compiled).map_err(fail)?;
    Ok(compiled)
}

/// `plist` with the keys actool asks for, which name the icon files; and, if there is an
/// `Assets.car`, the icon in it.
fn with_icon_keys(mut plist: String, in_catalog: bool) -> String {
    let name = if in_catalog {
        "\n            <key>CFBundleIconName</key>\n            <string>AppIcon</string>"
    } else {
        ""
    };
    let keys = |key: &str, files: &str| {
        format!(
            "    <key>{key}</key>\n    <dict>\n        <key>CFBundlePrimaryIcon</key>\n        <dict>\n            \
             <key>CFBundleIconFiles</key>\n            <array>{files}</array>{name}\n        </dict>\n    </dict>\n"
        )
    };
    if let Some(end) = plist.rfind("</dict>") {
        let phone = "<string>AppIcon60x60</string>";
        let both = format!("{}{}", keys("CFBundleIcons", phone), keys("CFBundleIcons~ipad", &format!("{phone}<string>AppIcon76x76</string>")));
        plist.insert_str(end, &both);
    }
    plist
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ship::ShipPlatform;

    const SPLASH: Splash = Splash { light: [255, 0, 16], dark: [1, 2, 3] };

    fn read(path: std::path::PathBuf) -> String {
        fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    }

    #[test]
    fn an_icon_has_to_be_a_large_square_png() {
        let dir = TempDirGuard::new("icon_source").unwrap();
        let mut opts = ShipOptions::new(ShipPlatform::Ios, "demo", dir.path().to_path_buf());
        assert_eq!(source(&opts).unwrap().width, SIDE);
        let path = dir.path().join("icon.png");
        opts.icon = Some(path.clone());
        fs::write(&path, "<svg/>").unwrap();
        assert!(source(&opts).unwrap_err().contains("not a PNG"));
        fs::write(&path, Image::square(512, |_, _| [9, 9, 9, 255]).encode().unwrap()).unwrap();
        assert!(source(&opts).unwrap_err().contains("512 x 512"));
        fs::write(&path, Image::square(1100, |_, _| [9, 9, 9, 255]).encode().unwrap()).unwrap();
        let icon = source(&opts).unwrap();
        assert_eq!((icon.width, icon.height, icon.pixels[0]), (SIDE, SIDE, [9, 9, 9, 255]));
    }

    #[test]
    fn the_status_bar_gets_the_drawing_and_not_a_white_square() {
        let alpha = |icon: &Image, x: usize, y: usize| icon.pixels[y * icon.width + x][3];
        // A light disc on a dark ground that fades a little, as designers like it.
        let disc = |fade: bool| Image::square(SIDE, |x, y| {
            let inside = (x as f32 - 512.0).hypot(y as f32 - 512.0) < 250.0;
            if inside { [250, 240, 200, 255] } else { [10, 20 + if fade { (y / 64) as u8 } else { 0 }, 60, 255] }
        });
        for icon in [disc(false), disc(true)] {
            let small = one_colour(&icon, 96);
            assert!(small.pixels.iter().all(|pixel| pixel[..3] == [255; 3]), "one colour");
            assert_eq!((alpha(&small, 48, 48), alpha(&small, 2, 2), alpha(&small, 48, 3), alpha(&small, 48, 12)), (255, 0, 0, 255));
        }
        // One that is cut out already.
        let cut = Image::square(SIDE, |x, _| if x < 512 { [200, 0, 0, 255] } else { [0; 4] });
        let small = one_colour(&cut, 96);
        assert_eq!((alpha(&small, 48, 48), alpha(&small, 10, 48)), (255, 0));
        // Nothing stands out, and it is a dot.
        let flat = one_colour(&Image::square(SIDE, |_, _| [9, 9, 9, 255]), 96);
        assert_eq!((alpha(&flat, 48, 48), alpha(&flat, 1, 1)), (255, 0));
        // The sprout of an app that has no icon.
        let sprout = one_colour(&default_icon("budget"), 96);
        let covered = sprout.pixels.iter().filter(|pixel| pixel[3] > 128).count();
        assert!((800..6000).contains(&covered), "{covered} of 9216");
    }

    #[test]
    fn apps_without_an_icon_differ_in_colour() {
        let (one, other) = (default_icon("trail-notes"), default_icon("budget"));
        assert_ne!(one.pixels[0], other.pixels[0]);
        assert_eq!(one.pixels[SIDE * 700 + SIDE / 2], [255; 4], "the stem");
    }

    #[test]
    fn android_gets_an_icon_for_every_version_and_a_splash_only_if_asked() {
        let dir = TempDirGuard::new("icon_android").unwrap();
        let icon = Image::square(SIDE, |_, _| [10, 200, 30, 255]);
        write_android_resources(dir.path(), &icon, None).unwrap();
        for (density, side) in [("mdpi", 48), ("xxxhdpi", 192)] {
            let png = fs::read(dir.path().join(format!("mipmap-{density}/ic_launcher.png"))).unwrap();
            let png = Image::decode(&png).unwrap();
            assert_eq!(png.width, side);
            assert_eq!(png.pixels[0][3], 0, "a rounded corner");
            assert_eq!(png.pixels[side * side / 2 + side / 2], [10, 200, 30, 255]);
        }
        let foreground = fs::read(dir.path().join("mipmap-xxxhdpi/ic_launcher_foreground.png")).unwrap();
        let foreground = Image::decode(&foreground).unwrap();
        assert_eq!((foreground.pixels[71 * 432 + 200][3], foreground.pixels[72 * 432 + 200][3]), (0, 255));
        assert!(read(dir.path().join("values/colors.xml")).contains("#0AC81E"));
        assert!(!read(dir.path().join("values/themes.xml")).contains("windowBackground"));
        assert!(!dir.path().join("values-v31").exists());

        write_android_resources(dir.path(), &icon, Some(SPLASH)).unwrap();
        assert!(read(dir.path().join("values/colors.xml")).contains("\"scion_splash\">#FF0010<"));
        assert!(read(dir.path().join("values-night/colors.xml")).contains("\"scion_splash\">#010203<"));
        assert!(read(dir.path().join("values/themes.xml")).contains("android:windowBackground"));
        assert!(read(dir.path().join("values-v31/themes.xml")).contains("android:windowSplashScreenBackground"));
    }

    #[test]
    fn a_backup_leaves_out_what_another_phone_cannot_use() {
        let runner = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../templates/android-runner/src/dev/scion/runner");
        let dir = TempDirGuard::new("backup_rules").unwrap();
        write_android_resources(dir.path(), &Image::square(SIDE, |_, _| [0, 0, 0, 255]), None).unwrap();
        let (old, new) = (read(dir.path().join("xml/scion_backup.xml")), read(dir.path().join("xml/scion_extraction.xml")));
        for (file, class) in [("scion_secure", "ScionSecureStorage"), ("scion_permissions", "ScionHost")] {
            assert!(read(runner.join(format!("{class}.java"))).contains(&format!("\"{file}\"")), "{class} keeps {file} no more");
            let rule = format!("<exclude domain=\"sharedpref\" path=\"{file}.xml\" />");
            assert_eq!((old.matches(&rule).count(), new.matches(&rule).count()), (1, 2), "{file}");
        }
        assert!(new.contains("<cloud-backup>") && new.contains("<device-transfer>"), "{new}");
        assert!(!old.contains("<include") && !new.contains("<include"));
    }

    /// aapt2 has the last word on whether the manifest and the rules it names fit together.
    #[test]
    fn aapt2_links_the_manifest_with_its_backup_rules() {
        use crate::ship::{AndroidReleaseSpec, generate_android_release_manifest};
        let sdk = crate::paths::find_android_sdk().filter(|sdk| {
            crate::android_sdk::tool(sdk, "aapt2").is_ok() && crate::android_sdk::platform_jar(sdk).is_ok()
        });
        let Some(sdk) = sdk else {
            eprintln!("not executed: no Android SDK with aapt2 and a platform");
            return;
        };
        let manifest = generate_android_release_manifest(&AndroidReleaseSpec {
            package_id: "com.scion.backup".into(),
            app_label: "Backup".into(),
            native_lib: "backup".into(),
            version_name: "0.1.0".into(),
            version_code: 1,
        });
        for attribute in [
            "android:allowBackup=\"true\"".to_owned(),
            format!("android:fullBackupContent=\"{ANDROID_BACKUP}\""),
            format!("android:dataExtractionRules=\"{ANDROID_EXTRACTION}\""),
        ] {
            assert!(manifest.contains(&attribute), "{attribute}");
        }
        let dir = TempDirGuard::new("backup_link").unwrap();
        let (path, res) = (dir.path().join("AndroidManifest.xml"), dir.path().join("res"));
        fs::write(&path, manifest).unwrap();
        write_android_resources(&res, &Image::square(SIDE, |_, _| [0, 0, 0, 255]), None).unwrap();
        crate::android_package::link_manifest(&sdk, &path, &res, false, &dir.path().join("out.apk")).unwrap();
    }

    #[test]
    fn an_ios_catalog_holds_an_opaque_icon_and_the_splash_colour() {
        let dir = TempDirGuard::new("icon_ios").unwrap();
        let icon = Image::square(SIDE, |x, _| [0, 0, 0, if x < 9 { 0 } else { 255 }]);
        write_ios_catalog(dir.path(), &icon, Some(SPLASH)).unwrap();
        let png = Image::decode(&fs::read(dir.path().join("AppIcon.appiconset/icon.png")).unwrap()).unwrap();
        assert_eq!(png.pixels[0], [255; 4]);
        let set = dir.path().join("SplashBackground.colorset");
        for json in [read(set.join("Contents.json")), read(dir.path().join("AppIcon.appiconset/Contents.json"))] {
            serde_json::from_str::<serde_json::Value>(&json).unwrap();
        }
        assert!(read(set.join("Contents.json")).contains("\"green\": \"0x02\""));
        write_ios_catalog(dir.path(), &icon, None).unwrap();
        assert!(!set.exists());
    }

    #[test]
    fn the_plist_names_the_icon_files() {
        let plist = "<?xml version=\"1.0\"?>\n<plist version=\"1.0\">\n<dict>\n<key>A</key><dict/>\n</dict>\n</plist>\n";
        for in_catalog in [true, false] {
            let plist = with_icon_keys(plist.to_string(), in_catalog);
            let info = plist::Value::from_reader_xml(plist.as_bytes()).unwrap();
            let icon = |key: &str| {
                info.as_dictionary().unwrap()[key].as_dictionary().unwrap()["CFBundlePrimaryIcon"].as_dictionary().unwrap().clone()
            };
            assert_eq!(icon("CFBundleIcons").contains_key("CFBundleIconName"), in_catalog);
            assert_eq!(icon("CFBundleIcons~ipad")["CFBundleIconFiles"].as_array().unwrap().len(), 2);
        }
    }
}
