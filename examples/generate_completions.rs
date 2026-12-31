#[path = "support/completions.rs"]
mod completions;

use std::{fs, io, path::Path};

fn main() -> io::Result<()> {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("completions");
    fs::create_dir_all(&directory)?;
    for (shell, filename) in completions::SCRIPTS {
        fs::write(directory.join(filename), completions::script(shell))?;
    }
    Ok(())
}
