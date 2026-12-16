#!/bin/sh
# Installs the slop binary from the GitHub release.
#   curl -fsSL https://raw.githubusercontent.com/fals/slop/main/install.sh | sh
# Environment: SLOP_VERSION (a tag such as v0.1.0; default: the latest
# release), SLOP_INSTALL_DIR (default: ~/.local/bin), SLOP_DOWNLOAD_URL (a
# mirror of the release files). Not SLOP_BASE_URL: that is slop's model endpoint.
set -eu

repo=fals/slop
version=${SLOP_VERSION:-latest}
dir=${SLOP_INSTALL_DIR:-$HOME/.local/bin}

case "$(uname -s)" in
  Linux) os=unknown-linux-musl ;;
  Darwin) os=apple-darwin ;;
  *) echo "slop: unsupported OS $(uname -s); build from source: cargo install --git https://github.com/$repo" >&2; exit 1 ;;
esac
case "$(uname -m)" in
  x86_64 | amd64) arch=x86_64 ;;
  arm64 | aarch64) arch=aarch64 ;;
  *) echo "slop: unsupported CPU $(uname -m)" >&2; exit 1 ;;
esac
asset="slop-$arch-$os.tar.gz"
if [ -n "${SLOP_DOWNLOAD_URL:-}" ]; then
  base=$SLOP_DOWNLOAD_URL # a mirror, or CI testing this script
elif [ "$version" = latest ]; then
  base="https://github.com/$repo/releases/latest/download"
else
  base="https://github.com/$repo/releases/download/$version"
fi

fetch() {
  if command -v curl >/dev/null 2>&1; then curl -fsSL "$1" -o "$2"
  elif command -v wget >/dev/null 2>&1; then wget -q "$1" -O "$2"
  else echo "slop: needs curl or wget" >&2; exit 1
  fi
}

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
echo "slop: downloading $asset ($version)"
fetch "$base/$asset" "$tmp/$asset"
fetch "$base/$asset.sha256" "$tmp/$asset.sha256"
expected=$(cut -d' ' -f1 "$tmp/$asset.sha256")
if command -v sha256sum >/dev/null 2>&1; then
  actual=$(sha256sum "$tmp/$asset" | cut -d' ' -f1)
else
  actual=$(shasum -a 256 "$tmp/$asset" | cut -d' ' -f1)
fi
[ "$expected" = "$actual" ] || { echo "slop: checksum mismatch for $asset" >&2; exit 1; }

tar xzf "$tmp/$asset" -C "$tmp"
mkdir -p "$dir"
install -m 0755 "$tmp/slop-$arch-$os/slop" "$dir/slop"
echo "slop: installed $("$dir/slop" --version) to $dir/slop"
# nono sandbox wrapper (https://nono.sh) and its profiles
if [ -d "$tmp/slop-$arch-$os/nono" ]; then
  share="${XDG_DATA_HOME:-$HOME/.local/share}/slop/nono"
  mkdir -p "$share"
  install -m 0644 "$tmp/slop-$arch-$os/nono/"*.json "$share/"
  install -m 0755 "$tmp/slop-$arch-$os/nono/slop-nono" "$dir/slop-nono"
  echo "slop: installed $dir/slop-nono (runs slop in a nono sandbox; profiles in $share)"
fi
case ":$PATH:" in
  *":$dir:"*) ;;
  *) echo "slop: $dir is not on your PATH; add it in your shell profile: export PATH=\"$dir:\$PATH\"" ;;
esac
command -v claude >/dev/null 2>&1 || echo "slop: no \`claude\` found: install Claude Code for the claude-cli provider, or set ANTHROPIC_API_KEY / OPENAI_API_KEY"
echo "next: cd your-project && slop"
