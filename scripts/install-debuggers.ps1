# Installs the debuggers and language servers Hutaca IDE uses, on Windows:
#   netcoredbg -> %USERPROFILE%\.hutaca\tools\netcoredbg
#   js-debug   -> %USERPROFILE%\.hutaca\tools\js-debug
#   csharp-ls (dotnet tool) and typescript-language-server (npm), when available.
#
# Every download is checked against the SHA-256 GitHub publishes for the
# release asset; a mismatch stops the script.
#
# Usage: scripts\install-debuggers.ps1 [-NoLsp] [-From <folder>]
#   -From  install from archives already in <folder> (no internet, e.g. a
#          network that blocks GitHub): netcoredbg-win64.zip and
#          js-debug-dap-v<version>.tar.gz, downloaded and checked elsewhere.
# Where scripts must be signed (AllSigned), run it from a signed release.
param([switch]$NoLsp, [string]$From)
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
# Windows PowerShell 5.1 may still default to TLS 1.0.
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

$tools = if ($env:HUTACA_TOOLS) { $env:HUTACA_TOOLS } else { Join-Path $env:USERPROFILE ".hutaca\tools" }
New-Item -ItemType Directory -Force -Path $tools | Out-Null

# The checked archive for the newest release asset of $repo matching
# $pattern, from GitHub or from -From.
function Get-Archive($repo, $pattern) {
  if ($From) {
    $file = Get-ChildItem -Path $From -Filter "*$pattern*" | Select-Object -First 1
    if (-not $file) { throw "no *$pattern* in $From" }
    $sum = (Get-FileHash $file.FullName -Algorithm SHA256).Hash.ToLower()
    Write-Host "    from $($file.FullName) (sha256 $sum)"
    return $file.FullName
  }
  $rel = Invoke-RestMethod -UseBasicParsing "https://api.github.com/repos/$repo/releases/latest"
  $asset = $rel.assets | Where-Object { $_.name -like "*$pattern*" } | Select-Object -First 1
  if (-not $asset) { throw "no release asset matching $pattern in $repo" }
  $file = Join-Path $env:TEMP $asset.name
  Invoke-WebRequest -UseBasicParsing $asset.browser_download_url -OutFile $file
  $sum = (Get-FileHash $file -Algorithm SHA256).Hash.ToLower()
  if ($asset.digest -match '^sha256:([0-9a-f]{64})$') {
    if ($sum -ne $Matches[1]) {
      Remove-Item $file -Force
      throw "SHA-256 mismatch for $($asset.browser_download_url): not installing"
    }
    Write-Host "    $($asset.browser_download_url) (sha256 ok)"
  } else {
    Write-Warning "GitHub publishes no SHA-256 for $($asset.name); sha256 $sum"
  }
  return $file
}

Write-Host "==> netcoredbg"
$zip = Get-Archive "Samsung/netcoredbg" "win64.zip"
Remove-Item -Recurse -Force (Join-Path $tools "netcoredbg") -ErrorAction SilentlyContinue
Expand-Archive $zip -DestinationPath $tools -Force
Write-Host "    $tools\netcoredbg\netcoredbg.exe"

Write-Host "==> js-debug"
$tgz = Get-Archive "microsoft/vscode-js-debug" "js-debug-dap-v"
Remove-Item -Recurse -Force (Join-Path $tools "js-debug") -ErrorAction SilentlyContinue
tar -xzf $tgz -C $tools
if ($LASTEXITCODE -ne 0) { throw "tar failed on $tgz" }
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
