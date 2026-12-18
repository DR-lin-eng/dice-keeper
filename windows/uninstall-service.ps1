param([Parameter(Mandatory = $true)][string]$DataDir)
$ErrorActionPreference = 'SilentlyContinue'
$serviceExe = Join-Path $DataDir 'service\DiceKeeperService.exe'
if (Test-Path $serviceExe) {
  & $serviceExe stop
  & $serviceExe uninstall
}
# PostgreSQL and its data intentionally remain for recoverability.
