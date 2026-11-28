# Builds a MotionLaunch release into dist\:
#   MotionLaunch.exe, README.txt, THIRD-PARTY-NOTICES.txt,
#   MotionLaunch-v<version>-windows-x64.zip and SHA256SUMS.txt.
# The version comes from motion-launch\Cargo.toml. Run from anywhere:
#   .\tools\package.ps1
# Quit MotionLaunch first if it's running from dist\ (the exe is replaced).

$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')

$version = (Select-String -Path motion-launch\Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$dist = Join-Path (Get-Location) 'dist'
$zipName = "MotionLaunch-v$version-windows-x64.zip"
Write-Host "Packaging MotionLaunch $version"

$running = Get-Process MotionLaunch -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$dist\*" }
if ($running) { throw "MotionLaunch is running from dist\. Quit it from the tray first." }

# cargo prints progress on stderr: don't let PowerShell treat that as an error.
$ErrorActionPreference = 'Continue'
cargo test --release 2>&1 | ForEach-Object { "$_" } | Where-Object { $_ -match 'test result|error' }
if ($LASTEXITCODE -ne 0) { throw "Tests failed: nothing was packaged." }
cargo build --release 2>&1 | ForEach-Object { "$_" } | Where-Object { $_ -match '^error|Finished' }
if ($LASTEXITCODE -ne 0) { throw "Build failed." }
$ErrorActionPreference = 'Stop'

New-Item -ItemType Directory -Force $dist | Out-Null
# Earlier releases' zips go to dist\previous (they're on GitHub already).
$older = Get-ChildItem $dist -Filter 'MotionLaunch-v*-windows-x64.zip' | Where-Object { $_.Name -ne $zipName }
if ($older) {
    New-Item -ItemType Directory -Force (Join-Path $dist 'previous') | Out-Null
    $older | Move-Item -Destination (Join-Path $dist 'previous') -Force
}

Copy-Item target\release\MotionLaunch.exe $dist -Force
$utf8 = New-Object System.Text.UTF8Encoding $false
[IO.File]::WriteAllText((Join-Path $dist 'README.txt'), (Get-Content tools\release-readme.txt -Raw).Replace('{VERSION}', $version), $utf8)

# Third-party notices: every crate compiled into the exe (normal dependencies,
# Windows x64), with its declared licence. Our own path crates are left out.
$meta = cargo metadata --format-version 1 --filter-platform x86_64-pc-windows-msvc 2>$null | Out-String | ConvertFrom-Json
$packages = @{}; foreach ($p in $meta.packages) { $packages[$p.id] = $p }
$nodes = @{}; foreach ($n in $meta.resolve.nodes) { $nodes[$n.id] = $n }
$root = ($meta.packages | Where-Object { $_.name -eq 'motion-launch' }).id
$seen = @{}; $queue = New-Object System.Collections.Queue; $queue.Enqueue($root)
while ($queue.Count -gt 0) {
    $id = $queue.Dequeue()
    if ($seen.ContainsKey($id)) { continue }
    $seen[$id] = $true
    foreach ($d in $nodes[$id].deps) {
        if ($d.dep_kinds | Where-Object { $null -eq $_.kind }) { $queue.Enqueue($d.pkg) }
    }
}
$lines = @("MotionLaunch $version - third-party software", '',
    'MotionLaunch.exe includes the following open-source Rust crates.',
    'Each is used under the licence shown (as declared by the crate).',
    'Full licence texts: https://crates.io/crates/<name> or each crate''s repository.', '')
$crates = $seen.Keys | ForEach-Object { $packages[$_] } | Where-Object { $_.source } | Sort-Object name, version
foreach ($c in $crates) {
    $lines += "$($c.name) $($c.version)"
    $lines += "    Licence: $(if ($c.license) { $c.license } else { 'see repository' })"
    if ($c.repository) { $lines += "    $($c.repository)" }
}
[IO.File]::WriteAllLines((Join-Path $dist 'THIRD-PARTY-NOTICES.txt'), $lines, $utf8)

$zip = Join-Path $dist $zipName
if (Test-Path $zip) { Remove-Item $zip }
Compress-Archive -Path (Join-Path $dist 'MotionLaunch.exe'), (Join-Path $dist 'README.txt'), (Join-Path $dist 'THIRD-PARTY-NOTICES.txt') -DestinationPath $zip

$sums = foreach ($f in @($zipName, 'MotionLaunch.exe')) {
    "$((Get-FileHash (Join-Path $dist $f) -Algorithm SHA256).Hash)  $f"
}
[IO.File]::WriteAllLines((Join-Path $dist 'SHA256SUMS.txt'), $sums, $utf8)

Write-Host ""
Write-Host "Done: $dist"
Get-ChildItem $dist -File | Format-Table Name, Length -AutoSize
Write-Host "To publish: sign the zip for MotionHub (motion-sign release ...), tag v$version, and upload the files."
