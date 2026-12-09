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
#   GITHUB_TOKEN             read releases through the GitHub API with it
#   HUTACA_JS_DEBUG_VERSION  the js-debug version to get when the API can't be
#                            reached (e.g. 1.105.0); otherwise the newest
#   --from DIR  install from archives already in DIR (no internet, e.g. a
#               network that blocks GitHub): netcoredbg-<os>-<arch>.tar.gz (.zip
#               on Apple silicon) and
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
  local auth=()
  # CI shares the API's hourly limit for anonymous callers between many jobs.
  [ -n "${GITHUB_TOKEN:-}" ] && auth=(-H "Authorization: Bearer $GITHUB_TOKEN")
  curl -fsSL --proto '=https' --tlsv1.2 "${auth[@]}" "https://api.github.com/repos/$1/releases/latest" |
    tr ',{}' '\n\n\n' | awk -v pat="$2" '
      function emit() { if (!done && u != "" && index(u, pat)) { print u, d; done = 1 } }
      /"url": *"https:\/\/api\.github\.com\/repos\/[^"]*\/releases\/assets\// { emit(); u = ""; d = "" }
      /"digest": *"sha256:/ { d = $0; sub(/.*sha256:/, "", d); sub(/".*/, "", d) }
      /"browser_download_url":/ { match($0, /https:[^"]*/); u = substr($0, RSTART, RLENGTH) }
      END { emit() }'
}

# repo, pattern -> the newest release's download URL without the API (rate
# limited, or blocked by some networks): the release page redirects to its tag.
# A pattern that is a whole file name is that file; one ending in "-v" is
# completed with the tag's version (js-debug-dap-v1.105.0.tar.gz), or with
# HUTACA_JS_DEBUG_VERSION when set.
release_url() {
  case "$2" in
    *.tar.gz|*.zip) echo "https://github.com/$1/releases/latest/download/$2" ;;
    *-v)
      local tag="${HUTACA_JS_DEBUG_VERSION:+v${HUTACA_JS_DEBUG_VERSION#v}}"
      [ -n "$tag" ] || tag="$(curl -fsSL --proto '=https' --tlsv1.2 -o /dev/null -w '%{url_effective}' \
        "https://github.com/$1/releases/latest" | sed 's#.*/tag/##')"
      case "$tag" in v[0-9]*) echo "https://github.com/$1/releases/download/$tag/$2${tag#v}.tar.gz" ;; esac ;;
  esac
}

# repo, pattern, folder to extract into: a checked .tar.gz or .zip, from GitHub
# or --from.
fetch_and_extract() {
  local file
  if [ -n "$from" ]; then
    file="$(find "$from" -maxdepth 1 -name "*$2*" | head -1)"
    [ -n "$file" ] || { echo "    no *$2* in $from" >&2; return 1; }
    echo "    from $file (sha256 $(sha256 "$file"))"
  else
    local url sum
    url=""; sum=""
    read -r url sum < <(latest_asset "$1" "$2") || true
    [ -n "$url" ] || url="$(release_url "$1" "$2")"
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
  case "$file" in
    *.zip) unzip -qo "$file" -x '__MACOSX/*' -d "$3" ;;
    *)     tar -xzf "$file" -C "$3" ;;
  esac
}

echo "==> netcoredbg"
case "$os-$arch" in
  Linux-x86_64)  pat="netcoredbg-linux-amd64.tar.gz" ;;
  Linux-aarch64|Linux-arm64) pat="netcoredbg-linux-arm64.tar.gz" ;;
  Darwin-arm64)  pat="netcoredbg-osx-arm64.zip" ;;
  Darwin-x86_64) pat="netcoredbg-osx-amd64" ;; # newest releases ship none; --from an older one
  *) pat="" ;;
esac
if [ -n "$pat" ]; then
  rm -rf "$TOOLS/netcoredbg"
  if fetch_and_extract Samsung/netcoredbg "$pat" "$TOOLS"; then
    chmod +x "$TOOLS/netcoredbg/netcoredbg"
    echo "    $TOOLS/netcoredbg/netcoredbg"
  else
    echo "    netcoredbg not installed; install it yourself and put it on PATH" >&2
  fi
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
    # csharp-ls 0.29.0 on NuGet is a broken package ("DotnetToolSettings.xml
    # was not found"); fall back to 0.28.0 so the newest one is still tried first.
    if dotnet tool update -g csharp-ls >/dev/null 2>&1 ||
       dotnet tool update -g csharp-ls --version 0.28.0 >/dev/null 2>&1; then
      echo "    csharp-ls (in ~/.dotnet/tools)"
    else
      echo "    csharp-ls failed to install (Ctrl+F12 still works by text search)" >&2
    fi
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
