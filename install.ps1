# Installs the jtp binary from GitHub releases into %LOCALAPPDATA%\Programs\jtp
# (or $env:JTP_INSTALL) and adds it to the user PATH.
#
#   irm https://raw.githubusercontent.com/DamirLut/just-texture-packer/main/install.ps1 | iex
#   .\install.ps1 v0.1.0
$ErrorActionPreference = "Stop"

$repo = if ($env:JTP_REPO) { $env:JTP_REPO } else { "DamirLut/just-texture-packer" }
$installDir = if ($env:JTP_INSTALL) { $env:JTP_INSTALL } else { Join-Path $env:LOCALAPPDATA "Programs\jtp" }
$version = if ($args.Count -gt 0) { $args[0] } else { "latest" }

$arch = if ($env:PROCESSOR_ARCHITECTURE -match "ARM") { "aarch64" } else { "x86_64" }
$target = "$arch-pc-windows-msvc"
$archive = "jtp-$target.zip"
$base = "https://github.com/$repo/releases"
if ($version -eq "latest") {
  $archiveUrl = "$base/latest/download/$archive"
  $shaUrl = "$base/latest/download/$archive.sha256"
} else {
  $archiveUrl = "$base/download/$version/$archive"
  $shaUrl = "$base/download/$version/$archive.sha256"
}

$temp = New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ([IO.Path]::GetRandomFileName()))
try {
  Write-Host "downloading $archiveUrl"
  $zip = Join-Path $temp $archive
  Invoke-WebRequest -Uri $archiveUrl -OutFile $zip

  $expected = (Invoke-WebRequest -Uri $shaUrl -UseBasicParsing).Content.Trim().Split(" ")[0]
  $actual = (Get-FileHash -Algorithm SHA256 $zip).Hash.ToLower()
  if ($actual -ne $expected) {
    throw "checksum mismatch for $archive (expected $expected, got $actual)"
  }
  Write-Host "checksum ok"

  Expand-Archive -Path $zip -DestinationPath $temp
  New-Item -ItemType Directory -Force -Path $installDir | Out-Null
  Move-Item -Force (Join-Path $temp "jtp.exe") (Join-Path $installDir "jtp.exe")

  $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
  if (($userPath -split ";") -notcontains $installDir) {
    [Environment]::SetEnvironmentVariable("Path", "$userPath;$installDir", "User")
    Write-Host "added $installDir to the user PATH — restart your terminal"
  }

  & (Join-Path $installDir "jtp.exe") --version
  Write-Host "installed to $(Join-Path $installDir 'jtp.exe')"
} finally {
  Remove-Item -Recurse -Force $temp
}
