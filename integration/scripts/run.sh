#!/bin/bash

# Runs the integration suite against the crate as PUBLISHED on crates.io, which
# is the one thing the suite in ../tests cannot check: it compiles this working
# tree, so it stays green through a tag that never landed, an `exclude` that
# dropped a module from the package, or a feature a consumer cannot turn on.
#
#   ./scripts/run.sh
#
# Two conditions make a run meaningless rather than failing, and each one skips
# with a reason instead. A registry that cannot be asked is neither: it fails.
#
#   1. Nothing published satisfies the requirement in Cargo.toml. Before the
#      first release there is no artifact to test, and unlike an interpreted
#      language a Rust test naming a method that version does not have will not
#      COMPILE, so this gate has to cover the whole suite rather than one test.
#   2. The staging key is missing or EMPTY, in which case the database tests
#      and the keyed lookups skip from inside the suite so the reason lands in
#      the test output rather than only here. The OAuth checks and the keyless
#      lookups carry no key and run regardless.
#
# There is deliberately NO local-source escape hatch. A path dependency or a
# [patch] entry is refused outright, because a suite pointed at the working tree
# passes for the wrong reason and says so nowhere.
#
# cargo runs natively when a toolchain is present and inside the official image
# otherwise, so a dev box with no Rust and a CI runner both use this one entry
# point.

set -euo pipefail

cd "$(dirname "$0")/.."

CRATE="internetdata"
INDEX="${CRATES_INDEX:-https://index.crates.io}"
REGISTRY_SOURCE="registry+https://github.com/rust-lang/crates.io-index"
RUST_IMAGE="${RUST_IMAGE:-rust:1-slim}"
KEY_SECRET="INTERNETDATA_STAGING_KEY"

# Mirrors the requirement in Cargo.toml, which is asserted against rather than
# parsed: the range has to be evaluated before cargo is allowed to run at all,
# and two lines kept in agreement beat a semver parser written in bash.
REQUIREMENT='^4.0'
RANGE_LOW='4.0.0'
RANGE_HIGH='5.0.0'

function main() {
    local published
    useTemporaryTargetDir
    # Local source is ruled out FIRST, so a path dependency is named as one
    # rather than reported as a requirement that does not match.
    assertNoLocalSource
    assertManifestAgrees
    fetchIndex

    published="$(publishedVersions)"
    if [ -z "$published" ] ; then
        skip "no published ${CRATE} satisfies ${REQUIREMENT}, so there is no released artifact to test"
        return 0
    fi
    echo "==> ${CRATE} ${REQUIREMENT} matches published ${published//$'\n'/, }"
    assertRangeIsCurrent "$published"

    reportKey

    # Removed so every run resolves the requirement afresh. A kept lock file
    # would pin whatever the first run happened to pick, and the daily run would
    # stop noticing new releases.
    rm -f Cargo.lock
    cargoRun generate-lockfile
    assertFromTheRegistry "$published"

    cargoRun test -- --nocapture
}

# A cargo on PATH would build into this folder's target/ and leave about a
# gigabyte there, so the build gets a directory of its own for the run, unless
# the caller named one.
function useTemporaryTargetDir() {
    if [ -n "${CARGO_TARGET_DIR:-}" ] ; then
        return 0
    fi
    TEMPORARY_TARGET="$(mktemp -d)"
    export CARGO_TARGET_DIR="$TEMPORARY_TARGET"
    trap 'rm -rf "$TEMPORARY_TARGET"' EXIT
}

# The requirement this script evaluates has to be the one cargo will evaluate.
function assertManifestAgrees() {
    if ! grep -qE "^${CRATE} = \"\\${REQUIREMENT}\"$" Cargo.toml ; then
        echo "==> FAILED: Cargo.toml does not require ${CRATE} = \"${REQUIREMENT}\"," \
            "so the range this gate checks is not the one cargo would resolve" >&2
        exit 1
    fi
}

# The suite is worthless if cargo handed it the working tree, and that failure is
# silent: every test passes, against the wrong code. Both ways in are refused
# here, before a run rather than after a green one. The lock file is checked
# again afterwards, which also catches a replacement configured outside this
# directory.
function assertNoLocalSource() {
    local hits
    hits="$(grep -nE '^\s*\[patch|(^|[^a-z_])path\s*=' Cargo.toml || true)"
    if [ -n "$hits" ] ; then
        echo "==> FAILED: Cargo.toml carries a path dependency or a [patch] section," \
            "so this would not test the release:" >&2
        echo "$hits" >&2
        exit 1
    fi
    for config in .cargo/config.toml .cargo/config ; do
        if [ -e "$config" ] ; then
            echo "==> FAILED: ${config} can redirect crates.io to a local checkout," \
                "and this suite must resolve from the registry" >&2
            exit 1
        fi
    done
}

# The range must still admit the NEWEST release, or this suite quietly exercises
# an obsolete client forever: it sat on ^1.0 from 2.0.0 onwards, testing 1.2.1
# and reporting green. A major bump has to bump the range with it, and this is
# what says so.
function assertRangeIsCurrent() {
    local newestInRange="${1##*$'\n'}" newestOverall
    newestOverall="$(allPublishedVersions | sort -V | tail -1)"
    if [ -n "$newestOverall" ] && [ "$newestInRange" != "$newestOverall" ] ; then
        echo "==> FAILED: ${CRATE} ${newestOverall} is published but ${REQUIREMENT} admits" \
            "only up to ${newestInRange}, so this suite would test an obsolete client." \
            "Bump REQUIREMENT/RANGE_* here and the requirement in Cargo.toml." >&2
        exit 1
    fi
}

# The published versions inside the range.
function publishedVersions() {
    allPublishedVersions | while read -r vers ; do
        if inRange "$vers" ; then
            echo "$vers"
        fi
    done
    return 0
}

# Asks the sparse index for the crate's entry, once, into INDEX_BODY. A crate
# that does not exist answers 404, which means the same thing here as a crate
# with no version in range. Any other failure to get an answer fails the run:
# read as "nothing published", a moved or blocked index would skip every run
# from then on, green.
function fetchIndex() {
    local url response status
    url="${INDEX}/$(indexPath "$CRATE")"
    if ! response="$(curl -sS -w '\n%{http_code}' "$url")" ; then
        echo "==> FAILED: could not ask ${url} what is published" >&2
        exit 1
    fi
    status="${response##*$'\n'}"
    case "$status" in
        200) INDEX_BODY="${response%$'\n'*}" ;;
        404) INDEX_BODY="" ;;
        *)
            echo "==> FAILED: ${url} answered ${status}" >&2
            exit 1
            ;;
    esac
    # A block page answers 200 too, and every crate's entry has a version.
    if [ "$status" = 200 ] && [[ "$INDEX_BODY" != *'"vers":'* ]] ; then
        echo "==> FAILED: ${url} answered 200 with no version of ${CRATE}" >&2
        exit 1
    fi
}

# Every version the sparse index serves, ascending, yanked ones dropped. This is
# the index cargo itself resolves from, so the answer is exactly what an install
# would see.
function allPublishedVersions() {
    indexLines | sed -n 's/.*"vers":"\([^"]*\)".*/\1/p'
    return 0
}

# The sha256 the index publishes for one version's .crate file.
function publishedChecksum() {
    indexLines | grep -F "\"vers\":\"$1\"" | sed -n 's/.*"cksum":"\([0-9a-f]*\)".*/\1/p' | head -1
    return 0
}

# The index's line for each version, yanked ones dropped.
function indexLines() {
    local line
    while read -r line ; do
        case "$(printf '%s' "$line" | tr -d ' ')" in
            *'"yanked":true'*) continue ;;
            '') continue ;;
        esac
        printf '%s\n' "$line"
    done <<< "$INDEX_BODY"
    return 0
}

# The sparse index shards by name length: 1 or 2 characters live under the
# length itself, 3 under `3/<first>`, and anything longer under the first two
# characters then the next two. `internetdata` is therefore in/te/internetdata.
function indexPath() {
    local name="$1"
    case "${#name}" in
        1|2) echo "${#name}/${name}" ;;
        3) echo "3/${name:0:1}/${name}" ;;
        *) echo "${name:0:2}/${name:2:2}/${name}" ;;
    esac
}

function inRange() {
    local vers="$1" lowest highest
    lowest="$(printf '%s\n%s\n' "$vers" "$RANGE_LOW" | sort -V | head -1)"
    highest="$(printf '%s\n%s\n' "$vers" "$RANGE_HIGH" | sort -V | head -1)"
    [ "$lowest" = "$RANGE_LOW" ] && [ "$highest" = "$vers" ] && [ "$vers" != "$RANGE_HIGH" ]
}

# What cargo actually resolved, read from the lock file it just wrote. A package
# taken from a path dependency or a [patch] carries NO `source` line at all. A
# source REPLACEMENT keeps crates.io's name there, so the package's checksum is
# held to the one the index publishes for that version: the entry then proves
# the code is the released .crate rather than merely naming a version.
function assertFromTheRegistry() {
    local published="$1" block vers source checksum
    block="$(sed -n "/^name = \"${CRATE}\"\$/,/^\$/p" Cargo.lock)"
    if [ -z "$block" ] ; then
        echo "==> FAILED: ${CRATE} is not in Cargo.lock at all" >&2
        exit 1
    fi
    vers="$(printf '%s\n' "$block" | sed -n 's/^version = "\(.*\)"$/\1/p')"
    source="$(printf '%s\n' "$block" | sed -n 's/^source = "\(.*\)"$/\1/p')"
    checksum="$(printf '%s\n' "$block" | sed -n 's/^checksum = "\(.*\)"$/\1/p')"

    if [ "$source" != "$REGISTRY_SOURCE" ] ; then
        echo "==> FAILED: ${CRATE} resolved from ${source:-a local path}, not from" \
            "${REGISTRY_SOURCE}, so the tests would not be testing the release" >&2
        exit 1
    fi
    if ! printf '%s\n' "$published" | grep -qx "$vers" ; then
        echo "==> FAILED: resolved ${vers}, which is not one of ${published//$'\n'/, }" >&2
        exit 1
    fi
    if [ -z "$checksum" ] || [ "$checksum" != "$(publishedChecksum "$vers")" ] ; then
        echo "==> FAILED: the ${CRATE} ${vers} cargo resolved is not the .crate the index" \
            "publishes, so a replaced source served it" >&2
        exit 1
    fi
    echo "==> testing ${CRATE} ${vers} from ${source}"
}

# Names only, never values: these logs are public. Empty counts as absent, since
# CI interpolates a secret that does not exist to an empty string, so the
# variable is SET and a plain unset check never fires.
function reportKey() {
    if [ -n "${!KEY_SECRET:-}" ] ; then
        echo "==> ${KEY_SECRET} is set"
    else
        notice "no ${KEY_SECRET}: the database tests skip from inside the suite, the OAuth checks run"
    fi
}

function cargoRun() {
    echo "==> cargo $*"
    if command -v cargo >/dev/null 2>&1 ; then
        cargo "$@"
        return 0
    fi
    # Downloaded crates persist in a named docker VOLUME and target/ stays inside
    # the container, so neither ends up in a commit or piles up on disk, and the
    # build settings are ../scripts/cargo.sh's. The key uses docker's BARE -e
    # form, which forwards it only when it is set.
    docker run --rm -i \
        -v "$PWD:/work" \
        -v internetdata-rust-integration-cargo:/cargo \
        -e CARGO_TARGET_DIR=/target \
        -e CARGO_HOME=/cargo \
        -e CARGO_TERM_COLOR=never \
        -e CARGO_INCREMENTAL="${CARGO_INCREMENTAL:-0}" \
        -e CARGO_PROFILE_DEV_DEBUG="${CARGO_PROFILE_DEV_DEBUG:-line-tables-only}" \
        -e "$KEY_SECRET" \
        -w /work "$RUST_IMAGE" cargo "$@"
}

function skip() {
    echo "==> SKIPPED: $1"
    notice "Integration suite skipped: $1"
}

# Surfaced on the workflow run itself, so a skip is visible without opening the
# log and reading to the end of it.
function notice() {
    if [ "${GITHUB_ACTIONS:-}" = "true" ] ; then
        echo "::notice title=Integration::$1"
    fi
}

main "$@"
