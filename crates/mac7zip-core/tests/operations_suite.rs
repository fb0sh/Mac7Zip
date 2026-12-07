#![allow(clippy::unwrap_used)]

use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

use mac7zip_core::{
    ArchiveFormat, CancelToken, CommitOverwriteMode, CoreError, CreateOptions, ExtractOptions,
    ExtractionLimits, NoopProgress, ProgressReporter, ViolationReason, create_archive,
    extract_archive, list_entries, test_archive,
};
use zip::write::SimpleFileOptions;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mac7zip-ops-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

struct RecordingProgress {
    values: Mutex<Vec<f64>>,
}

impl RecordingProgress {
    fn new() -> Self {
        Self {
            values: Mutex::new(Vec::new()),
        }
    }
}

impl ProgressReporter for RecordingProgress {
    fn report(&self, fraction: f64, _current_item: Option<&str>) {
        self.values.lock().unwrap().push(fraction);
    }
}

#[test]
fn zip_create_test_and_extract_round_trip() {
    let dir = temp_dir("zip-rt");
    let src = dir.join("payload");
    fs::create_dir_all(src.join("nested")).unwrap();
    fs::write(src.join("hello.txt"), b"hello zip").unwrap();
    fs::write(src.join("nested/中文.txt"), "你好世界".as_bytes()).unwrap();

    let archive = dir.join("out.zip");
    let progress = RecordingProgress::new();
    create_archive(
        &archive,
        &[src],
        &CreateOptions {
            format: ArchiveFormat::Zip,
            level: 5,
            password: None,
            encrypt_file_names: false,
        },
        &CancelToken::new(),
        &progress,
    )
    .unwrap();

    assert!(archive.exists());
    assert!(progress.values.lock().unwrap().last().copied() == Some(1.0));

    let report = test_archive(&archive, None, &CancelToken::new()).unwrap();
    assert!(report.passed);

    let dest = dir.join("extracted");
    let committed = extract_archive(
        &archive,
        &dest,
        &ExtractOptions::default(),
        &CancelToken::new(),
        &NoopProgress,
    )
    .unwrap();
    assert!(committed > 0);
    assert_eq!(
        fs::read(dest.join("payload/hello.txt")).unwrap(),
        b"hello zip"
    );
    assert_eq!(
        fs::read_to_string(dest.join("payload/nested/中文.txt")).unwrap(),
        "你好世界"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn encrypted_zip_aes256_in_memory_password_round_trip_and_wrong_password() {
    let dir = temp_dir("zip-aes");
    let src_file = dir.join("secret.txt");
    fs::write(&src_file, b"top secret zip content").unwrap();

    let archive = dir.join("secret.zip");
    create_archive(
        &archive,
        &[src_file],
        &CreateOptions {
            format: ArchiveFormat::Zip,
            level: 6,
            password: Some("correct-horse".to_owned()),
            encrypt_file_names: false,
        },
        &CancelToken::new(),
        &NoopProgress,
    )
    .unwrap();

    let wrong_dest = dir.join("wrong");
    let wrong_err = extract_archive(
        &archive,
        &wrong_dest,
        &ExtractOptions {
            password: Some("wrong-pw".to_owned()),
            ..ExtractOptions::default()
        },
        &CancelToken::new(),
        &NoopProgress,
    );
    assert!(matches!(wrong_err, Err(CoreError::WrongPassword)));
    assert!(!wrong_dest.exists());

    let missing_err = extract_archive(
        &archive,
        &wrong_dest,
        &ExtractOptions::default(),
        &CancelToken::new(),
        &NoopProgress,
    );
    assert!(matches!(missing_err, Err(CoreError::PasswordRequired)));

    let right_dest = dir.join("right");
    extract_archive(
        &archive,
        &right_dest,
        &ExtractOptions {
            password: Some("correct-horse".to_owned()),
            ..ExtractOptions::default()
        },
        &CancelToken::new(),
        &NoopProgress,
    )
    .unwrap();
    assert_eq!(
        fs::read(right_dest.join("secret.txt")).unwrap(),
        b"top secret zip content"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn encrypted_7z_aes256_round_trip_and_wrong_password() {
    let dir = temp_dir("7z-aes");
    let src_file = dir.join("secret.txt");
    fs::write(&src_file, b"top secret 7z content").unwrap();

    let archive = dir.join("secret.7z");
    create_archive(
        &archive,
        &[src_file],
        &CreateOptions {
            format: ArchiveFormat::SevenZip,
            level: 5,
            password: Some("s3cr3t!".to_owned()),
            encrypt_file_names: true,
        },
        &CancelToken::new(),
        &NoopProgress,
    )
    .unwrap();

    // Encrypted header: listing without password must fail.
    let no_pw_list = list_entries(&archive, None);
    assert!(no_pw_list.is_err());

    let entries = list_entries(&archive, Some("s3cr3t!")).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].path, "secret.txt");

    let wrong_dest = dir.join("wrong");
    let wrong_res = extract_archive(
        &archive,
        &wrong_dest,
        &ExtractOptions {
            password: Some("bad-pw".to_owned()),
            ..ExtractOptions::default()
        },
        &CancelToken::new(),
        &NoopProgress,
    );
    assert!(wrong_res.is_err());
    assert!(!wrong_dest.exists());

    let right_dest = dir.join("right");
    extract_archive(
        &archive,
        &right_dest,
        &ExtractOptions {
            password: Some("s3cr3t!".to_owned()),
            ..ExtractOptions::default()
        },
        &CancelToken::new(),
        &NoopProgress,
    )
    .unwrap();
    assert_eq!(
        fs::read(right_dest.join("secret.txt")).unwrap(),
        b"top secret 7z content"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn selected_entries_extraction_extracts_only_requested_items() {
    let dir = temp_dir("selected");
    let archive = dir.join("multi.zip");
    {
        let f = File::create(&archive).unwrap();
        let mut w = zip::ZipWriter::new(f);
        let opts = SimpleFileOptions::default();
        w.start_file("a.txt", opts).unwrap();
        w.write_all(b"alpha").unwrap();
        w.start_file("b.txt", opts).unwrap();
        w.write_all(b"beta").unwrap();
        w.start_file("c.txt", opts).unwrap();
        w.write_all(b"gamma").unwrap();
        w.finish().unwrap();
    }

    let dest = dir.join("out");
    extract_archive(
        &archive,
        &dest,
        &ExtractOptions {
            entries: Some(vec!["b.txt".to_owned()]),
            ..ExtractOptions::default()
        },
        &CancelToken::new(),
        &NoopProgress,
    )
    .unwrap();

    assert!(!dest.join("a.txt").exists());
    assert_eq!(fs::read(dest.join("b.txt")).unwrap(), b"beta");
    assert!(!dest.join("c.txt").exists());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn hostile_zip_extraction_fails_closed_with_empty_destination() {
    let dir = temp_dir("hostile-extract");
    let archive = dir.join("evil.zip");
    {
        let f = File::create(&archive).unwrap();
        let mut w = zip::ZipWriter::new(f);
        let opts = SimpleFileOptions::default();
        w.start_file("good.txt", opts).unwrap();
        w.write_all(b"ok").unwrap();
        w.start_file("../../escape.txt", opts).unwrap();
        w.write_all(b"evil").unwrap();
        w.finish().unwrap();
    }

    let dest = dir.join("dest");
    fs::create_dir_all(&dest).unwrap();
    let err = extract_archive(
        &archive,
        &dest,
        &ExtractOptions::default(),
        &CancelToken::new(),
        &NoopProgress,
    );
    assert!(matches!(
        err,
        Err(CoreError::UnsafeEntry { reason, .. }) if reason == ViolationReason::Traversal.as_str()
    ));
    assert!(fs::read_dir(&dest).unwrap().next().is_none());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn pre_cancelled_operations_abort_cleanly_without_partial_files() {
    let dir = temp_dir("cancel");
    let src = dir.join("a.txt");
    fs::write(&src, b"data").unwrap();
    let archive = dir.join("out.zip");

    let cancel = CancelToken::new();
    cancel.cancel();

    let err = create_archive(
        &archive,
        &[src],
        &CreateOptions {
            format: ArchiveFormat::Zip,
            ..CreateOptions::default()
        },
        &cancel,
        &NoopProgress,
    );
    assert!(matches!(err, Err(CoreError::Cancelled)));
    assert!(!archive.exists());
    // Ensure no `.partial` file remains.
    let partials: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().ends_with(".partial"))
        .collect();
    assert!(partials.is_empty());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn rar_creation_is_refused() {
    let dir = temp_dir("rar-refuse");
    let src = dir.join("a.txt");
    fs::write(&src, b"data").unwrap();

    let err = create_archive(
        &dir.join("out.rar"),
        &[src],
        &CreateOptions {
            format: ArchiveFormat::Rar,
            ..CreateOptions::default()
        },
        &CancelToken::new(),
        &NoopProgress,
    );
    assert!(matches!(err, Err(CoreError::UnsupportedFormat(_))));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn extraction_enforces_size_limit_during_streaming_and_leaves_dest_empty() {
    let dir = temp_dir("size-limit");
    let archive = dir.join("large.zip");
    {
        let f = File::create(&archive).unwrap();
        let mut w = zip::ZipWriter::new(f);
        let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        w.start_file("big.bin", opts).unwrap();
        w.write_all(&vec![0x55u8; 4096]).unwrap();
        w.finish().unwrap();
    }

    let dest = dir.join("dest");
    fs::create_dir_all(&dest).unwrap();
    let err = extract_archive(
        &archive,
        &dest,
        &ExtractOptions {
            overwrite_mode: CommitOverwriteMode::Overwrite,
            limits: ExtractionLimits {
                max_total_bytes: 1024,
                max_expansion_ratio: 100.0,
                max_entry_count: 100,
            },
            ..ExtractOptions::default()
        },
        &CancelToken::new(),
        &NoopProgress,
    );
    assert!(matches!(
        err,
        Err(CoreError::UnsafeEntry { reason, .. }) if reason == ViolationReason::SizeLimitExceeded.as_str()
    ));
    assert!(fs::read_dir(&dest).unwrap().next().is_none());

    let _ = fs::remove_dir_all(&dir);
}
