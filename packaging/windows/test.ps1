$ErrorActionPreference = 'Stop'
$root = Join-Path ([System.IO.Path]::GetTempPath()) ("wspackager setup " + [guid]::NewGuid())
$dir = Join-Path $root 'Programs with spaces'
$exe = Join-Path $dir 'wspackager.exe'
$msi = (Resolve-Path "$PSScriptRoot\..\..\dist\wspackager-win32-x64.msi").Path
$keys = @(
    'HKCU:\Software\Classes\Directory\shell\SoftCreatR.wspackager',
    'HKCU:\Software\Classes\Directory\Background\shell\SoftCreatR.wspackager',
    'HKCU:\Software\SoftCreatR\wspackager'
)
foreach ($key in $keys) {
    if (Test-Path -LiteralPath $key) { throw "Already installed, refusing to change $key" }
}
function Get-UserSearchPath {
    # Windows Installer consumes a trailing separator when appending an entry.
    # Compare every original directory in order, preserving literal %variables%.
    $key = Get-Item -LiteralPath 'HKCU:\Environment'
    $value = $key.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
    return ([string]$value).TrimEnd(';')
}
$original = Get-UserSearchPath
New-Item -ItemType Directory -Path $root | Out-Null
$features = 'Core,Menus,Updates'
if ($env:GITHUB_ACTIONS -eq 'true') { $features += ',Path' }
$installed = $false
try {
    $result = Start-Process -FilePath "msiexec.exe" -ArgumentList "/i `"$msi`" /qn /norestart INSTALLFOLDER=`"$dir`" ADDLOCAL=$features /l*v `"$root\install.log`"" -Wait -PassThru
    $installed = $result.ExitCode -eq 0
    if (!$installed -or !(Test-Path $exe)) {
        Select-String -Path "$root\install.log" -Pattern 'Return value 3' -Context 6,1
        throw "Setup failed ($($result.ExitCode)) for $exe"
    }
    # Keep updater state and all fixture files inside the disposable test directory.
    $env:LOCALAPPDATA = $root
    if ((& $exe --auto-update status) -ne 'Automatic updates are on.') { throw 'Automatic updates were not enabled' }
    & $exe --auto-update off
    if ((& $exe --auto-update status) -ne 'Automatic updates are off.') { throw 'Failed to disable updates' }
    if ($env:GITHUB_ACTIONS -eq 'true') {
        $matchesInPath = @((Get-UserSearchPath).Split(';') | Where-Object { $_.TrimEnd('\') -eq $dir })
        if ($matchesInPath.Count -ne 1) { throw 'User PATH is missing or duplicated' }
    } elseif ((Get-UserSearchPath) -cne $original) { throw 'Unexpected PATH change' }
    foreach ($index in 0,1) {
        $key = $keys[$index]
        $verb = (Get-Item -LiteralPath "$key\command").GetValue('')
        $placeholder = @('%1', '%V')[$index]
        if ($verb -ne ('"' + $exe + '" --explorer-build "' + $placeholder + '\."')) { throw "Unexpected command: $verb" }
        $source = Join-Path $root "Test & Projects $index"
        Copy-Item "$PSScriptRoot\..\..\test\simple-package" $source -Recurse
        $archive = Join-Path $source 'com.example.test_v1.0.0.tar.gz'
        if (Test-Path $archive) { Remove-Item -LiteralPath $archive }
        $arguments = $verb.Substring($exe.Length + 3).Replace($placeholder, $source)
        $proc = Start-Process -FilePath $exe -ArgumentList $arguments -PassThru
        try {
            for ($n = 0; $n -lt 100; ++$n) {
                $proc.Refresh()
                if ($proc.HasExited -or $proc.MainWindowHandle -ne 0) { break }
                Start-Sleep -Milliseconds 100
            }
            if (!(Test-Path -LiteralPath $archive)) { throw "Missing archive from $key" }
            if (!$proc.HasExited) { $null = $proc.CloseMainWindow() }
            if (!$proc.WaitForExit(5000)) { throw 'Could not close the result dialog' }
            if ($proc.ExitCode -ne 0) { throw 'Explorer build failed' }
            Write-Output "Verified $key"
        } finally {
            if (!$proc.HasExited) { $proc.Kill() }
        }
    }
} finally {
    if ($installed) {
        $result = Start-Process -FilePath "msiexec.exe" -ArgumentList "/x `"$msi`" /qn /norestart" -Wait -PassThru
        if ($result.ExitCode -ne 0) { throw 'Uninstall failed' }
    }
    if (Test-Path $exe) { throw 'Executable was not removed' }
    foreach ($key in $keys) {
        if (Test-Path -LiteralPath $key) { throw "Uninstall left $key behind" }
    }
    if ((Get-UserSearchPath) -cne $original) { throw 'Uninstall changed PATH' }
    Remove-Item -LiteralPath $root -Recurse -Force
    Write-Output 'Uninstall and registry cleanup verified'
}
