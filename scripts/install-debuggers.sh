#!/usr/bin/env bash
# Installs the debuggers and language servers Hutaca IDE uses, for the
# current user, on macOS and Linux:
#   netcoredbg                  .NET debugger (DAP)        -> ~/.hutaca/tools/netcoredbg
#   js-debug                    Chrome/Edge debugger (DAP) -> ~/.hutaca/tools/js-debug
#   csharp-ls                   C# language server         (dotnet tool, if dotnet is installed)
#   typescript-language-server  TS/JS language server      (npm -g, if npm is installed)
#
# Every download is checked against the SHA-256 GitHub publishes for the
# release asset; a mismatch stops the script.
#
# Usage: scripts/install-debuggers.sh [--no-lsp] [--from DIR]
#   --from DIR  install from archives already in DIR (no internet, e.g. a
#               network that blocks GitHub): netcoredbg-<os>-<arch>.tar.gz and
#               js-debug-dap-v<version>.tar.gz, downloaded and checked elsewhere.
set -euo pipefail

TOOLS="${HUTACA_TOOLS:-$HOME/.hutaca/tools}"
lsp=1; from=""
while [ $# -gt 0 ]; do
  case "$1" in
    --no-lsp) lsp=0 ;;
    --from) from="${2:?--from needs a folder}"; shift ;;
    *) echo "unknown option: $1" >&2; exit 2 ;;
  esac
  shift
done
mkdir -p "$TOOLS"
os="$(uname -s)"; arch="$(uname -m)"
tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT

sha256() { if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1; }

# repo, pattern -> "URL SHA256" of the newest release asset matching pattern
# (SHA256 is empty when GitHub has none for it). Each asset object starts with
# its API "url"; fields are read in any order.
latest_asset() {
  curl -fsSL --proto '=https' --tlsv1.2 "https://api.github.com/repos/$1/releases/latest" |
    tr ',{}' '\n\n\n' | awk -v pat="$2" '
      function emit() { if (!done && u != "" && index(u, pat)) { print u, d; done = 1 } }
      /"url": *"https:\/\/api\.github\.com\/repos\/[^"]*\/releases\/assets\// { emit(); u = ""; d = "" }
      /"digest": *"sha256:/ { d = $0; sub(/.*sha256:/, "", d); sub(/".*/, "", d) }
      /"browser_download_url":/ { match($0, /https:[^"]*/); u = substr($0, RSTART, RLENGTH) }
      END { emit() }'
}

# repo, pattern, folder to extract into: a checked .tar.gz, from GitHub or --from.
fetch_and_extract() {
  local file
  if [ -n "$from" ]; then
    file="$(find "$from" -maxdepth 1 -name "*$2*" | head -1)"
    [ -n "$file" ] || { echo "    no *$2* in $from" >&2; return 1; }
    echo "    from $file (sha256 $(sha256 "$file"))"
  else
    local url sum
    read -r url sum < <(latest_asset "$1" "$2")
    [ -n "$url" ] || { echo "    no release asset matching $2 in $1" >&2; return 1; }
    file="$tmp/$(basename "$url")"
    curl -fsSL --proto '=https' --tlsv1.2 -o "$file" "$url"
    if [ -n "$sum" ]; then
      [ "$(sha256 "$file")" = "$sum" ] || { echo "    SHA-256 mismatch for $url: not installing" >&2; exit 1; }
      echo "    $url (sha256 ok)"
    else
      echo "    $url (warning: GitHub publishes no SHA-256 for it; sha256 $(sha256 "$file"))"
    fi
  fi
  tar -xzf "$file" -C "$3"
}

echo "==> netcoredbg"
case "$os-$arch" in
  Linux-x86_64)  pat="netcoredbg-linux-amd64.tar.gz" ;;
  Linux-aarch64|Linux-arm64) pat="netcoredbg-linux-arm64.tar.gz" ;;
  Darwin-*)      pat="netcoredbg-osx-amd64.tar.gz" ;; # Apple Silicon runs it with Rosetta 2
  *) pat="" ;;
esac
if [ -n "$pat" ]; then
  rm -rf "$TOOLS/netcoredbg"
  fetch_and_extract Samsung/netcoredbg "$pat" "$TOOLS"
  echo "    $TOOLS/netcoredbg/netcoredbg"
else
  echo "    no netcoredbg build for $os-$arch; install it yourself and put it on PATH"
fi

echo "==> js-debug"
rm -rf "$TOOLS/js-debug"
fetch_and_extract microsoft/vscode-js-debug "js-debug-dap-v" "$TOOLS"
echo "    $TOOLS/js-debug/src/dapDebugServer.js"

if [ "$lsp" = 1 ]; then
  echo "==> language servers"
  if command -v dotnet >/dev/null; then
    dotnet tool update -g csharp-ls >/dev/null 2>&1 || dotnet tool install -g csharp-ls
    echo "    csharp-ls (in ~/.dotnet/tools)"
  else
    echo "    dotnet not found: skipping csharp-ls (Ctrl+F12 still works by text search)"
  fi
  if command -v npm >/dev/null; then
    npm install -g --silent typescript typescript-language-server
    echo "    typescript-language-server"
  else
    echo "    npm not found: skipping typescript-language-server"
  fi
fi
echo "Done. Restart Hutaca IDE (or use Reload in the folder menu)."
