use super::*;

/// A cache folder of its own under the temporary folder, removed at the end.
struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let n = std::time::SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("larp-prune-{name}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Root(dir)
    }

    fn file(&self, rel: &str, bytes: usize, days_ago: u64) -> PathBuf {
        let path = self.0.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, vec![7u8; bytes]).unwrap();
        set_time(&path, ago(days_ago)).unwrap();
        path
    }

    /// A set of the new layout with one entry, its marker `days_ago` old
    /// (first marked `since` days ago).
    fn set(&self, rel: &str, bytes: usize, days_ago: u64, since: u64) -> PathBuf {
        self.file(&format!("{rel}/ab/cdef"), bytes, days_ago);
        let dir = self.0.join(rel);
        let secs = ago(since).duration_since(UNIX_EPOCH).unwrap().as_secs();
        std::fs::write(dir.join(MARKER), format!("{secs}\n")).unwrap();
        set_time(&dir.join(MARKER), ago(days_ago)).unwrap();
        dir
    }

    /// A folder (of the old layouts, no marker) and its subfolders dated `days_ago`.
    fn age(&self, rel: &str, days_ago: u64) {
        let dir = self.0.join(rel);
        for (_, sub) in subdirs(&dir) {
            set_time(&sub, ago(days_ago)).unwrap();
        }
        set_time(&dir, ago(days_ago)).unwrap();
    }

    fn has(&self, rel: &str) -> bool {
        self.0.join(rel).exists()
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn ago(days: u64) -> SystemTime {
    SystemTime::now() - DAY * days as u32
}

fn options(current: Vec<(PathBuf, Option<Used>)>) -> Options {
    Options { dry: false, max_bytes: None, current, now: SystemTime::now() }
}

const A: &str = "shaders/aaaaaaaaaaaaaaaa";
const B: &str = "shaders/bbbbbbbbbbbbbbbb";
const C: &str = "shaders/cccccccccccccccc";
const D: &str = "shaders/dddddddddddddddd";

#[test]
fn keeps_only_the_current_set() {
    let r = Root::new("sets");
    let a = r.set(A, 100, 0, 0);
    r.set(B, 100, 0, 1);
    r.set(C, 100, 20, 20);
    r.set(D, 100, 5, 5);
    // The layout before 1.3: entry folders straight under shaders.
    r.file("shaders/0f/0123", 100, 30);
    r.file("shaders/e1/4567", 100, 30);
    r.age("shaders/0f", 30);
    r.age("shaders/e1", 30);
    let report = prune(&r.0, &options(vec![(a, None)]));
    assert!(r.has(A), "current");
    assert!(!r.has(B) && !r.has(C) && !r.has(D), "other translators and switch combinations, however recent");
    assert!(!r.has("shaders/0f") && !r.has("shaders/e1"), "the old layout");
    assert_eq!(report.sets.len(), 4, "{report:?}");
    assert!(report.freed >= 500, "{report:?}");
    assert!(report.line().contains("freed"), "{}", report.line());
}

#[test]
fn without_a_run_the_newest_set_is_the_current_one() {
    let r = Root::new("cli");
    r.set(A, 10, 30, 30);
    r.set(B, 10, 31, 40);
    r.set(C, 10, 50, 50);
    prune(&r.0, &options(Vec::new()));
    // A is kept though a month old (the player has not played since).
    assert!(r.has(A));
    assert!(!r.has(B) && !r.has(C));
}

#[test]
fn old_driver_folders_go() {
    let r = Root::new("drivers");
    let now = r.set("pipelines/blobs-windows-v1-aa-0000000000000002-plain-sdk620", 10, 0, 0);
    r.set("pipelines/blobs-windows-v1-aa-0000000000000001-plain-sdk620", 10, 3, 3);
    r.set("pipelines/blobs-windows-v1-aa-0000000000000000-plain-sdk620", 10, 9, 9);
    r.file("pipelines/blobs/12/3456", 10, 60);
    r.age("pipelines/blobs", 60);
    // The pipeline lists beside the folders stay.
    r.file("pipelines/created-pipelines.bin", 10, 60);
    r.file("pipelines/chunk-pipelines.txt", 10, 60);
    prune(&r.0, &options(vec![(now, None)]));
    assert!(r.has("pipelines/blobs-windows-v1-aa-0000000000000002-plain-sdk620"));
    assert!(!r.has("pipelines/blobs-windows-v1-aa-0000000000000001-plain-sdk620"));
    assert!(!r.has("pipelines/blobs-windows-v1-aa-0000000000000000-plain-sdk620"));
    assert!(!r.has("pipelines/blobs"));
    assert!(r.has("pipelines/created-pipelines.bin") && r.has("pipelines/chunk-pipelines.txt"));
}

#[test]
fn over_the_cap_the_least_recently_read_pipelines_go() {
    let r = Root::new("cap");
    let a = r.set(A, 1000, 0, 0);
    let old_shader = r.file(&format!("{A}/01/old"), 1000, 90);
    let p = r.set("pipelines/blobs-x", 10, 0, 0);
    let oldest = r.file("pipelines/blobs-x/01/oldest", 1000, 40);
    let older = r.file("pipelines/blobs-x/02/older", 1000, 30);
    let old = r.file("pipelines/blobs-x/03/old", 1000, 20);
    let in_use = r.file("pipelines/blobs-x/04/in-use", 1000, 2);
    let mut o = options(vec![(a.clone(), None), (p.clone(), None)]);
    // About 6 KB there: a cap of 4.5 KB takes the two least recently read.
    o.max_bytes = Some(4500);
    let report = prune(&r.0, &o);
    assert!(!oldest.exists() && !older.exists(), "{report:?}");
    assert!(old.exists() && in_use.exists());
    assert_eq!(report.trimmed, 2);
    // A cap nothing old is left for: what was read this week and the shader set stay.
    let mut o = options(vec![(a, None), (p, None)]);
    o.max_bytes = Some(1);
    prune(&r.0, &o);
    assert!(!old.exists());
    assert!(in_use.exists() && old_shader.exists() && r.has(A));
}

#[test]
fn old_pipelines_in_the_current_folder_go_once_watched_long_enough() {
    let r = Root::new("orphans");
    let p = r.set("pipelines/blobs-x", 10, 0, 0);
    let old = r.file("pipelines/blobs-x/01/old", 10, ORPHAN_DAYS + 10);
    let read = r.file("pipelines/blobs-x/02/read", 10, 3);
    // Watched for 30 days only: nothing goes.
    let watched_30 = Used { last: ago(1), since: ago(30) };
    prune(&r.0, &options(vec![(p.clone(), Some(watched_30))]));
    assert!(old.exists() && read.exists());
    // Watched for 100 days, the run before a day ago: the entry no run read for 60 days before it goes.
    let watched_100 = Used { last: ago(1), since: ago(100) };
    let report = prune(&r.0, &options(vec![(p.clone(), Some(watched_100))]));
    assert!(!old.exists() && read.exists());
    assert_eq!(report.entries, 1);
    assert!(p.join(MARKER).exists());
}

#[test]
fn shader_entries_of_the_current_set_stay_however_old() {
    let r = Root::new("shader-entries");
    let a = r.set(A, 10, 0, 0);
    let entry = r.file(&format!("{A}/0a/very-old"), 10, 400);
    prune(&r.0, &options(vec![(a, Some(Used { last: ago(1), since: ago(300) }))]));
    assert!(entry.exists());
}

#[test]
fn a_crashs_temporary_files_go() {
    let r = Root::new("tmp");
    let a = r.set(A, 10, 0, 0);
    let p = r.set("pipelines/blobs-x", 10, 0, 0);
    let stale = r.file(&format!("{A}/ab/.tmp-123-4"), 10, 2);
    let stale_blob = r.file("pipelines/blobs-x/ab/cd.123.tmp", 10, 2);
    let fresh = r.file(&format!("{A}/ab/.tmp-123-5"), 10, 0);
    prune(&r.0, &options(vec![(a, None), (p, None)]));
    assert!(!stale.exists() && !stale_blob.exists());
    assert!(fresh.exists());
}

#[test]
fn dry_deletes_nothing_and_says_the_same() {
    let r = Root::new("dry");
    let a = r.set(A, 100, 0, 0);
    r.set(B, 100, 1, 1);
    r.set(C, 100, 2, 2);
    let stale = r.file(&format!("{A}/ab/.tmp-1-1"), 10, 2);
    let mut o = options(vec![(a.clone(), None)]);
    o.dry = true;
    let dry = prune(&r.0, &o);
    assert!(r.has(B) && r.has(C) && stale.exists());
    assert!(dry.line().contains("would free"), "{}", dry.line());
    let done = prune(&r.0, &options(vec![(a, None)]));
    assert!(!r.has(B) && !r.has(C) && !stale.exists());
    assert_eq!((dry.freed, dry.sets.len(), dry.entries), (done.freed, done.sets.len(), done.entries));
}

#[test]
fn only_larps_own_folders_are_deleted() {
    let r = Root::new("own");
    let a = r.set(A, 10, 0, 0);
    // Not sets: other folders and files of the cache folder, a 16-digit folder with no entries or marker.
    r.file("images/larp-image-0123456789abcdef.dll", 10, 400);
    r.file("dstorage/data.bin", 10, 400);
    r.file("shaders/notes/readme.txt", 10, 400);
    r.file("shaders/eeeeeeeeeeeeeeee/readme.txt", 10, 400);
    r.file("pipelines/other/x.bin", 10, 400);
    r.file("downloads/runtime.zip", 10, 400);
    prune(&r.0, &options(vec![(a, None)]));
    for rel in [
        "images/larp-image-0123456789abcdef.dll",
        "dstorage/data.bin",
        "shaders/notes/readme.txt",
        "shaders/eeeeeeeeeeeeeeee/readme.txt",
        "pipelines/other/x.bin",
        "downloads/runtime.zip",
    ] {
        assert!(r.has(rel), "{rel}");
    }
}

#[test]
fn a_marker_keeps_when_it_was_first_written() {
    let r = Root::new("marker");
    let dir = r.0.join(A);
    std::fs::create_dir_all(&dir).unwrap();
    assert_eq!(mark_used(&dir), None);
    assert!(read_marker(&dir.join(MARKER)).is_some());
    // As if first marked 10 days ago and last used 3 days ago.
    let first = ago(10).duration_since(UNIX_EPOCH).unwrap().as_secs();
    std::fs::write(dir.join(MARKER), format!("{first}\n")).unwrap();
    set_time(&dir.join(MARKER), ago(3)).unwrap();
    let before = mark_used(&dir).unwrap();
    assert!(before.last < SystemTime::now() - DAY * 2);
    assert_eq!(before.since.duration_since(UNIX_EPOCH).unwrap().as_secs(), first);
    // The new marker keeps when it was first written.
    assert_eq!(read_marker(&dir.join(MARKER)).unwrap().since.duration_since(UNIX_EPOCH).unwrap().as_secs(), first);
    let now = read_marker(&dir.join(MARKER)).unwrap();
    assert!(now.last > SystemTime::now() - DAY);
}

#[test]
fn the_switches() {
    assert_eq!(Mode::parse(None), Mode::On);
    assert_eq!(Mode::parse(Some("1")), Mode::On);
    assert_eq!(Mode::parse(Some("0")), Mode::Off);
    assert_eq!(Mode::parse(Some(" dry ")), Mode::Dry);
    assert_eq!(max_bytes(None), Some(DEFAULT_MAX_GB << 30));
    assert_eq!(max_bytes(Some("junk")), Some(DEFAULT_MAX_GB << 30));
    assert_eq!(max_bytes(Some("0")), None);
    assert_eq!(max_bytes(Some("1.5")), Some(3 << 29));
    assert!(Report::default().line().contains("nothing old"));
}
