<#
.SYNOPSIS
Smoke-tests packaged Windows devcontainer builds without a container engine.

.DESCRIPTION
Exercises the Windows-host behavior that the POSIX smoke harness cannot reach:
native path reporting, case-insensitive ${localEnv:...} lookups, and
initializeCommand running through %ComSpec%. A batch-file fake engine answers
container lookups so `up` reaches initializeCommand before failing on the
first unsupported engine call.

.PARAMETER Archive
cargo-dist .zip archive that must contain exactly one devcontainer.exe.

.PARAMETER Wheel
PyPI wheel to install into an isolated uv virtual environment.

.PARAMETER Binary
devcontainer.exe to smoke directly.
#>
[CmdletBinding()]
param(
  [string]$Archive,
  [string]$Wheel,
  [string]$Binary
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

if (-not ($Archive -or $Wheel -or $Binary)) {
  throw 'usage: windows-smoke.ps1 [-Archive <zip>] [-Wheel <whl>] [-Binary <exe>]'
}

function New-SmokeDirectory([string]$Prefix) {
  $path = Join-Path ([IO.Path]::GetTempPath()) "$Prefix-$([guid]::NewGuid().ToString('N'))"
  New-Item -ItemType Directory -Path $path | Out-Null
  return $path
}

function Assert-True([bool]$Condition, [string]$Message) {
  if (-not $Condition) {
    throw "smoke assertion failed: $Message"
  }
}

function Assert-WindowsHostPath([string]$Value, [string]$Description) {
  Assert-True ($Value -match '^[A-Za-z]:\\') "$Description should be a drive path, got '$Value'"
  Assert-True (-not $Value.StartsWith('\\?\')) "$Description should not use a verbatim prefix, got '$Value'"
}

function Invoke-Devcontainer([string]$Exe, [string[]]$Arguments) {
  $stdout = & $Exe @Arguments 2>$null
  return [pscustomobject]@{
    ExitCode = $LASTEXITCODE
    Stdout = ($stdout -join "`n")
  }
}

function Invoke-BinarySmoke([string]$Exe) {
  Write-Host "Smoking $Exe"
  $root = New-SmokeDirectory 'devcontainer-windows-smoke'
  try {
    $version = Invoke-Devcontainer $Exe @('--version')
    Assert-True ($version.ExitCode -eq 0) "--version exited $($version.ExitCode)"
    Assert-True ($version.Stdout.Trim().Length -gt 0) '--version printed nothing'

    $basename = 'Smoke Workspace'
    $workspace = Join-Path $root $basename
    New-Item -ItemType Directory -Path (Join-Path $workspace '.devcontainer') | Out-Null
    $config = @'
{
  "image": "alpine:3.20",
  "initializeCommand": "echo initialized> initialize-marker.txt",
  "containerEnv": {
    "HOST_PROFILE": "${localEnv:userprofile}",
    "LOCAL_FOLDER": "${localWorkspaceFolder}",
    "LOCAL_BASENAME": "${localWorkspaceFolderBasename}"
  }
}
'@
    Set-Content -LiteralPath (Join-Path $workspace '.devcontainer\devcontainer.json') -Value $config -Encoding utf8

    $read = Invoke-Devcontainer $Exe @('read-configuration', '--workspace-folder', $workspace)
    Assert-True ($read.ExitCode -eq 0) "read-configuration exited $($read.ExitCode)"
    $payload = $read.Stdout | ConvertFrom-Json
    $configFile = $payload.configuration.configFilePath
    Assert-WindowsHostPath $configFile 'configFilePath'
    Assert-True ($configFile.EndsWith("\$basename\.devcontainer\devcontainer.json")) "unexpected configFilePath '$configFile'"
    $containerEnv = $payload.configuration.containerEnv
    Assert-True ($containerEnv.HOST_PROFILE -eq $env:USERPROFILE) "localEnv lookup should be case-insensitive, got '$($containerEnv.HOST_PROFILE)'"
    Assert-WindowsHostPath $containerEnv.LOCAL_FOLDER 'localWorkspaceFolder'
    Assert-True ($containerEnv.LOCAL_FOLDER.EndsWith("\$basename")) "unexpected localWorkspaceFolder '$($containerEnv.LOCAL_FOLDER)'"
    Assert-True ($containerEnv.LOCAL_BASENAME -eq $basename) "unexpected localWorkspaceFolderBasename '$($containerEnv.LOCAL_BASENAME)'"
    Assert-True ($payload.workspace.workspaceFolder -eq "/workspaces/$basename") "unexpected workspaceFolder '$($payload.workspace.workspaceFolder)'"
    $mount = $payload.workspace.workspaceMount
    Assert-True ($mount -match '^type=bind,source=[A-Za-z]:\\') "workspaceMount should bind a drive path, got '$mount'"
    Assert-True ($mount.EndsWith(",target=/workspaces/$basename")) "unexpected workspaceMount target '$mount'"
    Assert-True (-not $mount.Contains('\\?\')) "workspaceMount should not use a verbatim prefix, got '$mount'"

    $engineLog = Join-Path $root 'engine.log'
    $engine = Join-Path $root 'fake-engine.cmd'
    $engineScript = @'
@echo off
>>"%DEVCONTAINER_SMOKE_ENGINE_LOG%" echo %*
if "%~1"=="ps" exit /b 0
>&2 echo fake engine does not support %~1
exit /b 1
'@
    Set-Content -LiteralPath $engine -Value $engineScript -Encoding ascii
    $env:DEVCONTAINER_SMOKE_ENGINE_LOG = $engineLog
    try {
      $up = Invoke-Devcontainer $Exe @('up', '--workspace-folder', $workspace, '--docker-path', $engine)
    } finally {
      Remove-Item Env:DEVCONTAINER_SMOKE_ENGINE_LOG
    }
    Assert-True ($up.ExitCode -ne 0) 'up should fail once the fake engine rejects image inspection'
    $marker = Join-Path $workspace 'initialize-marker.txt'
    Assert-True (Test-Path -LiteralPath $marker) 'initializeCommand did not run through cmd.exe'
    Assert-True ((Get-Content -LiteralPath $marker -Raw).Trim() -eq 'initialized') 'unexpected initializeCommand output'
    $log = Get-Content -LiteralPath $engineLog -Raw
    Assert-True ($log -match '(?m)^ps ') "fake engine was not asked for containers: $log"
    Assert-True ($log -match 'devcontainer\.local_folder=[a-z]:\\') "id label should use a lowercase drive path: $log"
    Assert-True (-not $log.Contains('\\?\')) "id labels should not use a verbatim prefix: $log"
  } finally {
    Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue
  }
}

function Invoke-ArchiveSmoke([string]$ZipPath) {
  if (-not (Test-Path -LiteralPath $ZipPath -PathType Leaf)) {
    throw "cargo-dist archive not found: $ZipPath"
  }
  $extracted = New-SmokeDirectory 'devcontainer-windows-archive'
  try {
    Expand-Archive -LiteralPath $ZipPath -DestinationPath $extracted
    $binaries = @(Get-ChildItem -LiteralPath $extracted -Recurse -File -Filter 'devcontainer.exe')
    Assert-True ($binaries.Count -eq 1) "expected exactly one devcontainer.exe in $ZipPath, found $($binaries.Count)"
    Invoke-BinarySmoke $binaries[0].FullName
  } finally {
    Remove-Item -LiteralPath $extracted -Recurse -Force -ErrorAction SilentlyContinue
  }
}

function Invoke-WheelSmoke([string]$WheelPath) {
  if (-not (Test-Path -LiteralPath $WheelPath -PathType Leaf)) {
    throw "wheel not found: $WheelPath"
  }
  $venvRoot = New-SmokeDirectory 'devcontainer-windows-wheel'
  try {
    $venv = Join-Path $venvRoot 'venv'
    & uv venv $venv | Out-Null
    Assert-True ($LASTEXITCODE -eq 0) 'uv venv failed'
    $python = Join-Path $venv 'Scripts\python.exe'
    & uv pip install --python $python --no-deps --only-binary ':all:' $WheelPath
    Assert-True ($LASTEXITCODE -eq 0) 'uv pip install failed'
    $installed = Join-Path $venv 'Scripts\devcontainer.exe'
    Assert-True (Test-Path -LiteralPath $installed -PathType Leaf) "installed devcontainer executable not found: $installed"
    $expected = (& $python -c 'from importlib.metadata import version; print(version("devcontainer-rs"))').Trim()
    $actual = (& $installed --version).Trim()
    Assert-True ($actual -eq $expected) "expected devcontainer --version to print $expected, got $actual"
    Invoke-BinarySmoke $installed
  } finally {
    Remove-Item -LiteralPath $venvRoot -Recurse -Force -ErrorAction SilentlyContinue
  }
}

if ($Binary) {
  Invoke-BinarySmoke (Resolve-Path -LiteralPath $Binary).Path
}
if ($Archive) {
  Invoke-ArchiveSmoke (Resolve-Path -LiteralPath $Archive).Path
}
if ($Wheel) {
  Invoke-WheelSmoke (Resolve-Path -LiteralPath $Wheel).Path
}
Write-Host 'Windows smoke passed'
