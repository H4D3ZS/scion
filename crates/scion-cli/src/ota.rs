//! Signing and verification of interpreted screen updates.
use crate::{
    release::{BuildStage, GUEST_FILES, run_logged},
    scion_toml::ScionToml,
    verify::device_matrix,
    web::{Result, guest, guest_at},
};
use scion_ota::{
    AppIdentity, OtaError, OtaSession, PatchManifest, PatchTarget, TrustedKeys, compare_versions,
    decode_hex_32, encode_hex, format_rust_public_key_const, generate_keypair, is_same_major,
    is_version, key_id, public_key_from_secret, sign_patch, unix_now, verify_patch_manifest,
};
use scion_wasm_abi::native_abi_fingerprint;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub(crate) fn read_key(var: &str) -> Result<[u8; 32]> {
    Ok(decode_hex_32(
        fs::read_to_string(std::env::var(var)?)?.trim(),
    )?)
}

/// Fails unless the app's last shipped native release has the ABI this `scion` signs patches for.
fn require_shipped_abi(project_root: &Path) -> Result<()> {
    let lock = project_root.join("scion-abi.lock");
    let shipped = fs::read_to_string(&lock)
        .map_err(|e| format!("{}: {e}; ship the app first", lock.display()))?;
    if shipped.trim() == native_abi_fingerprint() {
        Ok(())
    } else {
        Err("native ABI changed since ship".into())
    }
}

/// Fails unless `bytes` are a WebAssembly module.
pub(crate) fn require_wasm(bytes: &[u8]) -> std::result::Result<(), String> {
    if bytes.starts_with(b"\0asm") {
        Ok(())
    } else {
        Err("app.wasm is not a WebAssembly module".to_string())
    }
}

/// Writes a signed patch to `dir`. The manifest goes last and each file appears whole, so a reader
/// never sees a manifest whose module is still on its way.
pub(crate) fn write_bundle(
    dir: &Path,
    wasm: &[u8],
    manifest: &PatchManifest,
) -> std::result::Result<(), String> {
    let write = || -> Result<()> {
        fs::create_dir_all(dir)?;
        let manifest = serde_json::to_vec_pretty(manifest)?;
        for (name, contents) in GUEST_FILES.iter().zip([wasm, &manifest]) {
            let partial = dir.join(format!("{name}.partial"));
            fs::write(&partial, contents)?;
            fs::rename(&partial, dir.join(name))?;
        }
        Ok(())
    };
    write().map_err(|e| format!("failed to write a patch to {}: {e}", dir.display()))
}

const PUBLISH_USAGE: &str = "       scion ota publish --stage post-dev|production --version <v> \
                             [--package <name> | --wasm <file>] [--dir <path>] [--push]\n\
       signing: [--app-id <id>] [--min-native <v>] [--expires-days <n>]";

/// Which app a patch is signed for, and for how long, where it does not follow from the stage.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SigningOptions {
    /// Bundle or application identifier (default `[app] bundle_id` in `scion.toml`).
    pub app_id: Option<String>,
    /// Oldest native app version that may run the patch (default `[ota] min_native_version`).
    pub min_native: Option<String>,
    /// Days until devices stop accepting the patch (default 90).
    pub expires_days: Option<u64>,
}

impl SigningOptions {
    /// Takes `flag` if it is one of these options.
    fn accept(
        &mut self,
        flag: &str,
        value: &mut dyn FnMut() -> std::result::Result<String, String>,
    ) -> Result<bool> {
        match flag {
            "--app-id" => self.app_id = Some(value()?),
            "--min-native" => self.min_native = Some(value()?),
            "--expires-days" => {
                let days = value()?;
                let days = days.parse().map_err(|_| format!("--expires-days {days}: not a number"))?;
                self.expires_days = Some(days);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn target(&self, config: &ScionToml, channel: &str, version: &str) -> Result<PatchTarget> {
        let app_id = self.app_id.clone().or_else(|| config.get("app.bundle_id")).ok_or(
            "a patch is signed for one app: set [app] bundle_id in scion.toml, or pass --app-id",
        )?;
        let min_native =
            self.min_native.clone().or_else(|| config.get("ota.min_native_version")).ok_or(
                "a patch is signed for the native versions it was tested with: set [ota] \
                 min_native_version in scion.toml, or pass --min-native",
            )?;
        if is_version(version) && compare_versions(version, &min_native).is_le() {
            return Err(format!(
                "no device would accept this patch: {version} is not newer than native {min_native}"
            )
            .into());
        }
        if is_version(version) && is_version(&min_native) && !is_same_major(version, &min_native) {
            return Err(format!(
                "a patch runs only on its own major version: {version} is not for native \
                 {min_native}. Set [ota] min_native_version to the oldest app of that major version"
            )
            .into());
        }
        let mut target = PatchTarget::new(app_id, channel, min_native);
        if let Some(days) = self.expires_days {
            target.expires_at = target.issued_at.saturating_add(days.saturating_mul(24 * 60 * 60));
        }
        Ok(target)
    }
}

/// Signs `wasm` as patch `version`, and checks that a device `target` describes would accept it.
pub(crate) fn sign_checked(
    key: &[u8; 32],
    target: &PatchTarget,
    version: &str,
    wasm: &[u8],
) -> std::result::Result<PatchManifest, String> {
    if !is_version(version) {
        return Err(format!("no device would accept this patch: {version:?} is not a version"));
    }
    let manifest = sign_patch(key, target, version, wasm);
    verify_patch_manifest(
        &TrustedKeys::new(public_key_from_secret(key)),
        &AppIdentity::new(&target.app_id, &target.channel, &target.min_native_version),
        target.issued_at,
        &manifest,
        wasm,
        &native_abi_fingerprint(),
    )
    .map_err(|e| format!("no device would accept this patch: {e}"))?;
    Ok(manifest)
}

/// What `scion ota publish` releases.
#[derive(Clone, Debug)]
pub struct PublishOptions {
    /// Stage whose channel gets the patch.
    pub stage: BuildStage,
    /// App directory, holding `scion.toml` and `scion-abi.lock`.
    pub project_root: PathBuf,
    /// Patch version. Must exceed the one the channel has.
    pub version: String,
    /// Package to compile (default `[ship] guest` in `scion.toml`).
    pub package: Option<String>,
    /// Prebuilt module to publish instead of compiling a package.
    pub wasm: Option<PathBuf>,
    /// Upload to the channel's `https://` location.
    pub push: bool,
    /// Which app the patch is for.
    pub signing: SigningOptions,
}

/// Result of `scion ota publish`.
#[derive(Clone, Debug, Serialize)]
pub struct PublishReport {
    /// Stage published.
    pub stage: BuildStage,
    /// Its OTA channel.
    pub channel: &'static str,
    /// Patch version.
    pub version: String,
    /// SHA-256 of the module.
    pub sha256: String,
    /// Directory holding the signed patch.
    pub dir: PathBuf,
    /// Where it was uploaded.
    pub pushed_to: Option<String>,
}

fn parse_publish_args(args: &[String]) -> Result<PublishOptions> {
    let (mut stage, mut version) = (None, None);
    let mut opts = PublishOptions {
        stage: BuildStage::PostDev,
        project_root: PathBuf::from("."),
        version: String::new(),
        package: None,
        wasm: None,
        push: false,
        signing: SigningOptions::default(),
    };
    let mut args = args.iter();
    while let Some(flag) = args.next() {
        let mut value = || args.next().cloned().ok_or_else(|| format!("{flag} needs a value"));
        if opts.signing.accept(flag, &mut value)? {
            continue;
        }
        match flag.as_str() {
            "--stage" => stage = Some(BuildStage::parse(&value()?)?),
            "--version" => version = Some(value()?),
            "--package" => opts.package = Some(value()?),
            "--wasm" => opts.wasm = Some(value()?.into()),
            "--dir" => opts.project_root = value()?.into(),
            "--push" => opts.push = true,
            other => return Err(format!("unknown argument '{other}'\n{PUBLISH_USAGE}").into()),
        }
    }
    opts.stage = stage.ok_or(PUBLISH_USAGE)?;
    opts.version = version.ok_or(PUBLISH_USAGE)?;
    Ok(opts)
}

/// The flags of `scion ota build`. Without `--stage` a patch is for staging, so that production
/// takes a decision.
fn parse_target_args(args: &[String]) -> Result<(BuildStage, SigningOptions)> {
    let (mut stage, mut signing) = (BuildStage::PostDev, SigningOptions::default());
    let mut args = args.iter();
    while let Some(flag) = args.next() {
        let mut value = || args.next().cloned().ok_or_else(|| format!("{flag} needs a value"));
        if flag == "--stage" {
            stage = BuildStage::parse(&value()?)?;
        } else if !signing.accept(flag, &mut value)? {
            return Err(format!("unknown argument '{flag}'\n{PUBLISH_USAGE}").into());
        }
    }
    Ok((stage, signing))
}

/// Signs a patch and releases it on the channel of its stage, without packaging an app.
///
/// `[ota.channels]` in `scion.toml` says where a channel is: a directory, or the `https://` location
/// that `push` uploads to. By default it is `dist/ota/<channel>`.
pub fn publish(opts: &PublishOptions) -> Result<PublishReport> {
    let config = ScionToml::load(&opts.project_root)?;
    let (channel, location) = opts
        .stage
        .channel_in(&config)
        .ok_or("a dev build has no OTA channel; use post-dev or production")?;
    let url = location.as_deref().filter(|l| l.contains("://")).map(|l| l.trim_end_matches('/'));
    if let Some(url) = url {
        crate::supply_chain::validate_fetch_url(url)?;
    }
    let push = match (opts.push, url) {
        (true, None) => {
            return Err(format!(
                "--push needs an https:// location: set [ota.channels] {channel} in scion.toml"
            )
            .into());
        }
        (push, url) => url.filter(|_| push),
    };
    let dir = opts.project_root.join(match (&location, url) {
        (Some(dir), None) => PathBuf::from(dir),
        _ => Path::new("dist/ota").join(channel),
    });

    let target = opts.signing.target(&config, channel, &opts.version)?;
    require_shipped_abi(&opts.project_root)?;
    let key = read_key("SCION_SIGNING_KEY_FILE").map_err(|e| format!("SCION_SIGNING_KEY_FILE: {e}"))?;
    require_upgrade(fs::read(dir.join("patch-manifest.json")).ok(), &opts.version)?;
    if let Some(url) = push {
        require_upgrade(fetch(&format!("{url}/patch-manifest.json"))?, &opts.version)?;
    }

    let package = opts.package.clone().or_else(|| config.get("ship.guest"));
    let wasm = match (&opts.wasm, package) {
        (Some(path), _) => fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?,
        (None, Some(package)) => guest_at(&opts.project_root, &package)?,
        (None, None) => {
            return Err("nothing to publish: pass --package or --wasm, or set [ship] guest".into());
        }
    };
    require_wasm(&wasm)?;
    let manifest = sign_checked(&key, &target, &opts.version, &wasm)?;
    write_bundle(&dir, &wasm, &manifest)?;
    if let Some(url) = push {
        // In this order for the same reason as in `write_bundle`.
        for file in GUEST_FILES {
            upload(&dir.join(file), &format!("{url}/{file}"))?;
        }
    }
    Ok(PublishReport {
        stage: opts.stage,
        channel,
        version: manifest.version,
        sha256: manifest.sha256,
        dir,
        pushed_to: push.map(str::to_string),
    })
}

/// Fails unless `version` is newer than the one in the `published` manifest. Devices that already
/// have that patch would refuse anything else.
fn require_upgrade(published: Option<Vec<u8>>, version: &str) -> Result<()> {
    let Some(published) = published else {
        return Ok(());
    };
    // Of any format: devices that a format 1 patch reached have its version all the same.
    #[derive(Deserialize)]
    struct Published {
        version: String,
    }
    let published: Published = serde_json::from_slice(&published)
        .map_err(|e| format!("the channel's patch-manifest.json is unreadable: {e}"))?;
    if compare_versions(version, &published.version).is_le() {
        return Err(OtaError::DowngradeRejected {
            floor: published.version,
            attempted: version.to_string(),
        }
        .into());
    }
    Ok(())
}

/// Downloads `url`, or returns `None` if there is nothing there.
fn fetch(url: &str) -> Result<Option<Vec<u8>>> {
    let output = Command::new("curl")
        .args(["-sS", "--proto", "=https", "-w", "\n%{http_code}", url])
        .output()?;
    if !output.status.success() {
        return Err(format!("{url}: {}", String::from_utf8_lossy(&output.stderr).trim()).into());
    }
    let split = output.stdout.iter().rposition(|b| *b == b'\n').unwrap_or_default();
    let (body, status) = output.stdout.split_at(split);
    match String::from_utf8_lossy(status).trim() {
        "200" => Ok(Some(body.to_vec())),
        "404" => Ok(None),
        status => Err(format!("{url}: HTTP {status}").into()),
    }
}

/// Uploads `file` with an HTTP `PUT`, as the bearer of `SCION_OTA_TOKEN` if it is set.
fn upload(file: &Path, url: &str) -> Result<()> {
    let mut curl = Command::new("curl");
    curl.args(["-sS", "--fail", "--proto", "=https", "-T"]).arg(file);
    let Ok(token) = std::env::var("SCION_OTA_TOKEN") else {
        return Ok(run_logged(curl.arg(url), "curl")?);
    };
    // Through stdin, because other users can see command lines.
    let mut curl = curl.args(["-H", "@-", url]).stdin(Stdio::piped()).stdout(Stdio::null()).spawn()?;
    if let Some(mut stdin) = curl.stdin.take() {
        writeln!(stdin, "Authorization: Bearer {}", token.trim())?;
    }
    if curl.wait()?.success() {
        Ok(())
    } else {
        Err(format!("failed to upload {}", file.display()).into())
    }
}

/// Handles OTA signing and matrix verification commands.
pub fn run(args: &[String]) -> Result<()> {
    match args {
        [cmd] if cmd == "keygen" => {
            let (secret, public) = generate_keypair()?;
            let mut options = fs::OpenOptions::new();
            options.create_new(true).write(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            options
                .open("scion-signing.key")?
                .write_all(encode_hex(&secret).as_bytes())?;
            options
                .open("scion-public.key")?
                .write_all(encode_hex(&public).as_bytes())?;
            println!("// Key id {}", key_id(&public));
            println!("{}", format_rust_public_key_const(&public));
        }
        [cmd, pkg, version, dest, flags @ ..] if cmd == "build" => {
            let (stage, signing) = parse_target_args(flags)?;
            let channel = stage.ota_channel().ok_or("a dev build has no OTA channel")?;
            let target = signing.target(&ScionToml::load(Path::new("."))?, channel, version)?;
            require_shipped_abi(Path::new("."))?;
            let key = read_key("SCION_SIGNING_KEY_FILE")?;
            let wasm = guest(pkg)?;
            write_bundle(Path::new(dest), &wasm, &sign_checked(&key, &target, version, &wasm)?)?;
        }
        [cmd, rest @ ..] if cmd == "publish" => {
            let report = publish(&parse_publish_args(rest)?)?;
            println!("{}", serde_json::to_string_pretty(&report)?);
        }
        [cmd, dir] if cmd == "verify" => {
            let dir = Path::new(dir);
            let wasm = fs::read(dir.join("app.wasm"))?;
            let manifest = PatchManifest::parse(&fs::read(dir.join("patch-manifest.json"))?)?;
            // What it is for is printed, not judged: this command has no device to compare with.
            verify_patch_manifest(
                &TrustedKeys::new(read_key("SCION_PUBLIC_KEY_FILE")?),
                &AppIdentity::new(
                    &manifest.app_id,
                    &manifest.channel,
                    &manifest.min_native_version,
                ),
                unix_now(),
                &manifest,
                &wasm,
                &native_abi_fingerprint(),
            )?;
            println!(
                "{} for {} on {}, native {} or newer, expires at {}",
                manifest.version,
                manifest.app_id,
                manifest.channel,
                manifest.min_native_version,
                manifest.expires_at
            );
            for (name, vp) in device_matrix() {
                let mut session = OtaSession::instantiate(
                    &wasm,
                    Box::new(scion_layout::MockTextMeasurer::new()),
                )?;
                let ops = session.init(&vp)?;
                if !ops.iter().any(|op| {
                    matches!(
                        op,
                        scion_core::MutationOp::CreateView {
                            kind: scion_core::WidgetKind::Screen,
                            ..
                        }
                    )
                }) {
                    return Err(format!("{name} produced no screen").into());
                }
                println!("{name} passed");
            }
        }
        _ => {
            return Err(format!(
                "usage: scion ota keygen | build PACKAGE VERSION DIR [--stage <s>] | verify DIR\n{PUBLISH_USAGE}"
            )
            .into());
        }
    }
    Ok(())
}
