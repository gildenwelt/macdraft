//! Keeps the version of a map that is about to be replaced (REQ-019).

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use tempfile::NamedTempFile;

/// The copy lies beside the map and has `.bak` added to its name.
pub fn backup_file(map: &Path) -> PathBuf {
    let mut name = map.file_name().unwrap_or_default().to_owned();
    name.push(".bak");
    map.with_file_name(name)
}

/// Copies a map before it is replaced. An older copy stays until the new one is complete. Does
/// nothing if there is no such file yet.
pub fn back_up(map: &Path) -> io::Result<()> {
    let mut source = match File::open(map) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        source => source?,
    };
    let folder = map.parent().filter(|folder| !folder.as_os_str().is_empty());
    let mut copy = NamedTempFile::new_in(folder.unwrap_or(Path::new(".")))?;
    io::copy(&mut source, &mut copy)?;
    // A temporary file can only be read by its owner.
    fs::set_permissions(copy.path(), source.metadata()?.permissions())?;
    copy.as_file().sync_all()?;
    copy.persist(backup_file(map)).map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_previous_version_is_kept() {
        let folder = tempfile::tempdir().unwrap();
        let map = folder.path().join("Ä map.dungeondraft_map");
        back_up(&map).unwrap();
        assert!(!backup_file(&map).exists(), "a new map has no previous version");
        for text in ["one", "two"] {
            fs::write(&map, text).unwrap();
            back_up(&map).unwrap();
            let copy = folder.path().join("Ä map.dungeondraft_map.bak");
            assert_eq!(fs::read_to_string(copy).unwrap(), text);
        }
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 2, "nothing else is left");
        // A folder in the place of the copy.
        let other = folder.path().join("other");
        fs::write(&other, "x").unwrap();
        fs::create_dir_all(backup_file(&other).join("full")).unwrap();
        assert!(back_up(&other).is_err());
        assert_eq!(fs::read_to_string(&other).unwrap(), "x");
    }
}
