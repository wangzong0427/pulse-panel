#Requires -Version 7.0
param([Parameter(Mandatory)][string]$Tag)
$ErrorActionPreference = 'Stop'
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    $target = 'x86_64-pc-windows-msvc'
    $targetDir = Join-Path $PWD 'target'
    cargo test --locked --target $target --target-dir $targetDir
    if ($LASTEXITCODE -ne 0) { throw 'Tests failed' }
    $messages = cargo build --locked --release --target $target --target-dir $targetDir --message-format=json-render-diagnostics
    if ($LASTEXITCODE -ne 0) { throw 'Build failed' }

    # Use the exact OUT_DIR embedded by include_bytes!, even on a cached build.
    $sensors = @($messages | ConvertFrom-Json | Where-Object reason -eq 'build-script-executed' |
        ForEach-Object { Join-Path $_.out_dir 'PulsePanel.Sensor.exe' } |
        Where-Object { Test-Path -LiteralPath $_ -PathType Leaf })
    if ($sensors.Count -ne 1) { throw 'Expected one matching sensor build output' }

    $bin = Join-Path $targetDir "$target/release"
    $stage = Join-Path $targetDir "package-$([guid]::NewGuid().ToString('N'))"
    $null = New-Item -Type Directory -Path $stage
    $null = New-Item -Type Directory -Path dist -Force
    Copy-Item -LiteralPath "$bin/pulse-panel.exe" -Destination "$stage/PulsePanel.exe"
    Copy-Item -LiteralPath $sensors[0] -Destination $stage
    Copy-Item -LiteralPath README.md -Destination $stage
    Copy-Item -LiteralPath THIRD-PARTY.txt -Destination $stage

    $safeTag = ($Tag -replace '[^a-zA-Z0-9._-]', '-')
    $safeTag = $safeTag.Substring(0, [Math]::Min(80, $safeTag.Length))
    $name = "PulsePanel-$safeTag-windows-x64.zip"
    $zip = Join-Path $PWD "dist/$name"
    $files = @('PulsePanel.exe', 'PulsePanel.Sensor.exe', 'README.md', 'THIRD-PARTY.txt')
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
