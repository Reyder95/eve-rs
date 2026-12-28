# Builds the programs and makes the zip that players download, in target\zips.
#
#   powershell -ExecutionPolicy Bypass -File release\build.ps1

$ErrorActionPreference = "Stop"

$repo = Split-Path $PSScriptRoot
Set-Location $repo

cargo build --release --locked -p server -p start -p patcher

if ($LASTEXITCODE -ne 0) {
    throw "The build failed, so no zip was made"
}

$versionLine = Select-String -Path "crates\server\Cargo.toml" -Pattern '^version = "(.+)"'
$version = $versionLine.Matches[0].Groups[1].Value

$name = "eve-rs-native-$version"
$zips = "$repo\target\zips"
$folder = "$zips\$name"
$zip = "$zips\$name.zip"

# Left over from last time
foreach ($old in $folder, $zip) {
    if (Test-Path $old) {
        Remove-Item -Recurse -Force $old
    }
}

New-Item -ItemType Directory -Force $folder | Out-Null

# Every file is named here, so settings, certificates and recordings can't end up in a zip
$files = @(
    "target\release\server.exe"
    "target\release\start.exe"
    "target\release\patcher.exe"
    "release\both\Patch.bat"
    "release\both\Start.bat"
    "release\native\Server.bat"
    "release\native\README.txt"
    "LICENSE"
)

foreach ($file in $files) {
    Copy-Item $file $folder
}

# Notepad opens it on a double click with this name
Rename-Item "$folder\LICENSE" "LICENSE.txt"

Compress-Archive -Path $folder -DestinationPath $zip
Remove-Item -Recurse -Force $folder

$hash = (Get-FileHash $zip -Algorithm SHA256).Hash

Write-Host ""
Write-Host "Made $zip"
Write-Host "SHA-256: $hash"
