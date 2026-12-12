param([string]$WixBin)
$ErrorActionPreference = 'Stop'
Set-Location "$PSScriptRoot\..\.."
$version = (Get-Content -Raw package.json | ConvertFrom-Json).version
# MSI ProductVersion has three numeric fields. The CLI retains the full SemVer.
$productVersion = $version.Split('-')[0]
New-Item -ItemType Directory -Force -Path dist,build | Out-Null
if (!$WixBin) {
    $WixBin = Join-Path $PWD 'build\wix'
    $archive = Join-Path $PWD 'build\wix.zip'
    Invoke-WebRequest 'https://github.com/wixtoolset/wix3/releases/download/wix3141rtm/wix314-binaries.zip' -OutFile $archive -UseBasicParsing
    if ((Get-FileHash $archive).Hash -ne '6ac824e1642d6f7277d0ed7ea09411a508f6116ba6fae0aa5f2c7daa2ff43d31') { throw 'WiX checksum mismatch' }
    Expand-Archive $archive -DestinationPath $WixBin -Force
}
# Use the repository license for both the WiX dialog and the installed copy.
$license = (Get-Content -Raw -Encoding UTF8 LICENSE).Trim().Replace('\', '\\').Replace('{', '\{').Replace('}', '\}')
$paragraphs = $license -split '\r?\n\r?\n' | ForEach-Object { $_ -replace '\r?\n', ' ' }
$rtf = '{\rtf1\ansi{\fonttbl{\f0 Segoe UI;}}\f0\fs18\sa150 ' + ($paragraphs -join '\par ') + '}'
[IO.File]::WriteAllText("$PWD\build\license.rtf", $rtf, [Text.Encoding]::ASCII)

# WiX draws its own text on the right of the welcome page and left of the banner.
Add-Type -AssemblyName System.Drawing
function Write-SetupArtwork([string]$Name, [int]$Width, [int]$Height, [Drawing.Image]$Image, [Drawing.Rectangle]$Rect) {
    $canvas = [Drawing.Bitmap]::new($Width, $Height, [Drawing.Imaging.PixelFormat]::Format24bppRgb)
    $graphics = [Drawing.Graphics]::FromImage($canvas)
    try {
        $graphics.Clear([Drawing.Color]::White)
        $graphics.InterpolationMode = [Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
        $graphics.DrawImage($Image, $Rect)
        $canvas.Save("$PWD\build\$Name.bmp", [Drawing.Imaging.ImageFormat]::Bmp)
    } finally {
        $graphics.Dispose()
        $canvas.Dispose()
    }
}
$logo = [Drawing.Image]::FromFile("$PWD\assets\wspackager.png")
$art = [Drawing.Image]::FromFile("$PWD\assets\setup.png")
try {
    Write-SetupArtwork 'banner' 986 116 $logo ([Drawing.Rectangle]::new(864, 8, 100, 100))
    Write-SetupArtwork 'dialog' 986 624 $art ([Drawing.Rectangle]::new(0, -18, 330, 660))
    Write-SetupArtwork 'panel' 512 1024 $art ([Drawing.Rectangle]::new(0, 0, 512, 1024))
} finally {
    $logo.Dispose()
    $art.Dispose()
}

# Windows scales the notification's appLogoOverride down to the system icon size.
function Write-StatusIcon([string]$Name, [string]$Color) {
    $canvas = [Drawing.Bitmap]::new(192, 192)
    $graphics = [Drawing.Graphics]::FromImage($canvas)
    $fill = [Drawing.SolidBrush]::new([Drawing.ColorTranslator]::FromHtml($Color))
    $pen = [Drawing.Pen]::new([Drawing.Color]::White, 17)
    try {
        $graphics.SmoothingMode = [Drawing.Drawing2D.SmoothingMode]::AntiAlias
        $graphics.FillEllipse($fill, 4, 4, 184, 184)
        $pen.StartCap = $pen.EndCap = [Drawing.Drawing2D.LineCap]::Round
        $pen.LineJoin = [Drawing.Drawing2D.LineJoin]::Round
        if ($Name -eq 'success') {
            $graphics.DrawLines($pen, [Drawing.Point[]]@(
                [Drawing.Point]::new(48, 98),
                [Drawing.Point]::new(81, 130),
                [Drawing.Point]::new(145, 63)
            ))
        } else {
            $graphics.DrawLine($pen, 60, 60, 132, 132)
            $graphics.DrawLine($pen, 60, 132, 132, 60)
        }
        $canvas.Save("$PWD\build\$Name.png", [Drawing.Imaging.ImageFormat]::Png)
    } finally {
        $pen.Dispose()
        $fill.Dispose()
        $graphics.Dispose()
        $canvas.Dispose()
    }
}
Write-StatusIcon 'success' '#13844F'
Write-StatusIcon 'error' '#D4363E'

foreach ($cpu in 'x64', 'arm64') {
    & "$WixBin\candle.exe" -nologo -arch $cpu "-dCpu=$cpu" "-dVersion=$productVersion" -out "build\$cpu.wixobj" packaging\windows\setup.wxs
    if ($LASTEXITCODE) { throw 'WiX compilation failed' }
    & "$WixBin\light.exe" -nologo -ext WixUIExtension -spdb -out "dist\wspackager-win32-$cpu.msi" "build\$cpu.wixobj"
    if ($LASTEXITCODE) { throw 'MSI linking failed' }

    $arch = if ($cpu -eq 'x64') { 'x86_64' } else { 'aarch64' }
    $target = "$arch-pc-windows-msvc"
    $envName = 'CARGO_TARGET_' + $target.ToUpperInvariant().Replace('-', '_') + '_RUSTFLAGS'
    $previous = [Environment]::GetEnvironmentVariable($envName)
    try {
        [Environment]::SetEnvironmentVariable($envName, '-Ctarget-feature=+crt-static')
        $messages = & cargo build --locked --release --target $target --features windows-setup --bin wspackager-setup --message-format=json-render-diagnostics
        if ($LASTEXITCODE) { throw 'Rust wizard build failed' }
        $exe = $messages | ForEach-Object { ConvertFrom-Json $_ } | Where-Object { $_.executable -and $_.target.name -eq 'wspackager-setup' }
        Copy-Item -LiteralPath $exe.executable -Destination "dist\wspackager-win32-$cpu-setup.exe" -Force
    } finally {
        [Environment]::SetEnvironmentVariable($envName, $previous)
    }
}
