//! `larp zip-logs`: the newest logs, the game's settings.ini and crash notes and the
//! launcher's settings in one `.zip` for a bug report, with the Windows user name taken out
//! of every path in them (`C:\Users\<user>`).
//!
//! From cuddlyblanket/larp-frontier (`ziplogs.rs`), fitted to larp-dilih's folders: the
//! logs of `LARP_LOG_DIR`, the launcher's (`%LOCALAPPDATA%\larp-launcher\logs`) and the
//! program's own `logs`; settings.ini and crashes.log under `LARP_DATA_DIR`'s titles;
//! launcher.ini and the `.ini` files beside larp.exe (controls.ini, bindings.ini).

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};

/// The newest logs of each folder taken.
const NEWEST_LOGS: usize = 8;

/// `input` with `C:\Users\<user>` (any case, either slash) made `C:\Users\<user>`.
fn sanitize_text(input: &str) -> String {
    let Ok(user) = std::env::var("USERNAME") else { return input.to_owned() };
    redact(input, &user)
}

fn redact(input: &str, user: &str) -> String {
    if user.len() < 2 {
        return input.to_owned();
    }
    // ASCII lower case keeps every byte where it was: indices into `lower` are `input`'s.
    let lower = input.to_ascii_lowercase();
    let user_lc = user.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let (mut at, mut i) = (0, 0);
    while i < lower.len() {
        if !lower.is_char_boundary(i) {
            i += 1;
            continue;
        }
        let rest = &lower[i..];
        let hit = ["users\\", "users/"].iter().find_map(|p| rest.strip_prefix(p).filter(|r| r.starts_with(&user_lc)).map(|_| p.len()));
        if let Some(n) = hit {
            let end = i + n + user_lc.len();
            if lower[end..].chars().next().is_none_or(|c| !c.is_alphanumeric()) {
                out.push_str(&input[at..i + n]);
                out.push_str("<user>");
                (at, i) = (end, end);
                continue;
            }
        }
        i += 1;
    }
    out.push_str(&input[at..]);
    out
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Writes a standard uncompressed (Store) ZIP file containing `(name, bytes)` entries.
/// The text of a log or settings file whatever its encoding: UTF-16 by its
/// byte order mark (LE or BE), UTF-8 without its mark, and anything else as
/// UTF-8 with the bytes that are not UTF-8 replaced, so no file is left out of
/// the zip for its encoding. A UTF-16 file cut off after an odd byte ends
/// in U+FFFD for it.
fn decode_text(bytes: &[u8]) -> String {
    let utf16 = |rest: &[u8], word: fn([u8; 2]) -> u16| {
        let words = rest.chunks_exact(2).map(|c| word([c[0], c[1]]));
        let mut text: String = char::decode_utf16(words)
            .map(|c| c.unwrap_or('\u{FFFD}'))
            .collect();
        if !rest.len().is_multiple_of(2) {
            text.push('\u{FFFD}');
        }
        text
    };
    match bytes {
        [0xFF, 0xFE, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, u16::from_be_bytes),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// Adds the file at `path`, decoded ([`decode_text`]) and redacted
/// ([`sanitize_text`]), to `entries` as `zip_name`; a file that cannot be
/// read is left out.
fn add_text_file(entries: &mut Vec<(String, Vec<u8>)>, zip_name: String, path: &Path) {
    if let Ok(bytes) = fs::read(path) {
        let clean = sanitize_text(&decode_text(&bytes));
        entries.push((zip_name, clean.into_bytes()));
    }
}

fn write_zip(dest: &Path, entries: &[(String, Vec<u8>)]) -> Result<()> {
    let mut f = File::create(dest).with_context(|| format!("creating {}", dest.display()))?;
    let mut central = Vec::new();
    let mut offset = 0u32;

    for (name, data) in entries {
        let name_bytes = name.as_bytes();
        let crc = crc32(data);
        let size = data.len() as u32;

        // Local file header
        let mut local = Vec::with_capacity(30 + name_bytes.len());
        local.extend_from_slice(&0x0403_4B50u32.to_le_bytes());
        local.extend_from_slice(&20u16.to_le_bytes()); // version needed
        local.extend_from_slice(&0u16.to_le_bytes()); // flags
        local.extend_from_slice(&0u16.to_le_bytes()); // method = Store
        local.extend_from_slice(&0u16.to_le_bytes()); // mod time
        local.extend_from_slice(&0u16.to_le_bytes()); // mod date
        local.extend_from_slice(&crc.to_le_bytes());
        local.extend_from_slice(&size.to_le_bytes());
        local.extend_from_slice(&size.to_le_bytes());
        local.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        local.extend_from_slice(&0u16.to_le_bytes()); // extra len
        local.extend_from_slice(name_bytes);

        f.write_all(&local)?;
        f.write_all(data)?;

        // Central directory header
        central.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes()); // version made by
        central.extend_from_slice(&20u16.to_le_bytes()); // version needed
        central.extend_from_slice(&0u16.to_le_bytes()); // flags
        central.extend_from_slice(&0u16.to_le_bytes()); // method = Store
        central.extend_from_slice(&0u16.to_le_bytes()); // mod time
        central.extend_from_slice(&0u16.to_le_bytes()); // mod date
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // extra len
        central.extend_from_slice(&0u16.to_le_bytes()); // comment len
        central.extend_from_slice(&0u16.to_le_bytes()); // disk start
        central.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        central.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name_bytes);

        offset = offset.wrapping_add((local.len() + data.len()) as u32);
    }

    let cd_offset = offset;
    let cd_size = central.len() as u32;
    f.write_all(&central)?;

    // End of central directory record
    let count = entries.len() as u16;
    f.write_all(&0x0605_4B50u32.to_le_bytes())?;
    f.write_all(&0u16.to_le_bytes())?;
    f.write_all(&0u16.to_le_bytes())?;
    f.write_all(&count.to_le_bytes())?;
    f.write_all(&count.to_le_bytes())?;
    f.write_all(&cd_size.to_le_bytes())?;
    f.write_all(&cd_offset.to_le_bytes())?;
    f.write_all(&0u16.to_le_bytes())?;
    Ok(())
}

/// The folders logs are looked for in.
fn log_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(d) = std::env::var_os("LARP_LOG_DIR").filter(|d| !d.is_empty()) {
        dirs.push(d.into());
    }
    let launcher = std::env::var_os("LARP_LAUNCHER_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("larp-launcher")));
    if let Some(l) = &launcher {
        dirs.push(l.join("logs"));
    }
    if let Some(exe_dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
        dirs.push(exe_dir.join("logs"));
    }
    dirs.dedup();
    dirs
}

/// The newest `n` files of `dir` with extension `ext`.
fn newest(dir: &Path, ext: &str, n: usize) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(dir) else { return Vec::new() };
    let mut files: Vec<(SystemTime, PathBuf)> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)))
        .map(|p| (fs::metadata(&p).and_then(|m| m.modified()).unwrap_or(UNIX_EPOCH), p))
        .collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    files.into_iter().take(n).map(|(_, p)| p).collect()
}

pub fn run() -> Result<()> {
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    let dirs = log_dirs();
    for (i, dir) in dirs.iter().enumerate() {
        for p in newest(dir, "log", NEWEST_LOGS) {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            add_text_file(&mut entries, format!("logs{i}/{name}"), &p);
        }
    }
    // The game's settings and crash notes, one folder a title.
    let data = larp_core::config::Config::load().map(|c| c.data_dir).ok();
    if let Some(Ok(rd)) = data.as_ref().map(fs::read_dir) {
        for sub in rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()) {
            let title = sub.file_name().unwrap_or_default().to_string_lossy().into_owned();
            for name in ["settings.ini", "crashes.log"] {
                let p = sub.join(name);
                if p.is_file() {
                    add_text_file(&mut entries, format!("data/{title}/{name}"), &p);
                }
            }
        }
    }
    // The launcher's settings and the .ini files beside larp.exe.
    if let Some(l) = dirs.iter().find(|d| d.ends_with("larp-launcher/logs")).and_then(|d| d.parent()) {
        let p = l.join("launcher.ini");
        if p.is_file() {
            add_text_file(&mut entries, "launcher.ini".to_owned(), &p);
        }
    }
    if let Some(exe_dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
        for p in newest(&exe_dir, "ini", 16) {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            add_text_file(&mut entries, name, &p);
        }
    }
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let out_dir = dirs.iter().find(|d| d.is_dir()).cloned().unwrap_or_else(std::env::temp_dir);
    let zip_path = out_dir.join(format!("larp-logs-{stamp}.zip"));
    write_zip(&zip_path, &entries)?;
    for (name, _) in &entries {
        println!("in the zip: {name}");
    }
    if entries.is_empty() {
        println!("No log files found yet (looked in {}).", dirs.iter().map(|d| d.display().to_string()).collect::<Vec<_>>().join(", "));
    }
    let kb = fs::metadata(&zip_path).map_or(0, |m| m.len()).div_ceil(1024);
    println!("Logs zipped ({kb} KB, the Windows user name taken out): {}", zip_path.display());
    Ok(())
}

#[cfg(test)]
mod redact_tests {
    use super::redact;

    #[test]
    fn the_user_name_goes_in_any_case_and_either_slash() {
        assert_eq!(redact(r"C:\Users\Parke\larp\larp.exe", "parke"), r"C:\Users\<user>\larp\larp.exe");
        assert_eq!(redact(r"c:/users/PARKE/x and C:\USERS\parke", "Parke"), r"c:/users/<user>/x and C:\USERS\<user>");
        // Another user whose name starts the same is left alone.
        assert_eq!(redact(r"C:\Users\parker\x", "parke"), r"C:\Users\parker\x");
        assert_eq!(redact("no paths", "parke"), "no paths");
    }
}

#[cfg(test)]
mod encoding_tests {
    use super::{add_text_file, decode_text};

    /// A play.log written as UTF-16 LE (with its byte order mark) goes into
    /// the zip, decoded, with the profile path in it redacted. It was left
    /// out before: `fs::read_to_string` refused it and nothing said so.
    #[test]
    fn a_utf16_play_log_is_included_and_redacted() {
        let user = std::env::var("USERNAME").expect("USERNAME, which the redaction reads");
        assert!(user.len() >= 2, "a USERNAME the redaction acts on");
        let text = format!(r"INFO mods: C:\Users\{user}\Larp\bin\larp.exe")
            + "\r\nERROR device removed\r\n";
        let mut bytes = vec![0xFF, 0xFE];
        bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        let dir = std::env::temp_dir().join(format!("larp-ziplogs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a scratch folder");
        let path = dir.join("play.log");
        std::fs::write(&path, &bytes).expect("the log written");
        let mut entries = Vec::new();
        add_text_file(&mut entries, "logs/play.log".to_owned(), &path);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(entries.len(), 1, "the log is in the zip");
        let got = String::from_utf8(entries[0].1.clone()).expect("UTF-8 in the zip");
        assert_eq!(
            got,
            r"INFO mods: C:\Users\<user>\Larp\bin\larp.exe".to_owned()
                + "\r\nERROR device removed\r\n"
        );
    }

    #[test]
    fn every_encoding_decodes() {
        let be: Vec<u8> = [0xFE, 0xFF]
            .into_iter()
            .chain("é ok".encode_utf16().flat_map(u16::to_be_bytes))
            .collect();
        assert_eq!(decode_text(&be), "é ok", "UTF-16 BE");
        // Cut off after an odd byte, and a lone surrogate: each a U+FFFD.
        assert_eq!(
            decode_text(&[0xFF, 0xFE, b'o', 0, b'k', 0, b'!']),
            "ok\u{FFFD}"
        );
        assert_eq!(decode_text(&[0xFF, 0xFE, 0x00, 0xD8, b'a', 0]), "\u{FFFD}a");
        assert_eq!(
            decode_text(b"\xEF\xBB\xBFkey = 1"),
            "key = 1",
            "UTF-8 without its mark"
        );
        assert_eq!(decode_text("plain é".as_bytes()), "plain é");
        // A code-page byte (0xE9, é in Windows-1252) is replaced, the rest kept.
        assert_eq!(
            decode_text(b"caf\xE9 crash at +0x19f4f58"),
            "caf\u{FFFD} crash at +0x19f4f58"
        );
    }
}
