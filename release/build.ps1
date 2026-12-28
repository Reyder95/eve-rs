# Builds the programs and makes the two zips that players pick from, in target\zips.
#
#   powershell -ExecutionPolicy Bypass -File release\build.ps1

$ErrorActionPreference = "Stop"

$repo = Split-Path $PSScriptRoot
Set-Location $repo

# Error messages in the programs name source files, by their full path on this computer. These
# leave the user folder out of them, for Rust and then for C. The Rust flags replace the ones in
# .cargo\config.toml, so crt-static is here again
$rustFlags = @(
    "-Ctarget-feature=+crt-static"
    "--remap-path-prefix=$env:USERPROFILE=home"
)

$env:CARGO_ENCODED_RUSTFLAGS = $rustFlags -join [char]0x1f
$env:CPPFLAGS = "/d1trimfile:$env:USERPROFILE\"

cargo build --release --locked -p server -p start -p patcher

$built = $LASTEXITCODE
$env:CARGO_ENCODED_RUSTFLAGS = $null
$env:CPPFLAGS = $null

if ($built -ne 0) {
    throw "The build failed, so no zip was made"
}

foreach ($program in "server", "start", "patcher") {
    $bytes = [IO.File]::ReadAllBytes("$repo\target\release\$program.exe")
    $text = [Text.Encoding]::GetEncoding(28591).GetString($bytes)

    if ($text.IndexOf($env:USERPROFILE, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
        throw "$program.exe has this computer's user folder in it, so no zip was made"
    }
}

& "$PSScriptRoot\licenses.ps1"

$versionLine = Select-String -Path "crates\server\Cargo.toml" -Pattern '^version = "(.+)"'
$version = $versionLine.Matches[0].Groups[1].Value

$zips = "$repo\target\zips"

function New-Zip($name, $files) {
    $folder = "$zips\$name"
    $zip = "$zips\$name.zip"

    # Left over from last time
    foreach ($old in $folder, $zip) {
        if (Test-Path $old) {
            Remove-Item -Recurse -Force $old
        }
    }

    New-Item -ItemType Directory -Force $folder | Out-Null

    foreach ($file in $files) {
        Copy-Item $file $folder -Recurse
    }

    # Notepad opens it on a double click with this name
    Rename-Item "$folder\LICENSE" "LICENSE.txt"

    # Only the Docker zip has one
    $compose = "$folder\compose.yaml"

    if (Test-Path $compose) {
        $text = [IO.File]::ReadAllText($compose)
        [IO.File]::WriteAllText($compose, $text.Replace("eve-rs:VERSION", "eve-rs:$version"))
    }

    Compress-Archive -Path $folder -DestinationPath $zip
    Remove-Item -Recurse -Force $folder

    $hash = (Get-FileHash $zip -Algorithm SHA256).Hash

    Write-Host ""
    Write-Host "Made $zip"
    Write-Host "SHA-256: $hash"
}

# Every file is named here, so settings, certificates and recordings can't end up in a zip
$both = @(
    "target\release\start.exe"
    "target\release\patcher.exe"
    "release\both\Patch.bat"
    "release\both\Start.bat"
    "LICENSE"
    "licenses"
)

$native = @(
    "target\release\server.exe"
    "release\native\Server.bat"
    "release\native\README.txt"
)

$docker = @(
    "release\docker\compose.yaml"
    "release\docker\Server.bat"
    "release\docker\Stop.bat"
    "release\docker\README.txt"
)

New-Zip "eve-rs-native-$version" ($both + $native)
New-Zip "eve-rs-docker-$version" ($both + $docker)

Write-Host ""
Write-Host "The Docker zip needs its image, which is built with:"
Write-Host "  docker build -t ghcr.io/reyder95/eve-rs:$version ."
