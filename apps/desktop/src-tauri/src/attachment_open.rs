use anyhow::{Context, Result, ensure};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};
use zibblu_core::Attachment;

#[cfg(desktop)]
pub(crate) fn can_view(name: &str) -> bool {
    let Some(ext) = Path::new(name).extension().and_then(|ext| ext.to_str()) else {
        return false;
    };
    static TYPES: std::sync::LazyLock<Vec<&str>> = std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!("../../src/viewable-files.json"))
            .expect("viewable file types")
    });
    TYPES.iter().any(|kind| ext.eq_ignore_ascii_case(kind))
}

#[cfg(desktop)]
pub(crate) fn check_export_location(path: &Path, data: &Path) -> Result<()> {
    let parent = path
        .parent()
        .context("Choose a local save location")?
        .canonicalize()?;
    let data = data.canonicalize()?;
    // Also compare the directory's file identity on case-insensitive volumes.
    let same_root = parent
        .ancestors()
        .find(|p| p.components().count() == data.components().count())
        .map(|p| same_file::is_same_file(p, &data))
        .transpose()?
        .unwrap_or(false);
    ensure!(
        !parent.starts_with(&data) && !same_root,
        "Choose a folder outside Zibblu's app data."
    );
    if path.exists() {
        ensure!(
            !path.canonicalize()?.starts_with(data),
            "Choose a folder outside Zibblu's app data."
        );
    }
    Ok(())
}

// A viewer never receives the managed file or a previously exported user document.
pub(crate) struct ReadOnlyCopy {
    path: PathBuf,
    original: same_file::Handle,
    modified: std::time::SystemTime,
}

impl ReadOnlyCopy {
    pub(crate) fn create(source: &Path, attachment: &Attachment, temp: &Path) -> Result<Self> {
        #[cfg(desktop)]
        ensure!(can_view(&attachment.name), "Invalid attachment");
        Self::verified_copy(source, attachment, temp)
    }

    // Only reveal the file in its parent folder. Opening an associated program
    // remains restricted to can_view types, including when reusing a named copy.
    #[cfg(desktop)]
    pub(crate) fn for_reveal(source: &Path, attachment: &Attachment, temp: &Path) -> Result<Self> {
        Self::verified_copy(source, attachment, temp)
    }

    fn verified_copy(source: &Path, attachment: &Attachment, temp: &Path) -> Result<Self> {
        use sha2::{Digest, Sha256};
        ensure!(attachment.is_valid(), "Invalid attachment");
        let mut builder = tempfile::Builder::new();
        builder.prefix("Zibblu-");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(fs::Permissions::from_mode(0o700));
        }
        fs::create_dir_all(temp)?;
        let dir = builder.tempdir_in(temp)?;
        let path = dir.path().join(&attachment.name);
        let mut file = fs::File::create_new(&path)?;
        let mut src = fs::File::open(source)?.take(attachment.size + 1);
        let mut hash = Sha256::new();
        let mut bytes = 0;
        let mut buffer = [0; 65536];
        loop {
            let n = src.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            file.write_all(&buffer[..n])?;
            hash.update(&buffer[..n]);
            bytes += n as u64;
        }
        ensure!(
            bytes == attachment.size && format!("{:x}", hash.finalize()) == attachment.sha256,
            "The saved file no longer matches this attachment."
        );
        #[cfg(windows)]
        zibblu_core::mark_internet_download(&path)?;
        drop(file);
        let original = same_file::Handle::from_path(&path)?;
        let file = original.as_file();
        let modified = file.metadata()?.modified()?;
        let mut permissions = file.metadata()?.permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&path, permissions)?;
        let _ = dir.keep();
        Ok(Self {
            path,
            original,
            modified,
        })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    fn unchanged(&self) -> Option<fs::Metadata> {
        let meta = self.path.symlink_metadata().ok()?;
        (meta.is_file()
            && meta.permissions().readonly()
            && meta.modified().ok() == Some(self.modified)
            && same_file::Handle::from_path(&self.path)
                .is_ok_and(|current| current == self.original))
        .then_some(meta)
    }

    pub(crate) fn reusable(&self, expected: &Attachment) -> bool {
        use sha2::{Digest, Sha256};
        if self.path.file_name() != Some(expected.name.as_ref())
            || self
                .unchanged()
                .is_none_or(|meta| meta.len() != expected.size)
        {
            return false;
        }
        let Ok(file) = fs::File::open(&self.path) else {
            return false;
        };
        let mut hash = Sha256::new();
        std::io::copy(&mut file.take(expected.size + 1), &mut hash).is_ok_and(|n| {
            n == expected.size && format!("{:x}", hash.finalize()) == expected.sha256
        })
    }
}

impl Drop for ReadOnlyCopy {
    fn drop(&mut self) {
        // Only remove our own unchanged, read-only path. Never recursively clean a viewer's folder.
        let Some(meta) = self.unchanged() else {
            return;
        };
        #[cfg(not(windows))]
        let _ = meta;
        #[cfg(windows)]
        {
            let mut permissions = meta.permissions();
            permissions.set_readonly(false);
            let _ = fs::set_permissions(&self.path, permissions);
        }
        if fs::remove_file(&self.path).is_err() {
            #[cfg(windows)]
            if same_file::Handle::from_path(&self.path).is_ok_and(|file| file == self.original) {
                let _ = fs::set_permissions(&self.path, meta.permissions());
            }
            return;
        }
        if let Some(parent) = self.path.parent() {
            let _ = fs::remove_dir(parent);
        }
    }
}

#[cfg(all(test, desktop))]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use zibblu_core::AttachmentKind;

    #[test]
    fn open_copy_is_verified_read_only_and_keeps_user_saves_away_from_managed_bytes() -> Result<()>
    {
        let dir = tempfile::tempdir()?;
        let data = dir.path().join("app");
        fs::create_dir(&data)?;
        let received = data.join("original");
        let bytes = b"Original";
        fs::write(&received, bytes)?;
        let attachment = Attachment {
            id: uuid::Uuid::new_v4(),
            name: "Report.DOCX".into(),
            kind: AttachmentKind::File,
            size: bytes.len() as u64,
            sha256: format!("{:x}", Sha256::digest(bytes)),
        };
        let copy = ReadOnlyCopy::create(&received, &attachment, dir.path())?;
        let path = copy.path().to_owned();
        assert!(copy.reusable(&attachment));
        let design = Attachment {name: "海报.fig".to_owned(), ..attachment.clone()};
        assert!(ReadOnlyCopy::create(&received, &design, dir.path()).is_err());
        let location = ReadOnlyCopy::for_reveal(&received, &design, dir.path())?;
        assert_eq!(location.path().file_name().unwrap(), "海报.fig");
        assert!(location.path().metadata()?.permissions().readonly());
        assert!(location.reusable(&design));
        let invalid = Attachment {name: "../file".to_owned(), ..design.clone()};
        assert!(ReadOnlyCopy::for_reveal(&received, &invalid, dir.path()).is_err());
        assert!(ReadOnlyCopy::for_reveal(&received, &Attachment {sha256: "0".repeat(64), ..design}, dir.path()).is_err());
        let mut other = attachment.clone();
        other.sha256 = "0".repeat(64);
        assert!(!copy.reusable(&other));
        let another = ReadOnlyCopy::create(&received, &attachment, dir.path())?;
        assert_ne!(another.path(), path);
        drop(another);
        assert!(copy.reusable(&attachment));
        assert_eq!(path.file_name().unwrap(), "Report.DOCX");
        assert!(path.metadata()?.permissions().readonly());
        assert_eq!(fs::read(&path)?, bytes);
        assert!(!path.starts_with(&data));
        assert!(check_export_location(&data.join("copy"), &data).is_err());
        let nested = data.join("profiles").join("files");
        fs::create_dir_all(&nested)?;
        assert!(check_export_location(&nested.join("copy.docx"), &data).is_err());
        #[cfg(windows)]
        assert!(check_export_location(&dir.path().join("APP/profiles/copy"), &data).is_err());
        #[cfg(unix)]
        {
            let link = dir.path().join("alias");
            std::os::unix::fs::symlink(&nested, &link)?;
            assert!(check_export_location(&link.join("copy.docx"), &data).is_err());
        }
        let other = dir.path().join("edited.docx");
        check_export_location(&other, &data)?;
        fs::write(&other, b"Edited")?;
        drop(copy);
        assert!(!path.exists());
        assert_eq!(fs::read(&other)?, b"Edited");
        assert_eq!(fs::read(&received)?, bytes);
        let second = ReadOnlyCopy::create(&received, &attachment, dir.path())?;
        let replaced = second.path().to_owned();
        let moved = dir.path().join("unowned.docx");
        fs::rename(&replaced, &moved)?;
        fs::write(&replaced, b"User data")?;
        let writable = replaced.metadata()?.permissions();
        let mut read_only = writable.clone();
        read_only.set_readonly(true);
        fs::set_permissions(&replaced, read_only)?;
        assert!(!second.reusable(&attachment));
        drop(second);
        assert_eq!(fs::read(&replaced)?, b"User data");
        fs::set_permissions(&replaced, writable.clone())?;
        fs::set_permissions(moved, writable)?;
        fs::write(&received, b"Modified")?;
        assert!(ReadOnlyCopy::create(&received, &attachment, dir.path()).is_err());
        for unsafe_name in [
            "update.cmd",
            "notes.pdf.exe",
            "file.Lnk",
            "run.js",
            "index.html",
            "file.url",
            "file",
        ] {
            assert!(!can_view(unsafe_name));
        }
        Ok(())
    }
}
