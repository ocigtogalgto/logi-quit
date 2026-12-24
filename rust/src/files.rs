//! The app keeps nothing on the PC. The only files it ever writes are a crash log (if the user says
//! yes) and a report that couldn't be sent, both next to the .exe.
use std::path::PathBuf;

/// The folder the .exe is in.
pub fn dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| Some(p.parent()?.to_path_buf())).unwrap_or_else(|| PathBuf::from("."))
}

/// Save a text next to the .exe, or in the temp folder if that one can't be written to.
pub fn keep(name: &str, ext: &str, body: &str) -> std::io::Result<PathBuf> {
    write_new(&dir(), name, ext, body).or_else(|_| write_new(&std::env::temp_dir(), name, ext, body))
}

/// Create a new file, never replacing one: "name.ext", then "name-2.ext", "name-3.ext"...
fn write_new(dir: &std::path::Path, name: &str, ext: &str, body: &str) -> std::io::Result<PathBuf> {
    use std::io::Write;
    let mut n = 1;
    loop {
        let path = dir.join(if n == 1 { format!("{name}.{ext}") } else { format!("{name}-{n}.{ext}") });
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut f) => {
                return match f.write_all(body.as_bytes()).and_then(|_| f.sync_all()) {
                    Ok(()) => Ok(path),
                    Err(e) => {
                        let _ = std::fs::remove_file(&path);
                        Err(e)
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 1000 => n += 1,
            Err(e) => return Err(e),
        }
    }
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// "2026-12-16-093005" for file names
pub fn stamp() -> String {
    let t = now();
    format!("{}{:02}", fmt_time(t).replace(' ', "-").replace(':', "").replace("-utc", ""), t % 60)
}

/// "2026-12-16 09:30 utc"
pub fn fmt_time(t: u64) -> String {
    let days = (t / 86400) as i64;
    let (h, m) = ((t % 86400) / 3600, (t % 3600) / 60);
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if mo <= 2 { 1 } else { 0 };
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{m:02} utc")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_and_time() {
        assert_eq!(fmt_time(0), "1970-01-01 00:00 utc");
        assert_eq!(fmt_time(1797379200), "2026-12-16 00:00 utc");
        let d = std::env::temp_dir().join(format!("logiquit-files-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (a, b) = (write_new(&d, "x", "txt", "1").unwrap(), write_new(&d, "x", "txt", "2").unwrap());
        assert_eq!((std::fs::read_to_string(a).unwrap(), std::fs::read_to_string(b).unwrap()), ("1".into(), "2".into()));
        assert!(write_new(&d.join("missing"), "x", "txt", "3").is_err());
        std::fs::remove_dir_all(&d).unwrap();
    }
}
