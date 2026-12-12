#Requires -Version 7.0
param([Parameter(Mandatory)][string]$Tag)
$ErrorActionPreference = 'Stop'
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    $target = 'x86_64-pc-windows-msvc'
    $targetDir = Join-Path $PWD 'target'
    cargo test --locked --target $target --target-dir $targetDir
    if ($LASTEXITCODE -ne 0) { throw 'Tests failed' }
    cargo build --locked --release --target $target --target-dir $targetDir
    if ($LASTEXITCODE -ne 0) { throw 'Build failed' }

    $bin = Join-Path $targetDir "$target/release"
    $stage = Join-Path $targetDir "package-$([guid]::NewGuid().ToString('N'))"
    $null = New-Item -Type Directory -Path $stage
    $null = New-Item -Type Directory -Path dist -Force
    Copy-Item -LiteralPath "$bin/pulse-panel.exe" -Destination "$stage/PulsePanel.exe"
    Copy-Item -LiteralPath "$bin/PulsePanel.Sensor.exe" -Destination $stage
    Copy-Item -LiteralPath README.md -Destination $stage

    $safeTag = ($Tag -replace '[^a-zA-Z0-9._-]', '-')
    $safeTag = $safeTag.Substring(0, [Math]::Min(80, $safeTag.Length))
    $name = "PulsePanel-$safeTag-windows-x64.zip"
    $zip = Join-Path $PWD "dist/$name"
    $files = @('PulsePanel.exe', 'PulsePanel.Sensor.exe', 'README.md')
    $paths = @($files | ForEach-Object { Join-Path $stage $_ })
    Compress-Archive -LiteralPath $paths -DestinationPath $zip -Force
    $check = Join-Path $stage 'verify'
    Expand-Archive -LiteralPath $zip -DestinationPath $check
    foreach ($file in $files) {
        $source = Get-FileHash -LiteralPath "$stage/$file" -Algorithm SHA256
        $copy = Get-FileHash -LiteralPath "$check/$file" -Algorithm SHA256
        if ($source.Hash -ne $copy.Hash) { throw "Invalid ZIP entry $file" }
    }
    $hash = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
    "$hash  $name" | Set-Content -LiteralPath "$zip.sha256" -Encoding ascii
    Write-Host "Verified $name ($hash)"
} finally {
    Pop-Location
}
