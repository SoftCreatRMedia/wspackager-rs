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
# WiX draws its own text over the right side of the welcome page and the
# left side of the banner. Keep those regions clear at every display scale.
Add-Type -AssemblyName System.Drawing
function Write-SetupArtwork([string]$Name, [int]$Height, [int]$X, [int]$Y, [int]$Size) {
    $canvas = [Drawing.Bitmap]::new(986, (2 * $Height), [Drawing.Imaging.PixelFormat]::Format24bppRgb)
    $graphics = [Drawing.Graphics]::FromImage($canvas)
    try {
        $graphics.Clear([Drawing.Color]::White)
        if ($Name -eq 'dialog') {
            $panel = [Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(20, 45, 65))
            try { $graphics.FillRectangle($panel, 0, 0, 330, $canvas.Height) } finally { $panel.Dispose() }
        }
        $graphics.InterpolationMode = [Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
        $graphics.DrawImage($logo, (2 * $X), (2 * $Y), (2 * $Size), (2 * $Size))
        $canvas.Save("$PWD\build\$Name.bmp", [Drawing.Imaging.ImageFormat]::Bmp)
    } finally {
        $graphics.Dispose()
        $canvas.Dispose()
    }
}
$logo = [Drawing.Image]::FromFile("$PWD\assets\wspackager.png")
try {
    Write-SetupArtwork 'banner' 58 432 4 50
    Write-SetupArtwork 'dialog' 312 19 92 128
} finally { $logo.Dispose() }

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
    & "$WixBin\candle.exe" -nologo -arch $cpu "-dCpu=$cpu" "-dVersion=$version" -out "build\$cpu.wixobj" packaging\windows\setup.wxs
    if ($LASTEXITCODE) { throw 'WiX compilation failed' }
    & "$WixBin\light.exe" -nologo -ext WixUIExtension -spdb -out "dist\wspackager-win32-$cpu.msi" "build\$cpu.wixobj"
    if ($LASTEXITCODE) { throw 'MSI linking failed' }
}
