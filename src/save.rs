//! Fully write and sync a new sibling before replacing a user-approved path.
use crate::image::Image;
use std::{
    fs::{self, File},
    io::{self, BufWriter, ErrorKind, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::Duration,
};

pub fn save_png(path: &Path, img: &Image) -> Result<(), String> {
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
    {
        return Err("이름이 .png로 끝나는 파일을 선택하세요.".into());
    }
    write_atomic(path, |out| {
        let mut writer = BufWriter::with_capacity(128 * 1024, out);
        img.write_png(&mut writer)?;
        writer.flush().map_err(|e| e.to_string())
    })
}

pub fn format_filename(
    prefix: &str,
    year: u16,
    month: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
) -> String {
    let clean: String = prefix
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(24)
        .collect();
    let stem = if clean.is_empty() { "ici" } else { &clean };
    format!("{stem}-{year:04}{month:02}{day:02}-{hour:02}{minute:02}{second:02}.png")
}

struct Temporary(Option<PathBuf>);
impl Drop for Temporary {
    fn drop(&mut self) {
        if let Some(p) = &self.0 {
            for delay in [10, 25, 50] {
                match fs::remove_file(p) {
                    Ok(()) => return,
                    Err(e) if is_transient_lock(&e) => thread::sleep(Duration::from_millis(delay)),
                    Err(_) => return,
                }
            }
            let _ = fs::remove_file(p);
        }
    }
}

fn is_transient_lock(err: &io::Error) -> bool {
    err.kind() == ErrorKind::PermissionDenied || matches!(err.raw_os_error(), Some(5 | 32 | 33))
}

fn rename_with_retry(
    mut op: impl FnMut() -> io::Result<()>,
    is_dir: bool,
    mut wait: impl FnMut(u64),
) -> io::Result<()> {
    for delay in [10, 25, 50, 100] {
        match op() {
            Ok(()) => return Ok(()),
            Err(e) if !is_dir && is_transient_lock(&e) => wait(delay),
            Err(e) => return Err(e),
        }
    }
    op()
}

pub fn write_atomic(
    path: &Path,
    write: impl FnOnce(&mut File) -> Result<(), String>,
) -> Result<(), String> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    for _ in 0..64 {
        let index = COUNTER.fetch_add(1, Ordering::Relaxed);
        let name = path.with_file_name(format!(".ici-{}-{index}.tmp", std::process::id()));
        let src = name.clone();
        let (mut file, mut cleanup) = match File::create_new(&name) {
            Ok(f) => (f, Temporary(Some(name))),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        };
        let result = write(&mut file).and_then(|_| file.sync_all().map_err(|e| e.to_string()));
        drop(file);
        result?;
        rename_with_retry(
            || fs::rename(&src, path),
            path.is_dir(),
            |ms| thread::sleep(Duration::from_millis(ms)),
        )
        .map_err(|e| e.to_string())?;
        // Don't remove anything recreated at the previous temporary path.
        cleanup.0 = None;
        return Ok(());
    }
    Err("임시 파일을 만들 수 없습니다. 다른 폴더를 선택하세요.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::Write,
        time::{SystemTime, UNIX_EPOCH},
    };

    #[test]
    fn incomplete_file_never_replaces_the_destination() {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("ici-save-{}-{timestamp}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let dest = dir.join("새 그림 🌿.PNG");
        fs::write(&dest, b"original").unwrap();
        let failed = write_atomic(&dest, |f| {
            f.write_all(b"partial").unwrap();
            Err("simulated write failure".into())
        });
        assert!(failed.is_err());
        assert_eq!(fs::read(&dest).unwrap(), b"original");
        let img = Image::new(333, 2, 0x113355).unwrap();
        assert!(save_png(&dest.with_extension("txt"), &img).is_err());
        save_png(&dest, &img).unwrap();
        let output = Image::read_png(std::io::BufReader::new(File::open(&dest).unwrap())).unwrap();
        assert_eq!(output.pixels, img.pixels);
        fs::remove_file(&dest).unwrap();
        // A directory at the chosen destination makes the rename fail without pointless retries.
        fs::create_dir(&dest).unwrap();
        assert!(save_png(&dest, &img).is_err());
        fs::remove_dir(&dest).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn transient_lock_retries_bounded_and_skips_directories() {
        let mut attempts = 0;
        let mut waited = 0;
        rename_with_retry(
            || {
                attempts += 1;
                if attempts < 3 {
                    Err(io::Error::new(ErrorKind::PermissionDenied, "busy"))
                } else {
                    Ok(())
                }
            },
            false,
            |ms| waited += ms,
        )
        .unwrap();
        assert_eq!(attempts, 3);
        assert_eq!(waited, 35);

        let mut dir_waited = 0;
        assert!(
            rename_with_retry(
                || Err(io::Error::new(ErrorKind::PermissionDenied, "dir")),
                true,
                |ms| dir_waited += ms,
            )
            .is_err()
        );
        assert_eq!(dir_waited, 0);
    }

    #[test]
    fn timestamped_default_filenames_are_clean() {
        assert_eq!(
            format_filename("ici", 2026, 12, 28, 9, 5, 3),
            "ici-20261228-090503.png"
        );
        assert_eq!(
            format_filename("ici-pair", 2026, 1, 2, 23, 59, 58),
            "ici-pair-20260102-235958.png"
        );
        assert_eq!(
            format_filename("///", 2026, 1, 2, 3, 4, 5),
            "ici-20260102-030405.png"
        );
    }
}
