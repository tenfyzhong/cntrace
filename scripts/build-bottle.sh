#!/usr/bin/env bash
set -euo pipefail

: "${FORMULA_PATH:?}" "${RELEASE_TAG:?}" "${BOTTLE_TAG:?}"

export HOMEBREW_NO_AUTO_UPDATE=1 HOMEBREW_NO_INSTALL_CLEANUP=1
tap=tenfyzhong/tap
formula="$tap/cntrace"
bottle="cntrace--$RELEASE_TAG.$BOTTLE_TAG.bottle.tar.gz"
metadata="cntrace--$RELEASE_TAG.$BOTTLE_TAG.bottle.json"

if [[ "$(brew ruby -e 'puts Utils::Bottles.tag')" != "$BOTTLE_TAG" ]]; then
    printf 'The Homebrew runner does not match bottle tag %s\n' "$BOTTLE_TAG" >&2
    exit 1
fi
if brew list --versions "$formula" >/dev/null 2>&1; then
    printf 'Use a clean Homebrew installation to build %s\n' "$formula" >&2
    exit 1
fi

# The tap may have no cntrace formula before the first release.
brew tap "$tap"
brew trust "$tap"
tap_formula="$(brew --repository "$tap")/Formula/cntrace.rb"
backup="$(mktemp)"
had_formula=false
if [[ -f "$tap_formula" ]]; then
    cp -p "$tap_formula" "$backup"
    had_formula=true
fi
cleanup() {
    local status=$?
    if brew list --versions "$formula" >/dev/null 2>&1; then
        brew uninstall --force "$formula" || status=1
    fi
    if [[ "$had_formula" == true ]]; then
        cp -p "$backup" "$tap_formula" || status=1
    else
        rm -f "$tap_formula" || status=1
    fi
    rm -f "$backup" || status=1
    exit "$status"
}
trap cleanup EXIT
cp "$FORMULA_PATH" "$tap_formula"

# Check the generated formula against the tap's audit rules before publication.
if [[ "$BOTTLE_TAG" == x86_64_linux ]]; then
    brew audit --strict "$formula"
fi

check_installation() {
    local prefix
    prefix="$(brew --prefix "$formula")"
    [[ "$("$prefix/bin/cntrace" --version)" == "cntrace $RELEASE_TAG" ]]
    brew linkage --test "$formula"
    brew test "$formula"
}

build_args=(--build-bottle)
case "$BOTTLE_TAG" in
    sequoia|tahoe)
        # Intel Homebrew no longer publishes the full Rust dependency tree.
        # The build image already has a native Rust keg. Refuse to skip any
        # new dependency or to use an unavailable toolchain.
        [[ "$(brew deps --direct --include-build "$formula")" == rust ]]
        rust_bin="$(brew --prefix rust)/bin"
        "$rust_bin/cargo" --version
        "$rust_bin/rustc" --version --verbose | grep -Fx 'host: x86_64-apple-darwin'
        build_args+=(--ignore-dependencies)
        ;;
esac
brew install "${build_args[@]}" "$formula"
check_installation
brew bottle --json --no-rebuild \
    --root-url "https://github.com/tenfyzhong/cntrace/releases/download/$RELEASE_TAG" "$formula"
test -s "$bottle"
test -s "$metadata"

brew uninstall --force "$formula"
HOMEBREW_DEVELOPER=1 brew install --force-bottle "$PWD/$bottle"
check_installation

# Homebrew uses a double hyphen locally and a single hyphen for published assets.
mv "$bottle" "${bottle/cntrace--/cntrace-}"
