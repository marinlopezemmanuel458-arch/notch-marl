# Genera los logos PNG del paquete MSIX (formas simples, sin dependencias).
Add-Type -AssemblyName System.Drawing

$dir = Join-Path $PSScriptRoot "Assets"
New-Item -ItemType Directory -Path $dir -Force | Out-Null

function New-Logo([int]$w, [int]$h, [string]$name) {
    $bmp = New-Object System.Drawing.Bitmap($w, $h)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $g.Clear([System.Drawing.Color]::FromArgb(255, 8, 8, 10))

    $u = [Math]::Min($w, $h) / 100.0
    $bw = 52 * $u
    $bh = 18 * $u
    $bx = ($w - $bw) / 2
    $by = ($h - $bh) / 2

    $white = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::White)
    $g.FillEllipse($white, $bx, $by, $bh, $bh)
    $g.FillEllipse($white, $bx + $bw - $bh, $by, $bh, $bh)
    $g.FillRectangle($white, $bx + $bh / 2, $by, $bw - $bh, $bh)

    $dark = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(255, 8, 8, 10))
    $g.FillEllipse($dark, $bx + $bw * 0.68, $by + $bh / 2 - 2.2 * $u, 4.4 * $u, 4.4 * $u)

    $path = Join-Path $dir $name
    $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose()
    $bmp.Dispose()
    Write-Host "  $name ($w x $h)"
}

Write-Host "Generando assets en $dir"
New-Logo 50 50 "StoreLogo.png"
New-Logo 44 44 "Square44x44Logo.png"
New-Logo 150 150 "Square150x150Logo.png"
New-Logo 310 150 "Wide310x150Logo.png"
New-Logo 620 300 "SplashScreen.png"
