$ErrorActionPreference = 'Stop'
$root = Join-Path ([System.IO.Path]::GetTempPath()) ("wspackager setup " + [guid]::NewGuid())
$dir = Join-Path $root 'Programs with spaces'
$exe = Join-Path $dir 'wspackager.exe'
$msi = (Resolve-Path "$PSScriptRoot\..\..\dist\wspackager-win32-x64.msi").Path
$keys = @(
    'HKCU:\Software\Classes\Directory\shell\SoftCreatR.wspackager',
    'HKCU:\Software\Classes\Directory\Background\shell\SoftCreatR.wspackager',
    'HKCU:\Software\Classes\AppUserModelId\SoftCreatR.wspackager',
    'HKCU:\Software\Classes\wspackager-log',
    'HKCU:\Software\Classes\wspackager-show',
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
    $savedAppData = $env:LOCALAPPDATA
    $env:LOCALAPPDATA = $root
    if ((& $exe --auto-update status) -ne 'Automatic updates are on.') { throw 'Automatic updates were not enabled' }
    & $exe --auto-update off
    if ((& $exe --auto-update status) -ne 'Automatic updates are off.') { throw 'Failed to disable updates' }
    if ($env:GITHUB_ACTIONS -eq 'true') {
        $matchesInPath = @((Get-UserSearchPath).Split(';') | Where-Object { $_.TrimEnd('\') -eq $dir })
        if ($matchesInPath.Count -ne 1) { throw 'User PATH is missing or duplicated' }
    } elseif ((Get-UserSearchPath) -cne $original) { throw 'Unexpected PATH change' }
    $app = Get-ItemProperty -LiteralPath $keys[2]
    $icon = Join-Path $dir 'wspackager.png'
    if ($app.DisplayName -ne 'WoltLab Suite Packager' -or $app.IconUri -ne $icon -or !(Test-Path $icon)) {
        throw 'Missing Windows notification identity or logo'
    }
    Add-Type -TypeDefinition @'
using System.Runtime.InteropServices;
public static class PackagerResources {
    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    public static extern uint ExtractIconEx(string file, int index, System.IntPtr large, System.IntPtr small, uint count);
}
'@
    if ([PackagerResources]::ExtractIconEx($exe, -1, [IntPtr]::Zero, [IntPtr]::Zero, 0) -lt 1) {
        throw 'Executable has no embedded icons'
    }
    $protocol = (Get-Item -LiteralPath ($keys[3] + '\shell\open\command')).GetValue('')
    if ($protocol -ne ('"' + $exe + '" --open-log "%1"')) { throw 'Incorrect log protocol handler' }
    $show = (Get-Item -LiteralPath ($keys[4] + '\shell\open\command')).GetValue('')
    if ($show -ne ('"' + $exe + '" --show-package "%1"')) { throw 'Incorrect archive protocol handler' }
    foreach ($name in 'success.png','error.png') {
        if (!(Test-Path -LiteralPath (Join-Path $dir $name))) { throw "Missing $name" }
    }
    $logs = Join-Path $root 'wspackager\logs'
    $links = Join-Path $root 'wspackager\notifications'
    foreach ($index in 0,1) {
        $key = $keys[$index]
        if ((Get-ItemProperty -LiteralPath $key).Icon -ne ('"' + $exe + '",0')) {
            throw "Incorrect Explorer icon for $key"
        }
        $verb = (Get-Item -LiteralPath "$key\command").GetValue('')
        $placeholder = @('%1', '%V')[$index]
        if ($verb -ne ('"' + $exe + '" --explorer-build "' + $placeholder + '\."')) { throw "Unexpected command: $verb" }
        $source = Join-Path $root "Test & Projects $index"
        Copy-Item "$PSScriptRoot\..\..\test\simple-package" $source -Recurse
        $archive = Join-Path $source 'com.example.test_v1.0.0.tar.gz'
        $arguments = $verb.Substring($exe.Length + 3).Replace($placeholder, $source)
        foreach ($expected in 0,1) {
            if (Test-Path $archive) { Remove-Item -LiteralPath $archive }
            if ($expected -eq 1) { Remove-Item -LiteralPath (Join-Path $source 'package.xml') }
            $start = [Diagnostics.ProcessStartInfo]::new($exe, $arguments)
            $start.UseShellExecute = $false
            $proc = [Diagnostics.Process]::Start($start)
            try {
                # An Explorer build must finish without waiting for a user to dismiss a dialog.
                if (!$proc.WaitForExit(10000)) { throw "Explorer command blocked for $key" }
                if ($proc.ExitCode -ne $expected -or (Test-Path $archive) -ne ($expected -eq 0)) {
                    throw "Unexpected build result for $key (exit $($proc.ExitCode))"
                }
                $locations = @(Get-ChildItem -LiteralPath $links -Filter '*.path')
                if ($locations.Count -ne ($index + 1)) { throw 'Expected one archive link per successful build only' }
                $matching = @($locations | Where-Object {
                    $_.Name -match '^[a-f0-9]{32}\.path$' -and (Get-Content -LiteralPath $_.FullName -Raw -Encoding utf8) -eq $archive
                })
                if ($matching.Count -ne 1) { throw 'Notification does not identify the exact output archive' }
                $reports = @(Get-ChildItem -LiteralPath $logs -Filter '*.log' -ErrorAction SilentlyContinue)
                if ($reports.Count -ne ($index + $expected)) { throw 'Expected one log per failed build only' }
                if ($expected -eq 1) {
                    $matching = @($reports | Where-Object {
                        $report = Get-Content -LiteralPath $_.FullName -Raw
                        $_.Name -match '^[a-f0-9]{32}\.log$' -and $report.Contains($source) -and $report.Contains('PACKAGE_XML_INACCESSIBLE')
                    })
                    if ($matching.Count -ne 1) { throw 'Missing diagnostics for the failed package' }
                }
            } finally {
                if (!$proc.HasExited) { $proc.Kill() }
                $proc.Dispose()
            }
        }
        Write-Output "Verified nonblocking success and failure for $key"
    }
} finally {
    if ($savedAppData) { $env:LOCALAPPDATA = $savedAppData }
    if ($installed) {
        $result = Start-Process -FilePath "msiexec.exe" -ArgumentList "/x `"$msi`" /qn /norestart" -Wait -PassThru
        if ($result.ExitCode -ne 0) { throw 'Uninstall failed' }
    }
    foreach ($name in 'wspackager.exe','LICENSE.txt','wspackager.png','success.png','error.png') {
        if (Test-Path -LiteralPath (Join-Path $dir $name)) { throw "Uninstall left $name behind" }
    }
    foreach ($key in $keys) {
        if (Test-Path -LiteralPath $key) { throw "Uninstall left $key behind" }
    }
    if ((Get-UserSearchPath) -cne $original) { throw 'Uninstall changed PATH' }
    Remove-Item -LiteralPath $root -Recurse -Force
    Write-Output 'Uninstall and registry cleanup verified'
}
