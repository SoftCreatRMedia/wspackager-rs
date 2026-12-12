$ErrorActionPreference = 'Stop'
Set-Location "$PSScriptRoot\..\.."
$license = (Get-Content -Raw LICENSE).Trim() -replace '\s+', ' '
$inst = New-Object -ComObject WindowsInstaller.Installer
foreach ($cpu in 'x64','arm64') {
    $db = $inst.OpenDatabase("$PWD\dist\wspackager-win32-$cpu.msi", 0)
    $v = $db.OpenView("SELECT `Text` FROM `Control` WHERE `Dialog_` = 'LicenseAgreementDlg' AND `Type` = 'ScrollableText'")
    $v.Execute()
    $content = $v.Fetch().StringData(1) -replace '\\par ', ' '
    $v.Close()
    if (!$content.Contains($license) -or $content -match 'lorem ipsum') { throw "Incorrect $cpu MSI license" }
}

# Drive our own controls on the runner desktop without moving the mouse or stealing input.
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class SetupControls {
    [DllImport("user32.dll")] static extern IntPtr GetDlgItem(IntPtr hwnd, int id);
    [DllImport("user32.dll")] static extern IntPtr SendMessageW(IntPtr hwnd, uint msg, IntPtr wp, IntPtr lp);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr SendMessageW(IntPtr hwnd, uint msg, int wp, StringBuilder lp);
    public static void Click(IntPtr hwnd, int id) {
        SendMessageW(GetDlgItem(hwnd,id), 245, IntPtr.Zero, IntPtr.Zero);
    }
    public static string Text(IntPtr hwnd, int id) {
        var buffer = new StringBuilder(4096);
        SendMessageW(GetDlgItem(hwnd,id), 13, buffer.Capacity, buffer);
        return buffer.ToString();
    }
}
'@
$setup = "$PWD\dist\wspackager-win32-x64-setup.exe"
$proc = Start-Process -FilePath $setup -PassThru
try {
    for ($i = 0; $i -lt 100; $i++) {
        $proc.Refresh()
        if ($proc.HasExited) { throw "Setup exited with $($proc.ExitCode)" }
        $window = $proc.MainWindowHandle
        if ($window -ne 0) { break }
        Start-Sleep -Milliseconds 100
    }
    if ($window -eq 0) { throw 'No setup window' }
    [SetupControls]::Click($window,117)
    if ([SetupControls]::Text($window,103) -ne 'MIT License' -or
        ([SetupControls]::Text($window,120).Trim() -replace '\s+', ' ') -cne $license) {
        throw 'Setup did not display the full MIT license'
    }
    [SetupControls]::Click($window,2)
    if ([SetupControls]::Text($window,103) -ne 'WoltLab Suite Packager') { throw 'Cannot return from license' }
    if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
        [SetupControls]::Click($window,2)
        if (!$proc.WaitForExit(5000) -or $proc.ExitCode -ne 1602) { throw 'Cannot cancel setup' }
        Write-Output 'Verified both MSI licenses and the wizard license. Cancelled before installation.'
        return
    }
    $dir = "$env:LOCALAPPDATA\Programs\wspackager"
    if ((Test-Path $dir) -or (Test-Path 'HKCU:\Software\SoftCreatR\wspackager')) { throw 'Already installed' }
    # Disable Explorer and PATH, enable updates. Verify the MSI receives all three choices.
    foreach ($id in 110,112,114,1) { [SetupControls]::Click($window,$id) }
    for ($i = 0; $i -lt 600; $i++) {
        $title = [SetupControls]::Text($window,103)
        if ($title -notlike 'Installing*') { break }
        Start-Sleep -Milliseconds 100
    }
    if ($title -ne 'Ready to build') { throw "Setup failed: $([SetupControls]::Text($window,121))" }
    [SetupControls]::Click($window,1)
    if (!$proc.WaitForExit(5000) -or $proc.ExitCode -ne 0) { throw 'Cannot finish setup' }
    $settings = Get-ItemProperty 'HKCU:\Software\SoftCreatR\wspackager'
    if ($settings.AutoUpdate -ne 1 -or $settings.UserPath -or (Test-Path "$dir\success.png")) { throw 'Incorrect features' }
    if ((Get-FileHash "$dir\LICENSE.txt").Hash -ne (Get-FileHash LICENSE).Hash) { throw 'Missing license' }
    if ((Get-FileHash "$dir\wspackager.exe").Hash -ne (Get-FileHash native\wspackager-win32-x64.exe).Hash) { throw 'Unexpected binary' }
    $result = Start-Process -FilePath msiexec.exe -ArgumentList "/x `"$PWD\dist\wspackager-win32-x64.msi`" /qn /norestart" -Wait -PassThru
    if ($result.ExitCode -ne 0 -or (Test-Path "$dir\wspackager.exe")) { throw 'Uninstall failed' }
} finally {
    if (!$proc.HasExited) { [void]$proc.CloseMainWindow() }
    $proc.Dispose()
}
