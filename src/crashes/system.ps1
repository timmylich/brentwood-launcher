# Local, read-only queries. Keep compatibility with Windows PowerShell 2.
$ErrorActionPreference = 'SilentlyContinue'
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false)
Get-WmiObject Win32_OperatingSystem | ForEach-Object {
    "$($_.Caption) $($_.Version) (build $($_.BuildNumber))"
}
Get-WmiObject Win32_Processor | ForEach-Object { "CPU $($_.Name)" }
Get-WmiObject Win32_VideoController | ForEach-Object {
    $date = $_.DriverDate -replace '^(\d{4})(\d{2})(\d{2}).*','$1-$2-$3'
    "GPU $($_.Name) $($_.DriverVersion) $date"
}
$from = [DateTime]::FromFileTimeUtc([long]$env:SFRP_START)
$until = [DateTime]::FromFileTimeUtc([long]$env:SFRP_END).AddSeconds(5)
Get-WinEvent -FilterHashtable @{LogName='Application';ProviderName='Application Error';Id=1000;StartTime=$from;EndTime=$until} -MaxEvents 64 | ForEach-Object {
    $p = $_.Properties
    if ($p.Count -ge 9 -and $p[0].Value -eq 'gta_sa.exe' -and [long]$p[8].Value -eq [long]$env:SFRP_PID) {
        "FAULT $($p[3].Value) +$($p[7].Value)"
    }
}
