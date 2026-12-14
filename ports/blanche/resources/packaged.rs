/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::io::{self, Read};
use std::path::{Component, Path};

use cap_std::fs::{Dir, File, OpenOptions};
use flate2::read::GzDecoder;

/// Resolve both the plain asset and its packaged gzip variant inside the resource directory.
pub(super) fn open(dir: &Dir, name: &str) -> Option<Box<dyn Read + Send>> {
    let path = Path::new(name);
    if name.is_empty() || !path.components().all(|c| matches!(c, Component::Normal(_))) {
        return None;
    }
    if let Some(file) = open_regular(dir, path).ok()? {
        return Some(Box::new(file));
    }
    let file = open_regular(dir, Path::new(&format!("{name}.gz"))).ok()??;
    Some(Box::new(GzDecoder::new(file)))
}

fn open_regular(dir: &Dir, path: &Path) -> io::Result<Option<File>> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        // A FIFO must not stall the loader while it determines the file type.
        options.custom_flags(libc::O_NONBLOCK);
    }
    match dir.open_with(path, &options) {
        Ok(file) => Ok(file.metadata()?.is_file().then_some(file)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    #[test]
    fn plain_and_compressed_assets_preserve_content_and_precedence() {
        let temp = tempfile::tempdir().unwrap();
        let dir = Dir::open_ambient_dir(temp.path(), cap_std::ambient_authority()).unwrap();
        dir.create_dir("nested").unwrap();
        let mut gzip = flate2::write::GzEncoder::new(
            dir.create("nested/style.css.gz").unwrap(),
            flate2::Compression::default(),
        );
        gzip.write_all(b"compressed").unwrap();
        gzip.finish().unwrap();
        let body =
            || io::read_to_string(open(&dir, "nested/style.css").expect("packaged asset")).unwrap();
        assert_eq!(body(), "compressed");
        dir.write("nested/style.css", b"plain").unwrap();
        assert_eq!(body(), "plain");
        assert!(open(&dir, "nested").is_none());
        assert!(open(&dir, "missing").is_none());
        assert!(open(&dir, "").is_none());
        assert!(open(&dir, temp.path().to_str().unwrap()).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn linked_assets_stay_within_the_package() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("assets");
        std::fs::create_dir(&root).unwrap();
        let dir = Dir::open_ambient_dir(&root, cap_std::ambient_authority()).unwrap();
        dir.write("local", b"asset").unwrap();
        std::os::unix::fs::symlink("local", root.join("alias")).unwrap();
        assert_eq!(
            io::read_to_string(open(&dir, "alias").unwrap()).unwrap(),
            "asset"
        );
        std::fs::write(temp.path().join("sibling"), b"other").unwrap();
        for name in ["external", "external-compressed.gz"] {
            std::os::unix::fs::symlink("../sibling", root.join(name)).unwrap();
        }
        assert!(open(&dir, "external").is_none());
        assert!(open(&dir, "external-compressed").is_none());
    }
}
