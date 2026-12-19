#!/usr/bin/env bash
# Build, sign and publish a Craftbench release on GitHub.
#
# Usage: CRAFTBENCH_SIGNING_KEY=<minisign secret key file> tools/release.sh VERSION [NOTES_FILE]
#
# Needs a clean tree whose Cargo.toml version is VERSION, the x86_64-pc-windows-gnu
# target, minisign and an authenticated gh. The app's updater accepts the exe only
# with a signature by the key in src/update.rs whose trusted comment is exactly
# "craftbench vVERSION".
set -euo pipefail

VERSION="${1:?usage: tools/release.sh VERSION [NOTES_FILE]}"
NOTES="${2:-}"
[[ "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "VERSION must look like 1.5.1." >&2; exit 1; }
TAG="v$VERSION"
cd "$(dirname "$0")/.."

[[ -n "${CRAFTBENCH_SIGNING_KEY:-}" ]] || { echo "Set CRAFTBENCH_SIGNING_KEY to the minisign secret key file." >&2; exit 1; }
have=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
[[ "$have" == "$VERSION" ]] || { echo "Cargo.toml says $have, not $VERSION." >&2; exit 1; }
[[ -z "$(git status --porcelain)" ]] || { echo "The tree is not clean." >&2; exit 1; }
remote_tag=$(git ls-remote --tags origin "refs/tags/$TAG")
if git rev-parse -q --verify "refs/tags/$TAG" >/dev/null || [[ -n "$remote_tag" ]]; then
    echo "Tag $TAG already exists." >&2
    exit 1
fi
# The release tag is created at HEAD on GitHub, so HEAD must already be pushed.
git fetch -q
git merge-base --is-ancestor HEAD '@{u}' 2>/dev/null || { echo "HEAD is not on this branch's upstream: push first." >&2; exit 1; }

cargo build --locked --release --target x86_64-pc-windows-gnu
mkdir -p dist
rm -f dist/craftbench.exe dist/craftbench.exe.minisig
cp target/x86_64-pc-windows-gnu/release/craftbench.exe dist/craftbench.exe
minisign -S -s "$CRAFTBENCH_SIGNING_KEY" -t "craftbench $TAG" -m dist/craftbench.exe

# Check the signature the way the app will: the embedded key and this tag.
pub=$(sed -n 's/^pub const PUBLIC_KEY: &str = "\(.*\)";$/\1/p' src/update.rs)
minisign -V -P "$pub" -m dist/craftbench.exe | grep -qx "Trusted comment: craftbench $TAG" \
    || { echo "Signature check failed." >&2; exit 1; }

if [[ -z "$NOTES" ]]; then
    NOTES=$(mktemp)
    trap 'rm -f "$NOTES"' EXIT
    {
        echo "Craftbench $VERSION for Windows."
        echo
        echo "Already running Craftbench? Use the \"Update to $TAG\" button in its header."
        echo
        echo "SHA-256 of craftbench.exe: $(sha256sum dist/craftbench.exe | cut -d' ' -f1)"
        echo
        echo "Verify by hand: minisign -V -P $pub -m craftbench.exe"
    } > "$NOTES"
fi
gh release create "$TAG" dist/craftbench.exe dist/craftbench.exe.minisig \
    --repo nullhex-io/craftbench --target "$(git rev-parse HEAD)" --title "Craftbench $VERSION" --notes-file "$NOTES"
