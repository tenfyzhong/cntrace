#!/usr/bin/env bash
set -euo pipefail

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
if (( $# == 0 )); then
    set -- "$root/completions/cntrace.bash" "$root/completions/_cntrace" "$root/completions/cntrace.fish"
elif (( $# != 3 )); then
    printf 'Usage: %s [BASH_COMPLETION ZSH_COMPLETION FISH_COMPLETION]\n' "$0" >&2
    exit 2
fi

python3 - "$@" <<'PY'
import errno
import fcntl
import os
from pathlib import Path
import pty
import re
import select
import shutil
import signal
import struct
import subprocess
import sys
import tempfile
import termios
import time


CASES = (
    ("cntrace --rep", {"--report"}),
    ("cntrace --lang zh-", {"zh-CN", "zh-TW"}),
    ("cntrace --asn-db local-asn", {"local-asn.mmdb"}),
)
PROMPT = b"shell-smoke-ready> "
FINISHED = b"shell-smoke-finished"
WINDOW_SIZE = (24, 120, 0, 0)
TERMINAL_SEQUENCE = re.compile(r"\x1b\[[0-?]*[ -/]*[@-~]")

BASH_SETUP = r'''
source "$CNTRACE_COMPLETION_FILE"
complete -p cntrace >/dev/null
bind '"\C-xl": possible-completions'
bind -x '"\C-xd": printf "\nshell-smoke-finished\n"'
'''
ZSH_SETUP = r'''
fpath=("$CNTRACE_SMOKE_DIR" $fpath)
autoload -Uz compinit
# Exclude insecure search paths supplied by the host without prompting.
# Require the fixture to be registered by its own #compdef declaration.
compinit -D -i || exit 1
[[ $fpath[1] == "$CNTRACE_SMOKE_DIR" && ${_comps[cntrace]} == _cntrace ]] || exit 1
bindkey -e
bindkey '^Xl' list-choices
_cntrace_smoke_done() { zle -M shell-smoke-finished; }
zle -N _cntrace_smoke_done
bindkey '^Xd' _cntrace_smoke_done
'''


def read_until(fd, marker):
    output = bytearray()
    deadline = time.monotonic() + 10
    while marker not in output:
        remaining = deadline - time.monotonic()
        if remaining <= 0 or not select.select([fd], [], [], remaining)[0]:
            raise RuntimeError(f"Timed out waiting for {marker!r}. Terminal output: {output!r}")
        try:
            chunk = os.read(fd, 4096)
        except OSError as error:
            if error.errno != errno.EIO:
                raise
            chunk = b""
        if not chunk:
            raise RuntimeError(f"Shell exited before {marker!r}. Terminal output: {output!r}")
        output.extend(chunk)
    return output.decode(errors="replace")


def check_interactive(shell, flags, setup, completion, directory, command, expected):
    name = Path(shell).name
    config = directory / f"setup-{name}"
    config.write_text(setup + f"\nPS1='{PROMPT.decode()}'\n", encoding="utf-8")
    environment = dict(
        os.environ,
        LC_ALL="C", TERM="xterm", PS1="smoke> ", INPUTRC="/dev/null",
        BASH_ENV="/dev/null", HISTFILE="/dev/null", ZDOTDIR=str(directory),
        CNTRACE_SMOKE_DIR=str(directory), CNTRACE_COMPLETION_FILE=str(completion),
        CNTRACE_SMOKE_SETUP=str(config),
    )
    pid, fd = pty.fork()
    if pid == 0:
        os.chdir(directory)
        os.execve(shell, (shell, *flags), environment)

    try:
        fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", *WINDOW_SIZE))
        os.write(fd, b'source "$CNTRACE_SMOKE_SETUP"\n')
        read_until(fd, PROMPT)
        # Both shells bind these keys to list candidates and then mark the end.
        os.write(fd, command.encode() + b"\x18l\x18d")
        output = TERMINAL_SEQUENCE.sub("", read_until(fd, FINISHED))
        for candidate in expected:
            if not re.search(r"(?<![\w.-])" + re.escape(candidate) + r"(?![\w.-])", output):
                raise RuntimeError(f"Missing {candidate!r}. Terminal output: {output!r}")
    except RuntimeError as error:
        raise RuntimeError(f"{name}: {command!r}: {error}") from error
    finally:
        os.close(fd)
        try:
            os.kill(pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        os.waitpid(pid, 0)


def check_fish(shell, completion, directory, command, expected):
    result = subprocess.run(
        [shell, "--no-config", "-c", 'source "$argv[1]"; and complete -C "$argv[2]"',
         str(completion), command],
        cwd=directory, env=dict(os.environ, XDG_CONFIG_HOME=str(directory)),
        check=True, capture_output=True, text=True, timeout=10,
    )
    candidates = {line.split("\t", 1)[0] for line in result.stdout.splitlines()}
    if not expected <= candidates:
        raise RuntimeError(f"fish: expected {sorted(expected)} for {command!r}, got {sorted(candidates)}")


def main():
    completion_bash, completion_zsh, completion_fish = (Path(value).resolve() for value in sys.argv[1:])
    for path in (completion_bash, completion_zsh, completion_fish):
        if not path.is_file():
            raise RuntimeError(f"Completion file does not exist: {path}")

    shells = {name: shutil.which(name) for name in ("bash", "zsh", "fish")}
    for name, path in shells.items():
        if path is None:
            raise RuntimeError(f"Required shell is missing: {name}")

    with tempfile.TemporaryDirectory(prefix="cntrace-completions-") as temporary:
        # compaudit checks the parent of each fpath entry too. Keep both
        # levels private even when the system temp directory is shared.
        directory = Path(temporary) / "shells"
        directory.mkdir(mode=0o700)
        (directory / "_cntrace").symlink_to(completion_zsh)
        (directory / "local-asn.mmdb").touch()
        for command, expected in CASES:
            check_interactive(shells["bash"], ("--noprofile", "--norc", "-i"), BASH_SETUP,
                              completion_bash, directory, command, expected)
            check_interactive(shells["zsh"], ("-f", "-i"), ZSH_SETUP,
                              completion_zsh, directory, command, expected)
            check_fish(shells["fish"], completion_fish, directory, command, expected)
    print("Bash, Zsh, and Fish completed options, language values, and database paths.")


try:
    main()
except (RuntimeError, subprocess.SubprocessError) as error:
    sys.exit(str(error))
PY
