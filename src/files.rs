//! Bounded input reads and atomic output writes.

use crate::request::MAX_INPUT_BYTES;
use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;

pub const INPUT_FILE: &str = "next_seed.json";
pub const OUTPUT_FILE: &str = "last_seed.json";

/// Read at most `MAX_INPUT_BYTES + 1` bytes. `Ok(None)` when the file does not exist.
pub fn read_bounded(path: &Path) -> io::Result<Option<Vec<u8>>> {
    let f = match fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut buf = Vec::new();
    f.take(MAX_INPUT_BYTES as u64 + 1).read_to_end(&mut buf)?;
    Ok(Some(buf))
}

/// Write `contents` to `path` through a temporary file in the same directory,
/// then replace the destination (MoveFileEx with REPLACE_EXISTING on Windows).
pub fn write_atomic(path: &Path, contents: &str) -> io::Result<()> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("out");
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let result = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(contents.as_bytes())?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Remove `path`; a missing file is not an error.
pub fn remove_if_present(path: &Path) -> io::Result<bool> {
    match fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> std::path::PathBuf {
        let d =
            std::env::temp_dir().join(format!("seed_to_map_test_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn missing_input_is_none_and_reads_are_bounded() {
        let d = dir("read");
        assert_eq!(read_bounded(&d.join(INPUT_FILE)).unwrap(), None);
        fs::write(d.join(INPUT_FILE), vec![b'x'; MAX_INPUT_BYTES * 3]).unwrap();
        assert_eq!(
            read_bounded(&d.join(INPUT_FILE)).unwrap().unwrap().len(),
            MAX_INPUT_BYTES + 1
        );
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn atomic_write_replaces_and_leaves_no_temp() {
        let d = dir("write");
        let out = d.join(OUTPUT_FILE);
        write_atomic(&out, "{\"seedFinderID\":\"000\"}\n").unwrap();
        write_atomic(&out, "{\"seedFinderID\":\"1199\"}\n").unwrap();
        assert_eq!(
            fs::read_to_string(&out).unwrap(),
            "{\"seedFinderID\":\"1199\"}\n"
        );
        assert_eq!(fs::read_dir(&d).unwrap().count(), 1);
        assert!(remove_if_present(&out).unwrap());
        assert!(!remove_if_present(&out).unwrap());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn failed_write_reports_error() {
        let d = dir("fail");
        // Destination is a directory: rename must fail and the temp file must go.
        let out = d.join("blocked");
        fs::create_dir_all(out.join("inner")).unwrap();
        assert!(write_atomic(&out, "x").is_err());
        let names: Vec<_> = fs::read_dir(&d)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![std::ffi::OsString::from("blocked")]);
        fs::remove_dir_all(d).unwrap();
    }
}
