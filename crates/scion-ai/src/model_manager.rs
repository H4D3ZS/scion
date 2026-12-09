//! Model lifecycle: atomic, checksum-verified GGUF installation ([`ModelManager`]) and a mobile
//! RAM / Jetsam guard ([`DeviceMemoryGuard`]) recommending safe context + quantization tiers and
//! reacting to OS memory-pressure callbacks.

use std::path::{Component, Path, PathBuf};

use sha2::{Digest, Sha256};

/// Error installing a model.
#[derive(Debug)]
pub enum DownloadError {
    /// Filesystem I/O error.
    Io(std::io::Error),
    /// SHA-256 of the downloaded bytes did not match the expected digest (corrupt/tampered).
    ChecksumMismatch {
        /// Expected lowercase hex digest.
        expected: String,
        /// Actual lowercase hex digest.
        actual: String,
    },
}

impl std::fmt::Display for DownloadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DownloadError::Io(e) => write!(f, "model io error: {e}"),
            DownloadError::ChecksumMismatch { expected, actual } => {
                write!(f, "model checksum mismatch: expected {expected}, got {actual}")
            }
        }
    }
}

impl std::error::Error for DownloadError {}

impl From<std::io::Error> for DownloadError {
    fn from(e: std::io::Error) -> Self {
        DownloadError::Io(e)
    }
}

/// Computes a lowercase-hex SHA-256 digest of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// Manages on-disk GGUF model weights: writes to a `.part` file, verifies SHA-256, then atomically
/// renames into place — so a partial or corrupt download is never loaded as a model.
pub struct ModelManager {
    cache_dir: PathBuf,
}

impl ModelManager {
    /// Creates a manager rooted at `cache_dir` (e.g. `~/.scion/cache/models`).
    pub fn new(cache_dir: impl Into<PathBuf>) -> Self {
        Self {
            cache_dir: cache_dir.into(),
        }
    }

    /// Final on-disk path for model `name`.
    pub fn model_path(&self, name: &str) -> PathBuf {
        self.cache_dir.join(name)
    }

    /// Partial-download path for model `name`.
    pub fn part_path(&self, name: &str) -> PathBuf {
        self.cache_dir.join(format!("{name}.part"))
    }

    /// Returns `true` when `name` is fully installed.
    pub fn is_installed(&self, name: &str) -> bool {
        self.model_path(name).is_file()
    }

    /// Installs `bytes` as model `name`, verifying SHA-256 against `expected_sha256_hex` BEFORE
    /// committing. On a checksum mismatch the `.part` file is removed and
    /// [`DownloadError::ChecksumMismatch`] is returned — a corrupt payload is never promoted to the
    /// final path. On success the verified `.part` is atomically renamed into place.
    ///
    /// This is the commit stage shared by the background network downloader (which streams bytes
    /// into the `.part` file with resume support) and host tests.
    pub fn install_bytes(
        &self,
        name: &str,
        bytes: &[u8],
        expected_sha256_hex: &str,
    ) -> Result<PathBuf, DownloadError> {
        let mut parts = Path::new(name).components();
        // A bare file name: anything else could leave the cache directory.
        if !matches!((parts.next(), parts.next()), (Some(Component::Normal(part)), None) if part == name)
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("model name {name:?} is not a file name"),
            )
            .into());
        }
        std::fs::create_dir_all(&self.cache_dir)?;
        let part = self.part_path(name);
        std::fs::write(&part, bytes)?;

        let actual = sha256_hex(bytes);
        if !actual.eq_ignore_ascii_case(expected_sha256_hex) {
            let _ = std::fs::remove_file(&part);
            return Err(DownloadError::ChecksumMismatch {
                expected: expected_sha256_hex.to_ascii_lowercase(),
                actual,
            });
        }

        let final_path = self.model_path(name);
        std::fs::rename(&part, &final_path)?;
        Ok(final_path)
    }

    /// Returns the byte length of an in-progress `.part` download (for resume), or 0.
    pub fn partial_len(&self, name: &str) -> u64 {
        std::fs::metadata(self.part_path(name))
            .map(|m| m.len())
            .unwrap_or(0)
    }
}

/// Quantization tier recommended for a device's available RAM.
///
/// Variants use the canonical GGUF quant names (`Q4_K_M`, `IQ4_XS`, `Q3_K_M`) verbatim.
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum QuantTier {
    /// Highest quality that still fits mid/high-RAM devices.
    Q4_K_M,
    /// Compact 4-bit tier for ~3 GB devices.
    IQ4_XS,
    /// Smallest 3-bit tier for the most constrained devices.
    Q3_K_M,
}

/// Snapshot of a device's physical memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceMemoryProfile {
    /// Total physical RAM in bytes.
    pub total_ram_bytes: u64,
    /// Currently available RAM in bytes (e.g. `os_proc_available_memory` on iOS).
    pub available_ram_bytes: u64,
}

impl DeviceMemoryProfile {
    /// Builds a profile from total + available bytes.
    pub fn new(total_ram_bytes: u64, available_ram_bytes: u64) -> Self {
        Self {
            total_ram_bytes,
            available_ram_bytes,
        }
    }
}

const GIB: u64 = 1024 * 1024 * 1024;

/// Recommends a safe `n_ctx` + quantization tier from available RAM, and reacts to OS
/// memory-pressure callbacks by shrinking the KV cache before iOS Jetsam / Android LMK strikes.
pub struct DeviceMemoryGuard {
    profile: DeviceMemoryProfile,
}

impl DeviceMemoryGuard {
    /// Creates a guard for an explicit device profile.
    pub fn new(profile: DeviceMemoryProfile) -> Self {
        Self { profile }
    }

    /// Returns the device profile.
    pub fn profile(&self) -> DeviceMemoryProfile {
        self.profile
    }

    /// Recommended quantization tier for the available RAM.
    pub fn recommend_quant(&self) -> QuantTier {
        let avail = self.profile.available_ram_bytes;
        if avail < GIB + GIB / 2 {
            QuantTier::Q3_K_M
        } else if avail < 3 * GIB {
            QuantTier::IQ4_XS
        } else {
            QuantTier::Q4_K_M
        }
    }

    /// Recommended maximum context length (tokens) for the available RAM.
    pub fn recommend_n_ctx(&self) -> u32 {
        let avail = self.profile.available_ram_bytes;
        if avail < GIB + GIB / 2 {
            1024
        } else if avail < 3 * GIB {
            2048
        } else if avail < 6 * GIB {
            4096
        } else {
            8192
        }
    }

    /// Computes a shrunken context length to apply on an OS low-memory warning (halved, floored at
    /// 512) so the KV cache is reduced before the app is terminated.
    pub fn kv_ctx_after_memory_warning(&self, current_n_ctx: u32) -> u32 {
        (current_n_ctx / 2).max(512)
    }

    /// Whether idle models should be unloaded on a memory warning (true on constrained devices).
    pub fn should_unload_idle_on_warning(&self) -> bool {
        self.profile.available_ram_bytes < 3 * GIB
    }
}
