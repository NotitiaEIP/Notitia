use std::fs;
use std::io::{self, Write};
use std::path::Path;

// Durable before it is used: a temporary file beside it, synced, then renamed over the old one. A disk that refuses
// leaves the file as it was.
pub(crate) fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    let mut file = fs::File::create(&temporary)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(&temporary, path)
}
