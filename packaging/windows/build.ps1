param([string]$WixBin)
$ErrorActionPreference = 'Stop'
Set-Location "$PSScriptRoot\..\.."
$version = (Get-Content -Raw package.json | ConvertFrom-Json).version
New-Item -ItemType Directory -Force -Path dist,build | Out-Null
if (!$WixBin) {
    $WixBin = Join-Path $PWD 'build\wix'
    $archive = Join-Path $PWD 'build\wix.zip'
    Invoke-WebRequest 'https://github.com/wixtoolset/wix3/releases/download/wix3141rtm/wix314-binaries.zip' -OutFile $archive -UseBasicParsing
    if ((Get-FileHash $archive).Hash -ne '6ac824e1642d6f7277d0ed7ea09411a508f6116ba6fae0aa5f2c7daa2ff43d31') { throw 'WiX checksum mismatch' }
    Expand-Archive $archive -DestinationPath $WixBin -Force
}
foreach ($cpu in 'x64', 'arm64') {
    & "$WixBin\candle.exe" -nologo -arch $cpu "-dCpu=$cpu" "-dVersion=$version" -out "build\$cpu.wixobj" packaging\windows\setup.wxs
    if ($LASTEXITCODE) { throw 'WiX compilation failed' }
    & "$WixBin\light.exe" -nologo -ext WixUIExtension -spdb -out "dist\wspackager-win32-$cpu.msi" "build\$cpu.wixobj"
    if ($LASTEXITCODE) { throw 'MSI linking failed' }
}
