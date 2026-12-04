# Scans files with Microsoft Defender, as a user's PC would, and fails when
# Defender flags one: a false positive is caught before a release ships.
# Used by .github/workflows/security.yml and release.yml on windows-latest.
#
# Usage: scripts\defender-scan.ps1 <file or wildcard>...
# Exit: 0 clean (or Defender missing: a warning), 1 a file is flagged.
param([Parameter(Mandatory, ValueFromRemainingArguments)][string[]]$Path)
$ErrorActionPreference = "Stop"

$mp = Join-Path $env:ProgramFiles "Windows Defender\MpCmdRun.exe"
if (-not (Test-Path $mp)) {
  Write-Host "::warning::Microsoft Defender is not installed here: nothing scanned"
  exit 0
}

# GitHub's Windows runners exclude whole drives from Defender and turn cloud
# protection off. Undo both, or the scan would skip the files and miss the
# cloud (machine-learning) verdicts that users' PCs get.
try {
  $excluded = (Get-MpPreference).ExclusionPath
  if ($excluded) {
    Write-Host "Removing Defender exclusions: $($excluded -join ', ')"
    Remove-MpPreference -ExclusionPath $excluded
  }
  # Cloud lookups only; never upload the files themselves.
  Set-MpPreference -MAPSReporting Advanced -SubmitSamplesConsent NeverSend -CloudBlockLevel High
} catch {
  Write-Host "::warning::Couldn't change Defender settings: $_"
}

& $mp -SignatureUpdate | Out-Host
try {
  $s = Get-MpComputerStatus
  Write-Host "Defender engine $($s.AMEngineVersion), signatures $($s.AntivirusSignatureVersion) ($($s.AntivirusSignatureLastUpdated))"
} catch {}

$flagged = @()
foreach ($p in $Path) {
  $files = @(Get-ChildItem -Path $p -File)
  if ($files.Count -eq 0) { throw "no file matches $p" }
  foreach ($f in $files) {
    $sha = (Get-FileHash $f.FullName -Algorithm SHA256).Hash
    # -DisableRemediation: report only, don't quarantine.
    & $mp -Scan -ScanType 3 -File $f.FullName -DisableRemediation | Out-Host
    switch ($LASTEXITCODE) {
      0 { Write-Host "clean: $($f.Name) (sha256 $sha)" }
      2 { Write-Host "::error::Microsoft Defender flags $($f.Name) (sha256 $sha)"; $flagged += $f.Name }
      default { Write-Host "::warning::Defender scan of $($f.Name) ended with code $LASTEXITCODE" }
    }
  }
}

if ($flagged.Count -gt 0) {
  Get-MpThreatDetection | Format-List | Out-Host
  Get-MpThreat | Format-List ThreatName, SeverityID, Resources | Out-Host
  Write-Host "Flagged: $($flagged -join ', '). If it is a false positive, submit the file at https://www.microsoft.com/wdsi/filesubmission (see docs/SECURITY.md)."
  exit 1
}
