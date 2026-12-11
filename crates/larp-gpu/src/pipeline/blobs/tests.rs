use std::cell::RefCell;
use std::fs;

use windows::Win32::Foundation::{E_ABORT, E_FAIL, E_INVALIDARG};

use super::*;

const PSO: &str = "0123456789abcdef0123456789abcdef";
const A: WindowsIdentity = WindowsIdentity {
    adapter: [0xA1; 32],
    driver: 10,
    pix: false,
    sdk: 620,
};
const BLOB_A: &[u8] = b"driver blob made by A";
const BLOB_B: &[u8] = b"driver blob made by B";

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target")
            .join(format!("larp-pso-test-{}-{nonce}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Call<T> {
    Accepted(T),
    Rejected(T),
    Compiled,
}

#[derive(Default)]
struct Driver(RefCell<Vec<Call<Vec<u8>>>>);

impl Driver {
    fn request(&self, store: &Store, own: &[u8], warmup: bool) -> bool {
        let (result, skipped) = unless_on_disk(warmup, || {
            pipeline_in(
                Some(store),
                PSO,
                "graphics",
                |cached| {
                    let mut calls = self.0.borrow_mut();
                    match cached {
                        Some(cached) if cached == own => {
                            calls.push(Call::Accepted(cached.to_vec()))
                        }
                        Some(cached) => {
                            calls.push(Call::Rejected(cached.to_vec()));
                            return Err(E_INVALIDARG.into());
                        }
                        None => calls.push(Call::Compiled),
                    }
                    Ok(Arc::<[u8]>::from(own))
                },
                |pso| Ok(pso.clone()),
            )
        });
        if skipped {
            assert_eq!(result.unwrap_err().code(), E_ABORT);
        } else {
            assert_eq!(&*result.unwrap(), own);
        }
        skipped
    }

    fn assert_calls(&self, expected: &[Call<&[u8]>]) {
        let calls = self.0.take();
        let actual: Vec<_> = calls
            .iter()
            .map(|call| match call {
                Call::Accepted(blob) => Call::Accepted(blob.as_slice()),
                Call::Rejected(blob) => Call::Rejected(blob.as_slice()),
                Call::Compiled => Call::Compiled,
            })
            .collect();
        assert_eq!(actual, expected);
    }
}

fn disk(root: &Path, identity: WindowsIdentity) -> Store {
    Store::new(root, Scope::NativeWindows(Some(identity)))
}

fn entry(store: &Store) -> PathBuf {
    path_of(store.entries.as_deref().unwrap(), PSO)
}

fn await_persistence(store: &Store, blob: &[u8]) {
    let path = entry(store);
    let bytes = [header(blob).as_slice(), blob].concat();
    let began = Instant::now();
    loop {
        if fs::read(&path).is_ok_and(|actual| actual == bytes) {
            break;
        }
        assert!(
            began.elapsed() < Duration::from_secs(5),
            "entry did not reach disk: {path:?}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn a_b_a(identity_b: WindowsIdentity) {
    let scratch = Scratch::new();
    let driver = Driver::default();

    let a = disk(&scratch.0, A);
    assert!(
        !driver.request(&a, BLOB_A, true),
        "A's initial warmup must miss"
    );
    driver.assert_calls(&[Call::Compiled]);
    await_persistence(&a, BLOB_A);
    drop(a);

    let b = disk(&scratch.0, identity_b);
    assert!(
        !b.on_disk(PSO),
        "A's on-disk blob must not be a warmup hit for B"
    );
    assert!(!driver.request(&b, BLOB_B, true));
    driver.assert_calls(&[Call::Compiled]);
    await_persistence(&b, BLOB_B);
    drop(b);

    // Reopen with empty in-memory queues. Both entries must survive on disk.
    let a = disk(&scratch.0, A);
    let b = disk(&scratch.0, identity_b);
    for (store, blob) in [(&a, BLOB_A), (&b, BLOB_B)] {
        assert!(
            driver.request(store, blob, true),
            "warmup must find this configuration's file"
        );
        driver.assert_calls(&[]);
        assert!(!driver.request(store, blob, false));
        driver.assert_calls(&[Call::Accepted(blob)]);
    }
}

#[test]
fn adapter_change_preserves_both_blob_sets() {
    a_b_a(WindowsIdentity {
        adapter: [0xB2; 32],
        ..A
    });
}

#[test]
fn driver_change_preserves_both_blob_sets() {
    a_b_a(WindowsIdentity { driver: 20, ..A });
}

#[test]
fn runtime_change_preserves_both_blob_sets() {
    a_b_a(WindowsIdentity { sdk: 722, ..A });
}

#[test]
fn pix_change_preserves_both_blob_sets() {
    a_b_a(WindowsIdentity { pix: true, ..A });
}

#[test]
fn legacy_windows_blobs_are_ignored_and_incomplete_identity_reuses_only_memory() {
    let scratch = Scratch::new();
    let driver = Driver::default();
    let legacy_blobs = [
        ("blobs", b"legacy default blob".as_slice()),
        ("blobs-pix", b"legacy PIX blob".as_slice()),
    ];
    for (folder, blob) in legacy_blobs {
        write(&scratch.0.join(folder), PSO, blob, false);
    }

    let memory = Store::new(&scratch.0, Scope::NativeWindows(None));
    assert!(memory.entries.is_none());
    assert!(!driver.request(&memory, BLOB_A, true));
    driver.assert_calls(&[Call::Compiled]);
    assert!(driver.request(&memory, BLOB_A, true));
    assert!(!driver.request(&memory, BLOB_A, false));
    driver.assert_calls(&[Call::Accepted(BLOB_A)]);
    drop(memory);

    let next_process = Store::new(&scratch.0, Scope::NativeWindows(None));
    assert!(!next_process.on_disk(PSO));
    assert_eq!(
        fs::read_dir(&scratch.0).unwrap().count(),
        legacy_blobs.len()
    );
    assert!(!driver.request(&next_process, BLOB_B, false));
    driver.assert_calls(&[Call::Compiled]);

    for pix in [false, true] {
        let store = disk(&scratch.0, WindowsIdentity { pix, ..A });
        assert!(!driver.request(&store, BLOB_A, true));
        driver.assert_calls(&[Call::Compiled]);
        await_persistence(&store, BLOB_A);
    }
    for (folder, blob) in legacy_blobs {
        assert_eq!(
            fs::read(path_of(&scratch.0.join(folder), PSO)).unwrap(),
            [header(blob).as_slice(), blob].concat()
        );
    }
}

#[test]
fn first_native_scope_adopts_legacy_blobs_once() {
    let scratch = Scratch::new();
    write(&scratch.0.join("blobs"), PSO, BLOB_A, false);
    let a = Store::new(&scratch.0, Scope::NativeWindows(Some(A)));
    let a_dir = a.entries.clone().unwrap();
    assert!(adopt_legacy(&scratch.0, &a_dir));
    assert!(a.on_disk(PSO) && !scratch.0.join("blobs").exists());
    let b = Store::new(&scratch.0, Scope::NativeWindows(Some(WindowsIdentity { sdk: 722, ..A })));
    assert!(!adopt_legacy(&scratch.0, b.entries.as_deref().unwrap()));
    assert!(!b.on_disk(PSO));
    assert!(!adopt_legacy(&scratch.0, &a_dir), "nothing to adopt twice");
}

#[test]
fn corrupt_or_refused_blob_is_repaired_once_and_other_scope_stays_warm() {
    let scratch = Scratch::new();
    let driver = Driver::default();
    let identity_b = WindowsIdentity { driver: 20, ..A };
    for (identity, blob) in [(A, BLOB_A), (identity_b, BLOB_B)] {
        let store = disk(&scratch.0, identity);
        driver.request(&store, blob, false);
        driver.assert_calls(&[Call::Compiled]);
        await_persistence(&store, blob);
    }

    let a = disk(&scratch.0, A);
    let path = entry(&a);
    let mut broken = fs::read(&path).unwrap();
    broken[HEADER] ^= 1;
    fs::write(&path, broken).unwrap();
    assert!(
        a.on_disk(PSO),
        "prewarm stat still sees a file of the expected size"
    );
    driver.request(&a, BLOB_A, false);
    driver.assert_calls(&[Call::Compiled]); // The failed checksum stopped the driver call.
    await_persistence(&a, BLOB_A);
    drop(a);

    let a = disk(&scratch.0, A);
    driver.request(&a, BLOB_A, false);
    driver.assert_calls(&[Call::Accepted(BLOB_A)]);

    let incompatible = b"intact blob the test driver will reject";
    write(a.entries.as_deref().unwrap(), PSO, incompatible, true);
    driver.request(&a, BLOB_A, false);
    driver.assert_calls(&[Call::Rejected(incompatible), Call::Compiled]);
    await_persistence(&a, BLOB_A);
    drop(a);

    let a = disk(&scratch.0, A);
    let b = disk(&scratch.0, identity_b);
    driver.request(&a, BLOB_A, false);
    driver.request(&b, BLOB_B, false);
    driver.assert_calls(&[Call::Accepted(BLOB_A), Call::Accepted(BLOB_B)]);
}

#[test]
fn wine_preserves_existing_blob_paths_and_reads() {
    let scratch = Scratch::new();
    let driver = Driver::default();
    let build = "0123456789abcdef";
    for (pix, vkd3d, folder) in [
        (false, None, "blobs"),
        (false, Some(build), "blobs-0123456789abcdef"),
        (true, Some(build), "blobs-pix"),
    ] {
        let legacy = scratch.0.join(folder);
        write(&legacy, PSO, BLOB_A, false);
        let store = Store::new(&scratch.0, Scope::Wine { pix, vkd3d });
        assert_eq!(store.entries.as_deref(), Some(legacy.as_path()));
        assert!(driver.request(&store, BLOB_A, true));
        driver.assert_calls(&[]);
        driver.request(&store, BLOB_A, false);
        driver.assert_calls(&[Call::Accepted(BLOB_A)]);
    }
}

#[test]
fn blob_only_never_compiles_and_says_so() {
    let scratch = Scratch::new();
    let store = disk(&scratch.0, A);
    let compiled = std::cell::Cell::new(0);
    let ask = |on: bool| {
        blob_only(on, || {
            let made = pipeline_in(
                Some(&store),
                PSO,
                "mesh",
                |cached| {
                    if cached.is_none() {
                        compiled.set(compiled.get() + 1);
                    }
                    Ok(Arc::<[u8]>::from(BLOB_A))
                },
                |pso| Ok(pso.clone()),
            );
            (made.is_ok(), passed_over())
        })
    };
    // No entry: left unmade, passed over (not a refusal), nothing compiled.
    assert_eq!(ask(true), ((false, true), true));
    assert_eq!(compiled.get(), 0);
    assert_eq!(take_scratch(), None);
    // Off: compiled from scratch, said as such, its blob kept.
    assert_eq!(ask(false), ((true, false), false));
    assert_eq!(compiled.get(), 1);
    assert_eq!(take_scratch().map(|(kind, _)| kind), Some("mesh"));
    assert_eq!(take_scratch(), None);
    // With its blob there: made from it under blob_only too.
    assert_eq!(ask(true), ((true, false), false));
    assert_eq!(compiled.get(), 1);
}

/// What `amdxc64.dll` did in #296: a null read inside the driver's compile.
fn compiler_fault() -> ! {
    // SAFETY: not safe: reads address 8 on purpose, for the compiler guard to catch.
    unsafe { std::ptr::read_volatile(std::ptr::without_provenance::<u32>(8)) };
    unreachable!("address 8 was read")
}

/// A driver compiler fault under the guard (#296) ends that pipeline's creation in `E_FAIL`, once
/// per attempt (its cached blob's load, then one make), never in a loop, and writes no entry:
/// the maker then keeps "no host pipeline" as its answer for the run (`make::Pending::make`).
#[test]
fn a_guarded_compiler_fault_fails_once_per_attempt() {
    let scratch = Scratch::new();
    let store = disk(&scratch.0, A);
    let attempts = std::cell::Cell::new(Vec::new());
    let faulting = || {
        guard::guarded_for_test(|| {
            pipeline_in(
                Some(&store),
                PSO,
                "graphics",
                |cached| -> windows::core::Result<Arc<[u8]>> {
                    let mut seen = attempts.take();
                    seen.push(if cached.is_some() { "load" } else { "make" });
                    attempts.set(seen);
                    compiler_fault()
                },
                |pso| Ok(pso.clone()),
            )
        })
    };
    let made_whole = || {
        pipeline_in(Some(&store), PSO, "graphics", |_| Ok(Arc::<[u8]>::from(BLOB_A)), |pso| {
            Ok(pso.clone())
        })
    };
    // No blob: one make, caught.
    assert_eq!(faulting().unwrap_err().code(), E_FAIL);
    assert_eq!(attempts.take(), ["make"]);
    assert!(!store.on_disk(PSO), "a faulted pipeline leaves no entry");
    // A blob from an earlier make: its load faults, then one make, both caught.
    assert_eq!(&*made_whole().unwrap(), BLOB_A);
    await_persistence(&store, BLOB_A);
    assert_eq!(faulting().unwrap_err().code(), E_FAIL);
    assert_eq!(attempts.take(), ["load", "make"]);
    // The guard is off again outside: a normal creation passes its result through.
    assert_eq!(&*made_whole().unwrap(), BLOB_A);
}

/// `LARP_DRIVER_CACHE_OPEN`: one compile without a blob, at the menu only; in
/// the world nothing, and the once is left for the menu (never spent there).
#[test]
fn the_driver_cache_is_opened_once_and_never_in_the_world() {
    let once = std::sync::Once::new();
    let compiled = std::cell::Cell::new(Vec::new());
    let create = |cached: Option<&[u8]>| -> windows::core::Result<()> {
        let mut seen = compiled.take();
        seen.push(cached.is_some());
        compiled.set(seen);
        Ok(())
    };
    assert!(!open_driver_cache_in(&once, true, &create));
    assert!(!once.is_completed());
    assert!(open_driver_cache_in(&once, false, &create));
    assert!(!open_driver_cache_in(&once, false, &create));
    assert_eq!(compiled.take(), [false], "one compile, without its blob");
}
