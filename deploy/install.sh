#!/bin/sh
# Install or update the Soundmini host utility on Linux:
#   curl -fsSL https://github.com/northis/soundmini/releases/latest/download/install.sh | sh

# Everything is in a function that the last line calls: a script that was
# downloaded only in part does nothing.
main() {
    set -eu
    # CI sets the variable to install the program that it has just built.
    url=${SOUNDMINI_DOWNLOAD_URL:-https://github.com/northis/soundmini/releases/latest/download}

    [ "$(uname -s)" = Linux ] || fail "this script is for Linux"
    case $(uname -m) in
        x86_64 | amd64) arch=x86_64 ;;
        aarch64 | arm64) arch=aarch64 ;;
        *) fail "no build for $(uname -m): only x86_64 and aarch64 are supported" ;;
    esac
    command -v curl >/dev/null || fail "curl was not found"

    dir=$HOME/.local/bin
    mkdir -p "$dir"
    # Next to the target, so that the last step is a rename: a failed download
    # leaves the installed version as it was.
    tmp=$(mktemp "$dir/.soundmini.XXXXXX")
    trap 'rm -f "$tmp"' EXIT
    echo "Downloading Soundmini for $arch..."
    curl -fL --progress-bar -o "$tmp" "$url/soundmini-host-$arch-unknown-linux-musl" ||
        fail "the download failed"
    chmod 755 "$tmp"
    version=$("$tmp" --version) || fail "the downloaded program does not start"
    mv -f "$tmp" "$dir/soundmini"
    echo "Installed $version to $dir/soundmini"

    command -v docker >/dev/null ||
        echo "Docker was not found. Install it: https://docs.docker.com/engine/install/"
    case ":$PATH:" in
        *":$dir:"*) echo "Next: soundmini init" ;;
        *)
            echo "$dir is not in PATH. Log in again, or add it in your shell profile."
            echo "Next: $dir/soundmini init"
            ;;
    esac
}

fail() {
    echo "error: $1" >&2
    exit 1
}

main
