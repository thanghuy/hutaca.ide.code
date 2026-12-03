#!/usr/bin/env bash
# Installs the debuggers and language servers Hutaca IDE uses, for the
# current user, on macOS and Linux:
#   netcoredbg                  .NET debugger (DAP)        -> ~/.hutaca/tools/netcoredbg
#   js-debug                    Chrome/Edge debugger (DAP) -> ~/.hutaca/tools/js-debug
#   csharp-ls                   C# language server         (dotnet tool, if dotnet is installed)
#   typescript-language-server  TS/JS language server      (npm -g, if npm is installed)
# Usage: scripts/install-debuggers.sh [--no-lsp]
set -euo pipefail

TOOLS="${HUTACA_TOOLS:-$HOME/.hutaca/tools}"
mkdir -p "$TOOLS"
os="$(uname -s)"; arch="$(uname -m)"

latest_asset() { # repo, pattern -> download URL of the newest release asset matching pattern
  curl -fsSL "https://api.github.com/repos/$1/releases/latest" |
    grep -o "\"browser_download_url\": *\"[^\"]*$2[^\"]*\"" | head -1 | sed 's/.*"\(https[^"]*\)"/\1/'
}

echo "==> netcoredbg"
case "$os-$arch" in
  Linux-x86_64)  pat="netcoredbg-linux-amd64.tar.gz" ;;
  Linux-aarch64|Linux-arm64) pat="netcoredbg-linux-arm64.tar.gz" ;;
  Darwin-*)      pat="netcoredbg-osx-amd64.tar.gz" ;; # Apple Silicon runs it with Rosetta 2
  *) pat="" ;;
esac
if [ -n "$pat" ]; then
  url="$(latest_asset Samsung/netcoredbg "$pat")"
  rm -rf "$TOOLS/netcoredbg"
  curl -fsSL "$url" | tar -xz -C "$TOOLS"
  echo "    $TOOLS/netcoredbg/netcoredbg"
else
  echo "    no netcoredbg build for $os-$arch; install it yourself and put it on PATH"
fi

echo "==> js-debug"
url="$(latest_asset microsoft/vscode-js-debug "js-debug-dap-v")"
rm -rf "$TOOLS/js-debug"
curl -fsSL "$url" | tar -xz -C "$TOOLS"
echo "    $TOOLS/js-debug/src/dapDebugServer.js"

if [ "${1:-}" != "--no-lsp" ]; then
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
