#[path = "../examples/support/completions.rs"]
mod completions;

use std::{fs, path::Path};

#[test]
fn packaged_completions_match_the_cli_definition() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("completions");
    for (shell, filename) in completions::SCRIPTS {
        let checked_in = fs::read(directory.join(filename))
            .unwrap_or_else(|error| panic!("read shell completion file {filename}: {error}"));
        let generated = completions::script(shell);
        assert!(
            checked_in == generated,
            "{filename} differs from the CLI definition. Run cargo run --locked --example generate_completions"
        );
    }
}
