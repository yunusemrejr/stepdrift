# Installs stepdrift for the current user. Windows.
#   irm https://raw.githubusercontent.com/yunusemrejr/stepdrift/main/install.ps1 | iex
$ErrorActionPreference = 'Stop'

$tool = 'stepdrift'
$base = "https://github.com/yunusemrejr/$tool/releases/latest/download"
# A 32-bit or emulated PowerShell session may report the process CPU.
$cpu = $env:PROCESSOR_ARCHITECTURE
if ($env:PROCESSOR_ARCHITEW6432) { $cpu = $env:PROCESSOR_ARCHITEW6432 }
if ($env:PLANTBENCH_ARCH) { $cpu = $env:PLANTBENCH_ARCH }
$arch = switch ($cpu) {
    'ARM64' { 'arm64' }
    'AMD64' { 'x64' }
    'x64'   { 'x64' }
    default { throw "Unsupported Windows architecture '$cpu'. Choose x64 or arm64." }
}
$asset = "$tool-windows-$arch.exe"
$dir = Join-Path $env:LOCALAPPDATA "Programs\$tool"
$exe = Join-Path $dir "$tool.exe"
$tmp = Join-Path ([IO.Path]::GetTempPath()) ([IO.Path]::GetRandomFileName())

New-Item -ItemType Directory -Force -Path $dir, $tmp | Out-Null
try {
    Write-Host "Downloading $asset"
    Invoke-WebRequest -UseBasicParsing "$base/$asset" -OutFile (Join-Path $tmp $asset)
    Invoke-WebRequest -UseBasicParsing "$base/SHA256SUMS" -OutFile (Join-Path $tmp 'SHA256SUMS')

    $line = Get-Content (Join-Path $tmp 'SHA256SUMS') | Where-Object { ($_ -split '\s+')[1] -in @($asset, "*$asset") }
    if (@($line).Count -ne 1 -or $line -notmatch '^[0-9a-fA-F]{64}\s') {
        throw "Expected one SHA-256 checksum for $asset"
    }
    $want = ($line -split '\s+')[0].ToLower()
    $got = (Get-FileHash -Algorithm SHA256 (Join-Path $tmp $asset)).Hash.ToLower()
    if ($want -ne $got) { throw "checksum mismatch for $asset (expected $want, got $got)" }

    Copy-Item -LiteralPath (Join-Path $tmp $asset) -Destination $exe -Force
} finally {
    Remove-Item -LiteralPath $tmp -Recurse -Force
}

$userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
if (($userPath -split ';') -notcontains $dir) {
    [Environment]::SetEnvironmentVariable('Path', ((@($userPath, $dir) | Where-Object { $_ }) -join ';'), 'User')
    Write-Host "Added $dir to your PATH (open a new terminal to use it)."
}
Write-Host "Installed $exe"
Write-Host "Try it: $tool demo"
