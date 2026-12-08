//! Signing and verification of interpreted screen updates.
use crate::{
    verify::device_matrix,
    web::{Result, guest},
};
use scion_ota::{
    OtaSession, decode_hex_32, encode_hex, format_rust_public_key_const, generate_keypair,
    sign_patch, verify_patch_manifest,
};
use scion_wasm_abi::native_abi_fingerprint;
use std::{fs, io::Write, path::Path};

fn read_key(var: &str) -> Result<[u8; 32]> {
    Ok(decode_hex_32(
        fs::read_to_string(std::env::var(var)?)?.trim(),
    )?)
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
            println!("{}", format_rust_public_key_const(&public));
        }
        [cmd, pkg, version, dest] if cmd == "build" => {
            if fs::read_to_string("scion-abi.lock")?.trim() != native_abi_fingerprint() {
                return Err("native ABI changed since ship".into());
            }
            let key = read_key("SCION_SIGNING_KEY_FILE")?;
            let wasm = guest(pkg)?;
            let manifest = sign_patch(&key, version, &wasm);
            let dest = Path::new(dest);
            fs::create_dir_all(dest)?;
            fs::write(dest.join("app.wasm"), wasm)?;
            fs::write(
                dest.join("patch-manifest.json"),
                serde_json::to_vec_pretty(&manifest)?,
            )?;
        }
        [cmd, dir] if cmd == "verify" => {
            let dir = Path::new(dir);
            let wasm = fs::read(dir.join("app.wasm"))?;
            let manifest = serde_json::from_slice(&fs::read(dir.join("patch-manifest.json"))?)?;
            verify_patch_manifest(
                &read_key("SCION_PUBLIC_KEY_FILE")?,
                &manifest,
                &wasm,
                &native_abi_fingerprint(),
            )?;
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
        _ => return Err("usage: scion ota keygen | build PACKAGE VERSION DIR | verify DIR".into()),
    }
    Ok(())
}
