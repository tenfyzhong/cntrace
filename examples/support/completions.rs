use clap_complete::{Shell, generate};
use cntrace::{cli, i18n::Lang};

pub const SCRIPTS: [(Shell, &str); 3] = [
    (Shell::Bash, "cntrace.bash"),
    (Shell::Zsh, "_cntrace"),
    (Shell::Fish, "cntrace.fish"),
];

pub fn script(shell: Shell) -> Vec<u8> {
    let mut command = cli::command(Lang::English);
    let mut output = Vec::new();
    generate(shell, &mut command, "cntrace", &mut output);
    output
}
