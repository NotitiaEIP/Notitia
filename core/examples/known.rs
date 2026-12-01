// The models the core knows, for whoever ships one: the file of the preferred, and whether a file is one of them. The
// installers of the computer take theirs through it (.github/workflows/desktop.yml), so that a name and a fingerprint
// are written once, in src/engine/known.rs:
//     cargo run --example known -- preferred
//     cargo run --example known -- check <file>
#![expect(clippy::print_stdout, reason = "a tool of the build prints what it found")]

use std::error::Error;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use notitia::known::SPEECH;

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match arguments.as_slice() {
        [command] if command == "preferred" => {
            let preferred = SPEECH.first().ok_or("the core knows no model")?;
            println!("{}", preferred.file);
            Ok(())
        }
        [command, file] if command == "check" => check(Path::new(file)),
        _ => Err("known preferred | known check <file>".into()),
    }
}

// Known by its name, then by its bytes: a model renamed is refused, as the app would never offer it.
fn check(path: &Path) -> Result<(), Box<dyn Error>> {
    let name = path.file_name().and_then(|name| name.to_str()).ok_or("a file is named")?;
    let known =
        SPEECH.iter().find(|known| known.file == name).ok_or_else(|| format!("{name}: no model of the core"))?;
    let mut file = File::open(path)?;
    let mut fingerprint = known.fingerprint();
    let mut piece = vec![0; 1 << 20];
    loop {
        match file.read(&mut piece)? {
            0 => break,
            read => fingerprint.update(piece.get(..read).ok_or("read past the piece")?),
        }
    }
    if !fingerprint.matches() {
        return Err(format!("{name}: not the bytes of {}, by its size or its fingerprint", known.name).into());
    }
    println!("{name}: {}, {} bytes", known.name, known.bytes);
    Ok(())
}
