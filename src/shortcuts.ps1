$ErrorActionPreference = 'Stop'
$shell = New-Object -ComObject WScript.Shell
foreach ($folder in 'DesktopDirectory', 'Programs') {
    $dir = [Environment]::GetFolderPath($folder)
    $old = Join-Path $dir 'SFRP.lnk'
    $link = Join-Path $dir 'Brentwood Project.lnk'
    if ((Test-Path -LiteralPath $old -PathType Leaf) -and ($shell.CreateShortcut($old).TargetPath -eq $env:SFRP_EXE)) {
        if (!(Test-Path -LiteralPath $link)) {
            [IO.File]::Move($old, $link)
        } elseif ($shell.CreateShortcut($link).TargetPath -eq $env:SFRP_EXE) {
            Remove-Item -LiteralPath $old
        }
    }
    if (!(Test-Path -LiteralPath $link -PathType Leaf)) { continue }
    # Open existing only and deny deletion until Save has finished.
    $lock = [IO.File]::Open($link, 'Open', 'Read', 'ReadWrite')
    try {
        $shortcut = $shell.CreateShortcut($link)
        if ($shortcut.TargetPath -ne $env:SFRP_EXE) { continue }
        $shortcut.IconLocation = "$env:SFRP_ICON,0"
        $shortcut.Save()
    } finally {
        $lock.Dispose()
    }
}
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\SFRP'
if ((Test-Path $key) -and (Get-ItemProperty $key).DisplayIcon -eq $env:SFRP_EXE) {
    Set-ItemProperty $key DisplayName "Brentwood Project"
    Set-ItemProperty $key DisplayVersion $env:SFRP_VERSION
}
Get-ChildItem -LiteralPath (Split-Path $env:SFRP_EXE) -Filter 'sfrp-*.ico' |
    Where-Object { !$_.PSIsContainer -and $_.FullName -ne $env:SFRP_ICON } |
    Remove-Item -ErrorAction SilentlyContinue
