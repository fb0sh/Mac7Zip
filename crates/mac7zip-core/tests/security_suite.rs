#![allow(clippy::unwrap_used)]

use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;

use mac7zip_core::{CoreError, ExtractionLimits, SecurityValidator, ViolationReason, list_entries};
use zip::write::SimpleFileOptions;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mac7zip-sec-suite-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn hostile_zip_traversal_and_absolute_paths_fail_closed() {
    let dir = temp_dir("hostile-zip");
    let zip_path = dir.join("evil.zip");
    {
        let f = File::create(&zip_path).unwrap();
        let mut w = zip::ZipWriter::new(f);
        let opts = SimpleFileOptions::default();
        w.start_file("../../escape.txt", opts).unwrap();
        w.write_all(b"pwned").unwrap();
        w.finish().unwrap();
    }

    let entries = list_entries(&zip_path, None).unwrap();
    let validator = SecurityValidator::default();
    let dest = dir.join("dest");
    let err = validator.ensure_safe(&entries, &dest);
    assert!(matches!(
        err,
        Err(CoreError::UnsafeEntry { reason, .. }) if reason == ViolationReason::Traversal.as_str()
    ));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn hostile_tar_symlink_escape_fails_closed() {
    let dir = temp_dir("hostile-tar-symlink");
    let tar_path = dir.join("symlink.tar");
    {
        let f = File::create(&tar_path).unwrap();
        let mut builder = tar::Builder::new(f);
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Symlink);
        header.set_size(0);
        header.set_mode(0o777);
        builder
            .append_link(&mut header, "sub/escape", "../../etc/passwd")
            .unwrap();
        builder.finish().unwrap();
    }

    let entries = list_entries(&tar_path, None).unwrap();
    let validator = SecurityValidator::default();
    let dest = dir.join("dest");
    let err = validator.ensure_safe(&entries, &dest);
    assert!(matches!(
        err,
        Err(CoreError::UnsafeEntry { reason, .. }) if reason == ViolationReason::SymlinkEscape.as_str()
    ));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn zip_ratio_bomb_is_refused_by_validator() {
    let dir = temp_dir("ratio-bomb");
    let zip_path = dir.join("bomb.zip");
    {
        let f = File::create(&zip_path).unwrap();
        let mut w = zip::ZipWriter::new(f);
        let opts =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        w.start_file("zeros.bin", opts).unwrap();
        w.write_all(&vec![0u8; 256 * 1024]).unwrap();
        w.finish().unwrap();
    }

    let entries = list_entries(&zip_path, None).unwrap();
    let validator = SecurityValidator::new(ExtractionLimits {
        max_total_bytes: 10 * 1024 * 1024,
        max_expansion_ratio: 10.0,
        max_entry_count: 1000,
    });
    let err = validator.ensure_safe(&entries, &dir.join("dest"));
    assert!(matches!(
        err,
        Err(CoreError::UnsafeEntry { reason, .. }) if reason == ViolationReason::RatioExceeded.as_str()
    ));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn corrupt_and_empty_files_produce_typed_errors() {
    let dir = temp_dir("corrupt");
    let corrupt = dir.join("corrupt.7z");
    fs::write(&corrupt, vec![0u8; 512]).unwrap();
    assert!(matches!(
        list_entries(&corrupt, None),
        Err(CoreError::Corrupt(_))
    ));

    let empty = dir.join("empty.zip");
    fs::write(&empty, b"").unwrap();
    assert!(matches!(
        list_entries(&empty, None),
        Err(CoreError::Corrupt(_))
    ));

    let _ = fs::remove_dir_all(&dir);
}
