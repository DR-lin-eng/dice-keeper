param(
  [Parameter(Mandatory = $true)][string]$InstallDir,
  [Parameter(Mandatory = $true)][string]$DataDir
)

$ErrorActionPreference = 'Stop'
$serviceDir = Join-Path $DataDir 'service'
$stateFile = Join-Path $serviceDir 'install-state.json'
$postgresPort = 55432
New-Item -ItemType Directory -Force -Path $serviceDir | Out-Null

function New-Secret([int]$Bytes) {
  $buffer = New-Object byte[] $Bytes
  [System.Security.Cryptography.RandomNumberGenerator]::Fill($buffer)
  return [Convert]::ToBase64String($buffer).TrimEnd('=').Replace('+', '-').Replace('/', '_')
}

if (Test-Path $stateFile) {
  $state = Get-Content $stateFile -Raw | ConvertFrom-Json
} else {
  $state = [ordered]@{
    database_password = New-Secret 32
    session_secret = New-Secret 48
    master_key = [Convert]::ToBase64String([System.Security.Cryptography.RandomNumberGenerator]::GetBytes(32))
    onebot_token = New-Secret 32
  }
  $state | ConvertTo-Json | Set-Content -Encoding UTF8 $stateFile
}

$postgresService = Get-Service -Name 'DiceKeeperPostgres' -ErrorAction SilentlyContinue
if (-not $postgresService) {
  $postgresInstaller = Join-Path $InstallDir 'prerequisites\postgresql-installer.exe'
  $postgresPrefix = Join-Path $InstallDir 'postgresql'
  $postgresData = Join-Path $DataDir 'postgresql'
  $arguments = @(
    '--mode', 'unattended', '--unattendedmodeui', 'none',
    '--prefix', $postgresPrefix, '--datadir', $postgresData,
    '--servicename', 'DiceKeeperPostgres', '--serverport', $postgresPort,
    '--superaccount', 'dice', '--superpassword', $state.database_password,
    '--disable-components', 'stackbuilder,pgAdmin', '--enable-components', 'server,commandlinetools'
  )
  $process = Start-Process -FilePath $postgresInstaller -ArgumentList $arguments -Wait -PassThru
  if ($process.ExitCode -ne 0) { throw "PostgreSQL installer exited with code $($process.ExitCode)" }
}

$serviceExe = Join-Path $serviceDir 'DiceKeeperService.exe'
Copy-Item (Join-Path $InstallDir 'prerequisites\WinSW-x64.exe') $serviceExe -Force
$escapedInstall = [System.Security.SecurityElement]::Escape($InstallDir)
$escapedData = [System.Security.SecurityElement]::Escape($DataDir)
$databaseUrl = "postgres://dice:$($state.database_password)@127.0.0.1:$postgresPort/postgres"
$xml = @"
<service>
  <id>DiceKeeper</id>
  <name>Dice Keeper</name>
  <description>Night Dice COC bot and keeper workbench</description>
  <executable>$escapedInstall\dice-server.exe</executable>
  <workingdirectory>$escapedInstall</workingdirectory>
  <env name="DATABASE_URL" value="$databaseUrl" />
  <env name="DICE_BIND" value="127.0.0.1:8080" />
  <env name="DICE_PUBLIC_URL" value="http://127.0.0.1:8080" />
  <env name="DICE_STATIC_DIR" value="$escapedInstall\web" />
  <env name="DICE_SESSION_SECRET" value="$($state.session_secret)" />
  <env name="DICE_MASTER_KEY" value="$($state.master_key)" />
  <env name="ONEBOT_ACCESS_TOKEN" value="$($state.onebot_token)" />
  <env name="RUST_LOG" value="info,dice_server=debug" />
  <logpath>$escapedData\logs</logpath>
  <log mode="roll-by-size"><sizeThreshold>10485760</sizeThreshold><keepFiles>5</keepFiles></log>
  <onfailure action="restart" delay="5 sec" />
</service>
"@
$xml | Set-Content -Encoding UTF8 (Join-Path $serviceDir 'DiceKeeperService.xml')

& icacls $serviceDir /inheritance:r /grant:r '*S-1-5-18:(OI)(CI)F' '*S-1-5-32-544:(OI)(CI)F' | Out-Null
& $serviceExe stop 2>$null
& $serviceExe uninstall 2>$null
& $serviceExe install
& $serviceExe start

for ($attempt = 0; $attempt -lt 60; $attempt++) {
  try {
    $response = Invoke-WebRequest -UseBasicParsing -TimeoutSec 2 'http://127.0.0.1:8080/api/v1/health/ready'
    if ($response.StatusCode -eq 200) { break }
  } catch { Start-Sleep -Seconds 1 }
}
Start-Process 'http://127.0.0.1:8080'
