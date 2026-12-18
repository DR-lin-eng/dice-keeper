param(
  [Parameter(Mandatory = $true)][string]$PostgresRoot,
  [string]$OutputRoot = "dist"
)

$ErrorActionPreference = 'Stop'
if (Test-Path variable:PSNativeCommandUseErrorActionPreference) {
  $PSNativeCommandUseErrorActionPreference = $false
}

function Assert-PathExists {
  param([Parameter(Mandatory = $true)][string]$Path)
  if (-not (Test-Path -LiteralPath $Path)) {
    throw "Required portable bundle input is missing: $Path"
  }
}

function Get-PeMachine {
  param([Parameter(Mandatory = $true)][string]$Path)
  $stream = [System.IO.File]::OpenRead($Path)
  $reader = [System.IO.BinaryReader]::new($stream)
  try {
    if ($stream.Length -lt 64) { throw "Not a PE executable: $Path" }
    $stream.Position = 0x3c
    $peOffset = $reader.ReadInt32()
    if ($peOffset -lt 0 -or ($peOffset + 6) -gt $stream.Length) {
      throw "Invalid PE header offset: $Path"
    }
    $stream.Position = $peOffset
    if ($reader.ReadUInt32() -ne 0x00004550) { throw "Invalid PE signature: $Path" }
    return $reader.ReadUInt16()
  }
  finally {
    $reader.Dispose()
    $stream.Dispose()
  }
}

function Assert-X64Executable {
  param([Parameter(Mandatory = $true)][string]$Path)
  if ((Get-PeMachine -Path $Path) -ne 0x8664) {
    throw "Portable executable is not x64: $Path"
  }
}

$repo = (Resolve-Path (Split-Path -Parent $PSScriptRoot)).Path
$postgres = (Resolve-Path $PostgresRoot).Path
$outputBase = if ([System.IO.Path]::IsPathRooted($OutputRoot)) {
  [System.IO.Path]::GetFullPath($OutputRoot)
} else {
  [System.IO.Path]::GetFullPath((Join-Path $repo $OutputRoot))
}
$bundleName = 'DiceKeeper-Portable-x64'
$bundle = Join-Path $outputBase $bundleName
$archive = Join-Path $outputBase "$bundleName.zip"

$launcherSource = Join-Path $repo 'target\release\DiceKeeper.exe'
$serverSource = Join-Path $repo 'target\release\dice-server.exe'
$webSource = Join-Path $repo 'frontend\dist'
$postgresBin = Join-Path $postgres 'bin'
$postgresLib = Join-Path $postgres 'lib'
$postgresShare = Join-Path $postgres 'share'

foreach ($path in @(
  $launcherSource,
  $serverSource,
  (Join-Path $repo 'LICENSE'),
  (Join-Path $webSource 'index.html'),
  (Join-Path $postgresBin 'initdb.exe'),
  (Join-Path $postgresBin 'pg_ctl.exe'),
  (Join-Path $postgresBin 'pg_isready.exe'),
  (Join-Path $postgresBin 'postgres.exe'),
  $postgresLib,
  $postgresShare
)) {
  Assert-PathExists -Path $path
}

Assert-X64Executable -Path $launcherSource
Assert-X64Executable -Path $serverSource
Assert-X64Executable -Path (Join-Path $postgresBin 'postgres.exe')

New-Item -ItemType Directory -Force $outputBase | Out-Null
if (Test-Path -LiteralPath $bundle) {
  $dataPath = Join-Path $bundle 'data'
  if ((Test-Path -LiteralPath $dataPath) -and
      (Get-ChildItem -LiteralPath $dataPath -Force | Where-Object { $_.Name -ne 'README.txt' })) {
    throw 'Existing portable folder contains user data. Use a new -OutputRoot.'
  }
  Remove-Item -LiteralPath $bundle -Recurse -Force
}
if (Test-Path -LiteralPath $archive) { Remove-Item -LiteralPath $archive -Force }
New-Item -ItemType Directory -Force (Join-Path $bundle 'runtime\postgresql'), (Join-Path $bundle 'data') | Out-Null

Copy-Item -LiteralPath $launcherSource -Destination $bundle
Copy-Item -LiteralPath $serverSource -Destination $bundle
Copy-Item -LiteralPath $webSource -Destination (Join-Path $bundle 'web') -Recurse
Copy-Item -LiteralPath $postgresBin -Destination (Join-Path $bundle 'runtime\postgresql\bin') -Recurse
Copy-Item -LiteralPath $postgresLib -Destination (Join-Path $bundle 'runtime\postgresql\lib') -Recurse
Copy-Item -LiteralPath $postgresShare -Destination (Join-Path $bundle 'runtime\postgresql\share') -Recurse
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'PORTABLE-README.txt') -Destination $bundle
Copy-Item -LiteralPath (Join-Path $repo 'docs\BOT_COMMANDS.md') -Destination (Join-Path $bundle 'BOT-COMMANDS.md')
Copy-Item -LiteralPath (Join-Path $repo 'docs\LIBRARY_SHARING.md') -Destination (Join-Path $bundle 'LIBRARY-SHARING.md')
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'DATA-README.txt') -Destination (Join-Path $bundle 'data\README.txt')
Copy-Item -LiteralPath (Join-Path $repo 'LICENSE') -Destination (Join-Path $bundle 'LICENSE.txt')
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'POSTGRESQL-COPYRIGHT.txt') -Destination (Join-Path $bundle 'runtime\postgresql\COPYRIGHT.txt')

$noticeDirectory = Join-Path $bundle 'runtime\postgresql\notices'
$noticeCandidates = @(
  (Join-Path $postgres 'COPYRIGHT'),
  (Join-Path $postgres 'COPYRIGHT.txt'),
  (Join-Path $postgres 'LICENSE'),
  (Join-Path $postgres 'LICENSE.txt'),
  (Join-Path $postgres 'NOTICE'),
  (Join-Path $postgres 'NOTICE.txt'),
  (Join-Path $postgres 'doc\COPYRIGHT'),
  (Join-Path $postgres 'doc\COPYRIGHT.txt'),
  (Join-Path $postgres 'doc\LICENSE'),
  (Join-Path $postgres 'doc\LICENSE.txt'),
  (Join-Path $postgres 'doc\NOTICE'),
  (Join-Path $postgres 'doc\NOTICE.txt')
)
$noticeIndex = 0
foreach ($notice in $noticeCandidates) {
  if (Test-Path -LiteralPath $notice -PathType Leaf) {
    New-Item -ItemType Directory -Force $noticeDirectory | Out-Null
    $noticeIndex++
    $noticeName = "runtime-$noticeIndex-$([System.IO.Path]::GetFileName($notice))"
    Copy-Item -LiteralPath $notice -Destination (Join-Path $noticeDirectory $noticeName)
  }
}

$env:DICE_PORTABLE_NO_BROWSER = '1'
$env:DICE_PORTABLE_SKIP_QQ = '1'
Push-Location $bundle
try {
  & (Join-Path $bundle 'DiceKeeper.exe') --smoke-test
  if ($LASTEXITCODE -ne 0) { throw "Portable smoke test failed with code $LASTEXITCODE" }
}
finally {
  Pop-Location
}

foreach ($path in @(
  (Join-Path $bundle 'data\portable-config.json'),
  (Join-Path $bundle 'data\postgresql\PG_VERSION'),
  (Join-Path $bundle 'data\dice-server.log')
)) {
  Assert-PathExists -Path $path
}

& (Join-Path $bundle 'runtime\postgresql\bin\pg_ctl.exe') status -D (Join-Path $bundle 'data\postgresql') *> $null
if ($LASTEXITCODE -ne 3) {
  throw "Expected pg_ctl to report a stopped server, got $LASTEXITCODE"
}
# A stopped PostgreSQL returns 3. Do not let CI propagate that expected status.
$global:LASTEXITCODE = 0

Remove-Item -LiteralPath (Join-Path $bundle 'data') -Recurse -Force
New-Item -ItemType Directory -Force (Join-Path $bundle 'data') | Out-Null
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'DATA-README.txt') -Destination (Join-Path $bundle 'data\README.txt')

# Archive the directory itself so extraction always creates one self-contained folder.
Compress-Archive -LiteralPath $bundle -DestinationPath $archive -CompressionLevel Optimal

Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [System.IO.Compression.ZipFile]::OpenRead($archive)
try {
  $entries = @($zip.Entries | ForEach-Object { $_.FullName.Replace('\', '/') })
  foreach ($entry in @(
    "$bundleName/DiceKeeper.exe",
    "$bundleName/dice-server.exe",
    "$bundleName/LICENSE.txt",
    "$bundleName/BOT-COMMANDS.md",
    "$bundleName/LIBRARY-SHARING.md",
    "$bundleName/web/index.html",
    "$bundleName/runtime/postgresql/bin/postgres.exe",
    "$bundleName/runtime/postgresql/COPYRIGHT.txt",
    "$bundleName/data/README.txt"
  )) {
    if ($entries -notcontains $entry) { throw "Portable ZIP is missing: $entry" }
  }
  if ($entries | Where-Object { $_ -like "$bundleName/data/*" -and $_ -notin @("$bundleName/data/", "$bundleName/data/README.txt") }) {
    throw 'Portable ZIP contains unexpected user data'
  }
  if ($entries | Where-Object { $_ -like "$bundleName/runtime/napcat/*" -or $_ -like "$bundleName/runtime/qq/*" }) {
    throw 'Portable ZIP must not redistribute NapCat or QQ binaries'
  }
}
finally {
  $zip.Dispose()
}

Write-Host "Portable bundle created: $archive"
