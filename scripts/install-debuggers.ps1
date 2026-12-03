# Installs the debuggers and language servers Hutaca IDE uses, on Windows:
#   netcoredbg -> %USERPROFILE%\.hutaca\tools\netcoredbg
#   js-debug   -> %USERPROFILE%\.hutaca\tools\js-debug
#   csharp-ls (dotnet tool) and typescript-language-server (npm), when available.
# Usage: powershell -ExecutionPolicy Bypass -File scripts\install-debuggers.ps1 [-NoLsp]
param([switch]$NoLsp)
$ErrorActionPreference = "Stop"
$tools = if ($env:HUTACA_TOOLS) { $env:HUTACA_TOOLS } else { Join-Path $env:USERPROFILE ".hutaca\tools" }
New-Item -ItemType Directory -Force -Path $tools | Out-Null

function Latest-Asset($repo, $pattern) {
  $rel = Invoke-RestMethod "https://api.github.com/repos/$repo/releases/latest"
  ($rel.assets | Where-Object { $_.name -like "*$pattern*" } | Select-Object -First 1).browser_download_url
}

Write-Host "==> netcoredbg"
$zip = Join-Path $env:TEMP "netcoredbg.zip"
Invoke-WebRequest (Latest-Asset "Samsung/netcoredbg" "win64.zip") -OutFile $zip
Remove-Item -Recurse -Force (Join-Path $tools "netcoredbg") -ErrorAction SilentlyContinue
Expand-Archive $zip -DestinationPath $tools -Force
Write-Host "    $tools\netcoredbg\netcoredbg.exe"

Write-Host "==> js-debug"
$tgz = Join-Path $env:TEMP "js-debug.tar.gz"
Invoke-WebRequest (Latest-Asset "microsoft/vscode-js-debug" "js-debug-dap-v") -OutFile $tgz
Remove-Item -Recurse -Force (Join-Path $tools "js-debug") -ErrorAction SilentlyContinue
tar -xzf $tgz -C $tools
Write-Host "    $tools\js-debug\src\dapDebugServer.js"

if (-not $NoLsp) {
  Write-Host "==> language servers"
  if (Get-Command dotnet -ErrorAction SilentlyContinue) {
    dotnet tool update -g csharp-ls 2>$null; if ($LASTEXITCODE -ne 0) { dotnet tool install -g csharp-ls }
  } else { Write-Host "    dotnet not found: skipping csharp-ls" }
  if (Get-Command npm -ErrorAction SilentlyContinue) {
    npm install -g --silent typescript typescript-language-server
  } else { Write-Host "    npm not found: skipping typescript-language-server" }
}
Write-Host "Done. Restart Hutaca IDE (or use Reload in the folder menu)."
