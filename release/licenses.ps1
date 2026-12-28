# Collects the licenses of everything built into the programs, in the licenses folder. Most of them
# have to be passed on with the programs. build.ps1 runs this.

$ErrorActionPreference = "Stop"

$repo = Split-Path $PSScriptRoot
Set-Location $repo

$out = "$repo\licenses"
New-Item -ItemType Directory -Force $out | Out-Null

# Downloads the Linux libraries too, since the Docker image has those
cargo fetch --locked

if ($LASTEXITCODE -ne 0) {
    throw "Couldn't download the libraries"
}

$cargoHome = $env:CARGO_HOME

if (-not $cargoHome) {
    $cargoHome = "$env:USERPROFILE\.cargo"
}

# Every library the programs use, on Windows and in the image
$lines = @()

foreach ($target in "x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu") {
    $lines += cargo tree --locked --edges normal --target $target -p server -p start -p patcher --prefix none --no-dedupe --format "{p}|{l}"

    if ($LASTEXITCODE -ne 0) {
        throw "Couldn't list the libraries for $target"
    }
}

$list = @()

# Many libraries have the same license text, so each text is only written once. A plain @{} would
# treat upper and lower case as the same
$texts = New-Object System.Collections.Specialized.OrderedDictionary

foreach ($line in ($lines | Sort-Object -Unique)) {
    # Our own crates have their folder after the version
    if ($line -eq "" -or $line -match " \([A-Za-z]:") {
        continue
    }

    $library, $license = $line.Split("|")
    $name, $version = $library.Split(" ")[0, 1]
    $version = $version.TrimStart("v")

    $folder = Get-Item "$cargoHome\registry\src\*\$name-$version" | Select-Object -First 1

    if (-not $folder) {
        throw "Couldn't find the source of $name $version"
    }

    $files = Get-ChildItem $folder.FullName -Recurse -File | Where-Object {
        $_.Name -match "^(licen[sc]e|unlicense|copying|copyright|notice)" -and
        $_.Extension -in "", ".md", ".txt"
    }

    if (-not $files) {
        throw "$name $version has no license file. Add its license by hand"
    }

    $list += "$name $version ($license)"

    foreach ($file in $files) {
        $text = [IO.File]::ReadAllText($file.FullName).Replace("`r`n", "`n").Trim()

        if (-not $texts.Contains($text)) {
            $texts.Add($text, @())
        }

        if ($texts[[object]$text] -notcontains "$name $version") {
            $texts[[object]$text] += "$name $version"
        }
    }
}

$rule = "=" * 80
$parts = @("The libraries built into eve-rs, with their licenses.", ($list -join "`n"))

foreach ($text in $texts.Keys) {
    $parts += "$rule`n$($texts[[object]$text] -join ', ')`n$rule`n`n$text"
}

$all = ($parts -join "`n`n") + "`n"
[IO.File]::WriteAllText("$out\libraries.txt", $all.Replace("`n", "`r`n"))

# Rust's own library is in every program too, and comes with its notices ready
$rust = rustc --print sysroot
Copy-Item "$rust\share\doc\rust\COPYRIGHT-library.html" "$out\rust-standard-library.html"

Write-Host "Collected the licenses of $($list.Count) libraries in $out"
