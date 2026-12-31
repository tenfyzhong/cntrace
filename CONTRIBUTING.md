# Contributing to cntrace

For installation and usage, see the [English](README.md) or
[Simplified Chinese](README.zh-CN.md) guide.

## Set up a checkout

Use stable Rust with rustfmt and Clippy, a native linker, GNU Make and
Python 3.11 or later. Run the commands below in a Unix shell. On Windows,
use a native Rust MSVC toolchain and a shell such as Git Bash.

```sh
git clone https://github.com/tenfyzhong/cntrace.git
cd cntrace
rustup toolchain install stable --profile minimal --component clippy,rustfmt
cargo fetch --locked
make build
cargo run --locked -- --doctor
```

`make build` produces the optimized binary in `target/release`.
`--doctor` inspects local configuration without sending probes. A machine
without a usable direct interface can still run the offline test suite.

## Find the code to change

| Area | Files | What to preserve |
| --- | --- | --- |
| Arguments and translations | `src/cli.rs`, `src/i18n.rs`, `locales/` | Define options once. Keep all catalogs in sync and JSON keys stable across languages. |
| Egress and probing | `src/direct.rs`, `src/direct/`, `src/dns.rs`, `src/probe.rs` | Bind DNS and probes to the selected interface. Stop on route or binding errors. |
| Offline lookups and route evidence | `src/geo.rs`, `src/route.rs` | Keep hop lookups local. Each round must support its own evidence. Preserve an unknown result when evidence conflicts. |
| Statistics and output | `src/model.rs`, `src/quality.rs`, `src/render.rs` | Keep local send errors distinct from unanswered probes. Use the same measurements for text and JSON. |
| Distribution | `scripts/`, `.github/homebrew/`, `.github/workflows/` | Keep tags, Cargo versions, asset names and checksums consistent. |

Start from an up-to-date `main` on a topic branch. Reproduce a behavior
change with a failing test before editing the implementation. For parsers,
route patterns and statistics, include boundary cases and invariants.
For example, splitting a continuous CN2 segment across rounds must never
create a qualifying segment.

## Run checks

```sh
make check
make package
```

`make check` runs rustfmt, Clippy with warnings denied, Rust tests for all
local targets and the Python release-tool tests. For a shorter test loop use
`make test` or a focused command such as `cargo test --locked route::`.
`make package` builds the host archive in `dist/`. The archive includes the
binary, both user guides, shell completions and license notices.

Run the relevant additional checks when changing these areas.

### CLI and completions

```sh
cargo run --locked --example generate_completions
cargo test --locked --test completions
bash tests/completions.sh
```

Commit all changed files under `completions/`. The Rust test compares the
scripts with the shared CLI definition. The interactive test needs Bash,
Zsh, Fish and Python 3 on a Unix host. It exercises flags, language choices
and database paths. It also accepts installed Bash, Zsh and Fish script
paths in that order.

### Probe sockets and routing

Run the [vendored Trippy tests](vendor/trippy-core/VENDOR.md) independently.

```sh
cargo test --locked --manifest-path vendor/trippy-core/Cargo.toml --lib
```

On Linux, install iproute2, dnsmasq and tcpdump. Use a host that permits
network namespaces. Inspect the test before running it with privileges.

```sh
cargo build --locked
sudo bash tests/egress.sh
```

The test creates isolated namespaces with competing routes. It captures
IPv4 and IPv6 traffic to verify that DNS and all three probe protocols
use the direct interface. It also checks rejection of unusable routes.

### Dependencies and bundled data

Follow the [snapshot update instructions](data/README.md) for DB-IP changes.
Regenerate [third-party notices](THIRD_PARTY.md) after changing dependencies
or data filenames and review the resulting diff.

```sh
python3 scripts/third_party.py
python3 scripts/third_party.py --check
```

## Submit a pull request

Keep code, comments, commit messages and contributor documentation in English.
Update both user guides and the affected translations when changing the CLI.
Sign off each commit with `git commit -s`. Open a pull request against `main`
and describe what changed, which tests ran and any platform limitations.

The required **CI Gate** checks Linux, macOS and Windows on x86_64 and ARM64,
along with formatting, Clippy, packaging, shell completions and Linux egress.
Resolve failures before merging.

## Release a version

Maintainers need GitHub CLI access to the repository. Configure the
`HOMEBREW_TAP_TOKEN` Actions secret with a fine-grained token limited to
[tenfyzhong/homebrew-tap](https://github.com/tenfyzhong/homebrew-tap) with
read/write access to Contents and Pull requests.

1. For a patch release, increment the third component of `package.version`
   in `Cargo.toml`. Run `cargo check` and verify that `Cargo.lock` contains
   the intended package version. Submit both files through a pull request.
2. After all release changes merge and main CI passes, update a clean `main`
   checkout. Run `make help` to see the current version. For example, to
   publish 0.1.1, run the following commands.

   ```sh
   make release-check VERSION=0.1.1
   make release VERSION=0.1.1
   ```

3. The first command verifies the manifest, checkout, remote and CI without
   creating a tag. The second pushes an annotated tag without a `v` prefix.
   Follow **Release** in GitHub Actions. It retests the tagged source, builds
   six native archives and seven Homebrew bottles, tests fresh bottle
   installations and checks the draft asset digests before publication.
4. The Homebrew workflow pushes a signed-off formula change to its release
   branch. It uses `gh pr create` for a new pull request or reuses the open
   one on retries. It requests automatic squash merging with `gh pr merge`
   for the exact commit. Check that both tap jobs pass and the pull request
   merges. Install the formula or upgrade an existing copy.
   Check `cntrace --version`, `brew test tenfyzhong/tap/cntrace` and
   `brew linkage --test tenfyzhong/tap/cntrace`. Confirm that the version
   and bottle checksums match the release.

If packaging fails before publication, fix the packaging workflow through
a pull request. Dispatch **Release** from `main` with the existing tag.
The workflow verifies ancestry, tests and compiles the original commit,
and uses the updated packaging instructions. Keep published tags fixed.
If only the tap update needs a retry, dispatch **Publish to Homebrew**
with the existing release tag.

Intel Mac runners use their installed native Rust keg because Homebrew
no longer ships every Rust build dependency for Intel. The bottle script
checks the compiler host and verifies that Rust is the sole dependency
before using this path.
