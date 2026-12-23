<#
.SYNOPSIS
  Authenticode-sign TaskMind release artifacts and verify the signatures.

.DESCRIPTION
  Certificate source (choose one):
    -Thumbprint <SHA1> [-CertStore CurrentUser|LocalMachine] [-CertStoreName My]
    -PfxPath <file.pfx> -PfxPassword <password|$env:TASKMIND_SIGN_PFX_PASSWORD>

  Default targets:
    target\release\taskmind-app.exe
    release\TaskMind-<version>-portable.exe
    release\TaskMind-<version>-x64.exe
  Use -AppOnly to sign only target\release\taskmind-app.exe (before packaging),
  -ReleaseOnly to skip target\release\taskmind-app.exe, or -Files to list files.

  Timestamping uses RFC 3161 SHA-256 (default http://timestamp.digicert.com).
#>
param(
  [string]$Version,
  [string]$Thumbprint,
  [string]$PfxPath,
  [string]$PfxPassword,
  [ValidateSet('CurrentUser', 'LocalMachine')]
  [string]$CertStore = 'CurrentUser',
  [string]$CertStoreName = 'My',
  [string]$TimestampUrl = 'http://timestamp.digicert.com',
  [string[]]$Files,
  [switch]$AppOnly,
  [switch]$ReleaseOnly,
  [switch]$SkipVerify,
  [string]$SignToolPath
)

$ErrorActionPreference = 'Stop'

if ($AppOnly -and $ReleaseOnly) {
  throw 'AppOnly and ReleaseOnly cannot be used together.'
}

$root = Split-Path -Parent $PSScriptRoot

if (-not $Version) {
  $cargoToml = Join-Path $root 'Cargo.toml'
  $line = Select-String -Path $cargoToml -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1
  if (-not $line) {
    throw "Cannot read workspace version from $cargoToml. Pass -Version explicitly."
  }
  $Version = $line.Matches[0].Groups[1].Value
}

function Find-SignTool {
  param([string]$ExplicitPath, [string]$Root)
  if ($ExplicitPath) {
    if (Test-Path -LiteralPath $ExplicitPath) {
      return (Resolve-Path -LiteralPath $ExplicitPath).Path
    }
    throw "SignTool not found at $ExplicitPath"
  }
  $fromPath = Get-Command signtool.exe -ErrorAction SilentlyContinue
  if ($fromPath) {
    return $fromPath.Source
  }
  $bases = @()
  if (${env:ProgramFiles(x86)}) {
    $bases += Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
  }
  if ($env:ProgramFiles) {
    $bases += Join-Path $env:ProgramFiles 'Windows Kits\10\bin'
  }
  $candidates = @()
  foreach ($base in $bases) {
    if (Test-Path -LiteralPath $base) {
      $candidates += Get-ChildItem -LiteralPath $base -Recurse -Filter 'signtool.exe' -ErrorAction SilentlyContinue |
        Where-Object { $_.FullName -match '\\x64\\signtool\.exe$' }
    }
  }
  if ($candidates.Count -gt 0) {
    return ($candidates | Sort-Object FullName -Descending | Select-Object -First 1).FullName
  }
  throw 'signtool.exe not found. Install the Windows SDK or pass -SignToolPath.'
}

function Resolve-Targets {
  param(
    [string]$Root,
    [string]$Version,
    [string[]]$ExplicitFiles,
    [switch]$AppOnly,
    [switch]$ReleaseOnly
  )
  $result = New-Object System.Collections.Generic.List[string]
  if ($ExplicitFiles -and $ExplicitFiles.Count -gt 0) {
    foreach ($file in $ExplicitFiles) {
      if (-not (Test-Path -LiteralPath $file)) {
        throw "File not found: $file"
      }
      $result.Add((Resolve-Path -LiteralPath $file).Path)
    }
    return $result
  }
  if (-not $ReleaseOnly) {
    $appExe = Join-Path $Root 'target\release\taskmind-app.exe'
    if (Test-Path -LiteralPath $appExe) {
      $result.Add((Resolve-Path -LiteralPath $appExe).Path)
    } elseif ($AppOnly) {
      throw "Missing $appExe. Run cargo build --release -p taskmind-app first."
    }
  }
  if (-not $AppOnly) {
    $releaseDir = Join-Path $Root 'release'
    foreach ($name in @("TaskMind-$Version-portable.exe", "TaskMind-$Version-x64.exe")) {
      $candidate = Join-Path $releaseDir $name
      if (Test-Path -LiteralPath $candidate) {
        $result.Add((Resolve-Path -LiteralPath $candidate).Path)
      }
    }
  }
  if ($result.Count -eq 0) {
    throw "No targets found for version $Version. Build release artifacts first or pass -Files."
  }
  return $result
}

$signTool = Find-SignTool -ExplicitPath $SignToolPath -Root $root
$targets = Resolve-Targets -Root $root -Version $Version -ExplicitFiles $Files -AppOnly:$AppOnly -ReleaseOnly:$ReleaseOnly

$certArgs = @()
if ($Thumbprint) {
  $thumb = ($Thumbprint -replace '\s', '').ToUpperInvariant()
  $storePath = "Cert:\$CertStore\$CertStoreName"
  $cert = Get-ChildItem -Path $storePath -ErrorAction SilentlyContinue |
    Where-Object { $_.Thumbprint -eq $thumb } |
    Select-Object -First 1
  if (-not $cert) {
    throw "Code signing certificate with thumbprint $thumb not found in $storePath."
  }
  if (-not $cert.HasPrivateKey) {
    throw "Certificate $thumb has no private key."
  }
  if ($CertStore -eq 'LocalMachine') {
    $certArgs += '/sm'
  }
  if ($CertStoreName -ne 'My') {
    $certArgs += @('/s', $CertStoreName)
  }
  $certArgs += @('/sha1', $thumb)
}
elseif ($PfxPath) {
  if (-not (Test-Path -LiteralPath $PfxPath)) {
    throw "PFX file not found: $PfxPath"
  }
  $pfxResolved = (Resolve-Path -LiteralPath $PfxPath).Path
  if (-not $PfxPassword) {
    $PfxPassword = $env:TASKMIND_SIGN_PFX_PASSWORD
  }
  if (-not $PfxPassword) {
    throw 'PFX signing requires -PfxPassword or the TASKMIND_SIGN_PFX_PASSWORD environment variable.'
  }
  $certArgs = @('/f', $pfxResolved, '/p', $PfxPassword)
}
else {
  throw 'Choose a certificate source: -Thumbprint <SHA1> or -PfxPath <file.pfx>.'
}

Write-Host "TaskMind signer: version $Version"
Write-Host "signtool: $signTool"
Write-Host "timestamp: $TimestampUrl"

foreach ($target in $targets) {
  Write-Host "Signing $target"
  $signArgs = @(
    'sign',
    '/fd', 'sha256',
    '/tr', $TimestampUrl,
    '/td', 'sha256',
    '/d', 'TaskMind'
  ) + $certArgs + @($target)
  & $signTool @signArgs
  if ($LASTEXITCODE -ne 0) {
    throw "Signing failed ($LASTEXITCODE): $target"
  }
  if (-not $SkipVerify) {
    & $signTool 'verify' '/pa' '/v' $target
    if ($LASTEXITCODE -ne 0) {
      throw "Signature verification failed ($LASTEXITCODE): $target"
    }
  }
}

Write-Host 'All targets signed successfully.'
Write-Host 'Regenerate release\SHA256SUMS.txt after signing.'
