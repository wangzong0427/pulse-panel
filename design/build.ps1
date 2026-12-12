$ErrorActionPreference="Stop"
Push-Location "$PSScriptRoot\.."
try {
    cargo run --offline --release -- --demo
    if ($LASTEXITCODE -ne 0) {throw "Build failed"}
    Add-Type -AssemblyName System.Drawing
    $im=[Drawing.Image]::FromFile("$pwd\outputs\preview.bmp")
    try {$im.Save("$pwd\outputs\panel.png",[Drawing.Imaging.ImageFormat]::Png)} finally {$im.Dispose()}
    $png=[Convert]::ToBase64String([IO.File]::ReadAllBytes("$pwd\outputs\panel.png"))
    (Get-Content design/settings.html -Raw -Encoding UTF8).Replace('__PREVIEW__',$png) | Set-Content outputs/settings.html -Encoding UTF8
} finally {Pop-Location}
