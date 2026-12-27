//! Fully write and sync a new sibling before replacing a user-approved path.
use crate::image::Image;
use std::{
    fs::{self, File},
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

pub fn save_png(path: &Path, img: &Image) -> Result<(), String> {
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
    {
        return Err("이름이 .png로 끝나는 파일을 선택하세요.".into());
    }
    replace(path, |out| img.write_png(out))
}

struct Temporary(Option<PathBuf>);
impl Drop for Temporary {
    fn drop(&mut self) {
        if let Some(p) = &self.0 {
            let _ = fs::remove_file(p);
        }
    }
}

fn replace(path: &Path, write: impl FnOnce(&mut File) -> Result<(), String>) -> Result<(), String> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    for _ in 0..64 {
        let index = COUNTER.fetch_add(1, Ordering::Relaxed);
        let name = path.with_file_name(format!(".ici-{}-{index}.tmp", std::process::id()));
        let (mut file, mut cleanup) = match File::create_new(&name) {
            Ok(f) => (f, Temporary(Some(name))),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        };
        let result = write(&mut file).and_then(|_| file.sync_all().map_err(|e| e.to_string()));
        drop(file);
        result?;
        fs::rename(cleanup.0.as_ref().unwrap(), path).map_err(|e| e.to_string())?;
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
        let failed = replace(&dest, |f| {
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
        // A directory at the chosen destination makes the rename fail.
        fs::create_dir(&dest).unwrap();
        assert!(save_png(&dest, &img).is_err());
        fs::remove_dir(&dest).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
