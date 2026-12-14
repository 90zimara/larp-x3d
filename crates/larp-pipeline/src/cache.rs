use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::Converter;

/// Identifies one conversion result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CacheKey(blake3::Hash);

impl CacheKey {
    pub fn new(converter: &dyn Converter, input: &[u8]) -> Self {
        let mut h = blake3::Hasher::new();
        h.update(converter.id().as_bytes());
        h.update(&[0]);
        h.update(&converter.version().to_le_bytes());
        h.update(input);
        CacheKey(h.finalize())
    }

    pub fn to_hex(&self) -> String {
        self.0.to_hex().to_string()
    }
}

/// Content-addressed store under the user's cache directory.
#[derive(Debug, Clone)]
pub struct Cache {
    root: PathBuf,
}

impl Cache {
    /// Opens (creating) a cache at `root`. Refuses locations inside the repo.
    pub fn open(root: impl Into<PathBuf>) -> Result<Self> {
        let root = root.into();
        larp_core::ensure_outside_repo(&root)?;
        std::fs::create_dir_all(&root).with_context(|| format!("creating {}", root.display()))?;
        Ok(Cache { root })
    }

    pub fn path_for(&self, key: &CacheKey) -> PathBuf {
        let hex = key.to_hex();
        self.root.join(&hex[..2]).join(&hex[2..])
    }

    /// Returns the cached output for `input`, converting it first if needed.
    pub fn get_or_convert(&self, converter: &dyn Converter, input: &[u8]) -> Result<PathBuf> {
        let looking = larp_tracy::zone!("cache: look up");
        let key = CacheKey::new(converter, input);
        let path = self.path_for(&key);
        let found = path.is_file();
        drop(looking);
        if found {
            tracing::trace!(converter = converter.id(), key = %key.to_hex(), "cache: hit");
            return Ok(path);
        }
        let output = converter
            .convert(input)
            .with_context(|| format!("converter {} v{}", converter.id(), converter.version()))?;
        self.store(&key, &output)?;
        Ok(path)
    }

    /// Publishes a finished conversion under `key`, write-then-rename so readers never see
    /// partial output. The caller keeps its output whatever this returns: a failed write
    /// (a full disk, a locked file) need not lose the conversion (after skuza-oss/vodka 0.7.1,
    /// `LARP_SHADER_CACHE_KEEP`).
    pub fn store(&self, key: &CacheKey, output: &[u8]) -> Result<()> {
        let _zone = larp_tracy::zone!("cache: write");
        let path = self.path_for(key);
        let dir = path.parent().expect("hashed path has a parent");
        std::fs::create_dir_all(dir)?;
        let (tmp, mut file) = create_tmp(dir)?;
        let written = file.write_all(output);
        drop(file);
        let published = written.and_then(|()| std::fs::rename(&tmp, &path));
        if published.is_err() {
            let _ = std::fs::remove_file(&tmp);
            // Another process (the precompile, a second run) may have published the same key
            // while this one converted, and still hold it open, so the rename fails though the
            // file is there and whole: a hit (LarpCity #2219, via larp-frontier).
            if path.is_file() {
                return Ok(());
            }
        }
        published?;
        Ok(())
    }
}

static TMP_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn tempfile_in(dir: &Path) -> PathBuf {
    let n = TMP_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    dir.join(format!(".tmp-{}-{n}", std::process::id()))
}

/// A new temporary file in `dir`: a stale `.tmp-*` left by an earlier
/// process of the same id (one that crashed mid-write) is stepped over to
/// the next name, not taken as this conversion's failure (larpcity/larp #2161).
fn create_tmp(dir: &Path) -> std::io::Result<(PathBuf, std::fs::File)> {
    loop {
        let tmp = tempfile_in(dir);
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp) {
            Ok(file) => return Ok((tmp, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tmp_tests {
    use super::*;

    #[test]
    fn a_stale_tmp_file_is_stepped_over() {
        let dir = std::env::temp_dir().join(format!("larp-cache-tmp-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let base = TMP_COUNTER.load(std::sync::atomic::Ordering::Relaxed);
        // The next names this process would take, held by "a crashed run".
        for i in base..base + 64 {
            std::fs::write(dir.join(format!(".tmp-{}-{i}", std::process::id())), b"junk").unwrap();
        }
        let (tmp, file) = create_tmp(&dir).expect("a stale .tmp file must not fail the write");
        drop(file);
        assert!(std::fs::read(&tmp).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The key's file published by another process while this one converted, and held open
    /// there (so the rename onto it fails): a hit, not an error.
    #[cfg(windows)]
    #[test]
    fn a_file_published_meanwhile_is_a_hit() {
        use std::os::windows::fs::OpenOptionsExt;
        struct Racing(std::sync::Mutex<Option<std::fs::File>>, PathBuf);
        impl Converter for Racing {
            fn id(&self) -> &'static str {
                "test.racing"
            }
            fn version(&self) -> u32 {
                1
            }
            fn convert(&self, _: &[u8]) -> anyhow::Result<Vec<u8>> {
                std::fs::create_dir_all(self.1.parent().unwrap())?;
                std::fs::write(&self.1, b"theirs")?;
                // Held open with reads shared only: no rename onto it.
                let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(&self.1)?;
                *self.0.lock().unwrap() = Some(held);
                Ok(b"ours".to_vec())
            }
        }
        let dir = std::env::temp_dir().join(format!("larp-cache-race-test-{}", std::process::id()));
        let cache = Cache::open(&dir).unwrap();
        let probe = Racing(Default::default(), PathBuf::new());
        let path = cache.path_for(&CacheKey::new(&probe, b"in"));
        let racing = Racing(Default::default(), path.clone());
        assert_eq!(cache.get_or_convert(&racing, b"in").unwrap(), path);
        drop(racing);
        assert_eq!(std::fs::read(&path).unwrap(), b"theirs");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
