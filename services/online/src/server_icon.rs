use axum::{
    body::Bytes,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{MethodRouter, get},
};
use std::{
    fs::File,
    io::{Cursor, Read},
    path::Path,
};

const MAX_BYTES: u64 = 256 * 1024;

pub(super) async fn route() -> MethodRouter<super::App> {
    // Only this startup snapshot is public. Requests never select or reopen a file.
    let icon = tokio::task::spawn_blocking(|| load(std::env::current_exe().ok()?.parent()?))
        .await
        .unwrap_or_default();
    get(move || async move { response(icon) })
}

fn response(icon: Option<Bytes>) -> Response {
    let Some(icon) = icon else {
        return StatusCode::NOT_FOUND.into_response();
    };
    (
        [
            (header::CONTENT_TYPE, "image/vnd.microsoft.icon"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        icon,
    )
        .into_response()
}

fn load(directory: &Path) -> Option<Bytes> {
    let path = directory.join("icon.ico");
    let metadata = path.symlink_metadata().ok()?;
    if !metadata.is_file() || !(22..=MAX_BYTES).contains(&metadata.len()) {
        return None;
    }
    let file = File::open(path).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let opened = file.metadata().ok()?;
        if opened.dev() != metadata.dev() || opened.ino() != metadata.ino() || opened.nlink() != 1 {
            return None;
        }
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes).ok()?;
    // Bound the number of image allocations before parsing the directory.
    if bytes.len() != metadata.len() as usize || !matches!(&bytes[..6], [0, 0, 1, 0, 1..=32, 0]) {
        return None;
    }
    let icon = ico::IconDir::read(Cursor::new(&bytes)).ok()?;
    let mut expected = 6 + 16 * icon.entries().len();
    for entry in icon.entries() {
        if entry.width() != entry.height() || !(1..=256).contains(&entry.width()) {
            return None;
        }
        entry.decode().ok()?;
        expected += entry.data().len();
    }
    (expected == bytes.len()).then(|| Bytes::from(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ico::{IconDir, IconDirEntry, IconImage, ResourceType};
    use std::fs;

    fn example(size: u32) -> anyhow::Result<Vec<u8>> {
        let mut icon = IconDir::new(ResourceType::Icon);
        icon.add_entry(IconDirEntry::encode_as_bmp(&IconImage::new(16, 16))?);
        icon.add_entry(IconDirEntry::encode_as_png(&IconImage::new(size, size))?);
        let mut bytes = Vec::new();
        icon.write(&mut bytes)?;
        Ok(bytes)
    }

    #[tokio::test]
    async fn serves_only_the_validated_snapshot() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let bytes = example(256)?;
        fs::write(dir.path().join("other.ico"), &bytes)?;
        assert_eq!(response(load(dir.path())).status(), StatusCode::NOT_FOUND);
        let path = dir.path().join("icon.ico");
        fs::write(&path, &bytes)?;
        let snapshot = load(dir.path());
        fs::write(&path, b"not an icon")?;
        let reply = response(snapshot);
        assert_eq!(reply.status(), StatusCode::OK);
        assert_eq!(
            reply.headers()[header::CONTENT_TYPE],
            "image/vnd.microsoft.icon"
        );
        assert_eq!(reply.headers()[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        let body = axum::body::to_bytes(reply.into_body(), MAX_BYTES as usize).await?;
        assert_eq!(body.as_ref(), bytes.as_slice());
        assert!(load(dir.path()).is_none());
        Ok(())
    }

    #[test]
    fn invalid_or_oversized_icons_are_unavailable() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("icon.ico");
        let valid = example(32)?;
        let mut trailing = valid.clone();
        trailing.extend_from_slice(b"unexpected");
        let mut cursor = valid.clone();
        cursor[2] = 2;
        let mut oversized = valid.clone();
        oversized.resize(MAX_BYTES as usize + 1, 0);
        for bytes in [
            valid[..24].to_vec(),
            trailing,
            cursor,
            oversized,
            example(257)?,
        ] {
            fs::write(&path, bytes)?;
            assert!(load(dir.path()).is_none());
        }
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn does_not_publish_linked_files() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let other = dir.path().join("other.ico");
        fs::write(&other, example(32)?)?;
        std::os::unix::fs::symlink(&other, dir.path().join("icon.ico"))?;
        assert!(load(dir.path()).is_none());
        Ok(())
    }
}
