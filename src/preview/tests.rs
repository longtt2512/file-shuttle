use super::*;
use std::{fs, os::unix::fs::symlink};

#[test]
fn detects_common_types_independent_of_case() {
    for (path, expected) in [
        ("holiday.HEIC", Kind::Image),
        ("Ảnh.jpg", Kind::Image),
        ("a.b.PdF", Kind::Pdf),
        ("clip.MP4", Kind::Video),
        ("audio.m4a", Kind::Audio),
        ("notes.doCx", Kind::Document),
        ("data.json", Kind::Text),
        ("README", Kind::Text),
        ("file.bin", Kind::Unknown),
    ] {
        assert_eq!(Kind::from_path(Path::new(path)), expected);
    }
}

#[test]
fn text_preserves_unicode_and_handles_incomplete_sequences_only_at_the_limit() {
    let sample = TextSample::decode("\u{feff}Đà Nẵng\r\n\r\n😊\r".as_bytes(), false).unwrap();
    assert_eq!(sample.text, "Đà Nẵng\n\n😊\n");
    assert_eq!(sample.len(), 4);
    assert_eq!(sample.row(1), "");
    assert_eq!(sample.row(2), "😊");
    assert_eq!(sample.row(3), "");

    for convert in [u16::to_le_bytes, u16::to_be_bytes] {
        let mut bytes: Vec<_> = "\u{feff}Ảnh😊".encode_utf16().flat_map(convert).collect();
        assert_eq!(TextSample::decode(&bytes, false).unwrap().text, "Ảnh😊");
        bytes.truncate(bytes.len() - 2);
        assert!(TextSample::decode(&bytes, false).is_none());
        assert_eq!(TextSample::decode(&bytes, true).unwrap().text, "Ảnh");
    }
    assert!(TextSample::decode(b"\xff\xfe\x00", false).is_none());
    assert!(TextSample::decode(b"abc\0abc", false).is_none());
    assert!(TextSample::decode(b"\xffbad", true).is_none());
    assert!(TextSample::decode(b"abc\xe2", false).is_none());
    assert_eq!(TextSample::decode(b"abc\xe2", true).unwrap().text, "abc");
}

async fn local(path: &Path) -> Result<Loaded> {
    prepare(
        Source::Mac,
        path,
        &AtomicU64::default(),
        CancellationToken::new(),
    )
    .await
}

#[tokio::test]
async fn long_lines_and_a_split_utf8_character_at_the_read_limit() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("large.log");
    let mut prefix = "đ".repeat(TEXT_LIMIT / 2 - 1);
    prefix.push('a');
    fs::write(&path, format!("{prefix}€more"))?;
    let Content::Text(sample) = local(&path).await?.content else {
        panic!("text expected")
    };
    assert!(sample.truncated);
    assert_eq!(sample.text, prefix);
    assert!(sample.rows.iter().all(|row| row.len() <= 2048));
    assert_eq!(
        (0..sample.len())
            .map(|row| sample.row(row))
            .collect::<String>(),
        prefix
    );
    Ok(())
}

#[tokio::test]
async fn local_preview_is_read_only_and_skips_special_files() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("sample.unknown");
    fs::write(&path, b"unrecognized plain text")?;
    assert_eq!(local(&path).await?.kind, Kind::Text);
    fs::write(&path, [0, 1, 2])?;
    assert!(matches!(local(&path).await?.content, Content::Unsupported));
    fs::write(&path, [])?;
    assert!(matches!(local(&path).await?.content, Content::Empty));
    let image = dir.path().join("photo.PNG");
    fs::write(&image, include_bytes!("../../assets/AppIcon.png"))?;
    assert!(
        matches!(local(&image).await?.content, Content::Native(Resource::Local(p)) if p == image)
    );
    let link = dir.path().join("link.png");
    symlink(&image, &link)?;
    assert!(local(&link).await.is_err());
    assert!(local(dir.path()).await.is_err());
    fs::remove_file(&image)?;
    assert!(local(&image).await.is_err());
    Ok(())
}

#[tokio::test]
async fn damaged_images_and_pdfs_get_an_explanation() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for name in ["corrupt.png", "broken.pdf"] {
        let file = dir.path().join(name);
        fs::write(&file, b"invalid content")?;
        let error = local(&file).await.err().expect("unreadable file");
        assert_eq!(error.to_string(), msg::preview_invalid());
    }
    Ok(())
}
