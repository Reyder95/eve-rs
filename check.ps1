# Checks formatting, file lengths, lints and tests.
#
#   powershell -ExecutionPolicy Bypass -File check.ps1

$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot

$splitAbove = 500
$mostLines = 1000
$failed = @()
$long = @()

# Tests don't count. They're at the end of the file, which clippy checks
function Measure-Code($file) {
    $text = [string](Get-Content $file -Raw)
    $code = ($text -split "(?m)^#\[cfg\(test\)\]\r?\n(?:pub )?mod tests \{")[0]
    ($code.TrimEnd() -split "\n").Count
}

Write-Host "Checking formatting..."
cargo fmt --check

if ($LASTEXITCODE -ne 0) {
    $failed += "Formatting. Run cargo fmt"
}

Write-Host "Checking file lengths..."
$allowed = @(Get-Content long-files.txt | Where-Object { $_ -and -not $_.StartsWith("#") })
$files = @(git ls-files --cached --others --exclude-standard "*.rs" "*.js" "*.css")

if ($LASTEXITCODE -ne 0) {
    $failed += "File lengths. Couldn't list the files"
}

foreach ($file in $files) {
    if (-not (Test-Path $file)) {
        continue
    }

    $lines = Measure-Code $file

    if ($lines -gt $mostLines -and $allowed -notcontains $file) {
        $failed += "$file has $lines lines without its tests, the limit is $mostLines"
    } elseif ($lines -gt $splitAbove) {
        $long += "$file has $lines lines without its tests"
    }
}

foreach ($file in $allowed) {
    if (-not (Test-Path $file)) {
        $failed += "$file doesn't exist. Remove it from long-files.txt"
        continue
    }

    if ((Measure-Code $file) -le $mostLines) {
        $failed += "$file is under the limit now. Remove it from long-files.txt"
    }
}

Write-Host "Checking lints and running tests..."

$lints = Start-Job -ArgumentList $PSScriptRoot -ScriptBlock {
    param($repo)

    Set-Location $repo
    $output = cmd /c "cargo clippy --workspace --all-targets --keep-going --quiet -- -D warnings 2>&1"
    [pscustomobject]@{ Output = $output; ExitCode = $LASTEXITCODE }
}

cargo test --workspace --quiet

if ($LASTEXITCODE -ne 0) {
    $failed += "Tests"
}

$lintResult = Receive-Job $lints -Wait -AutoRemoveJob

if ($lintResult.ExitCode -ne 0) {
    $lintResult.Output | Write-Host
    $failed += "Lints"
}

Write-Host ""

if ($long.Count -gt 0) {
    Write-Host "Over $splitAbove lines, to split where possible:"

    foreach ($file in $long) {
        Write-Host "  $file"
    }

    Write-Host ""
}

if ($failed.Count -eq 0) {
    Write-Host "All checks passed."
    exit 0
}

Write-Host "Failed:"

foreach ($failure in $failed) {
    Write-Host "  $failure"
}

exit 1
