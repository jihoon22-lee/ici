# Run from a clean checkout after cargo build --release --locked on Windows.
param(
    [string]$Binary = "target\release\ici.exe",
    [string]$Out = "dist",
    [switch]$PortableOnly
)
$ErrorActionPreference = "Stop"
if (Test-Path $Out) { throw "Use an unused output directory: $Out" }
$stage = (New-Item -ItemType Directory -Path "$Out\portable" -Force).FullName
$dest = (Resolve-Path $Out).Path
Copy-Item -LiteralPath $Binary -Destination "$stage\ici.exe"
$mcpBin = Join-Path (Split-Path $Binary) "ici-mcp.exe"
if (Test-Path -LiteralPath $mcpBin) {
    Copy-Item -LiteralPath $mcpBin -Destination "$stage\ici-mcp.exe"
}
Copy-Item README.md, PRODUCT.md, CHANGELOG.md, LICENSE -Destination $stage
Copy-Item -LiteralPath docs -Destination "$stage\docs" -Recurse
$metaObj = $meta = cargo metadata --locked --format-version 1 --filter-platform x86_64-pc-windows-msvc
if ($LASTEXITCODE) { throw "Cargo metadata failed" }
$metaJson = $metaObj | ConvertFrom-Json
$packages = $metaJson.packages
$rootPkg = $packages | Where-Object { $_.name -eq 'ici' -and !$_.source }
$version = $rootPkg.version
if ($version -notmatch '^\d+\.\d+\.\d+$') { throw 'Missing package version' }
$prefix = Join-Path $dest "ici-v$version-windows-x64"
$fileInfo = (Get-Item -LiteralPath "$stage\ici.exe").VersionInfo
if ($fileInfo.ProductVersion -ne $version -or $fileInfo.FileVersion -ne $version -or
    $fileInfo.ProductName -ne 'ici. Just point.') { throw "Unexpected Windows resource: $fileInfo" }
[xml]$appx = Get-Content -LiteralPath "$PSScriptRoot\AppxManifest.xml" -Raw
if ($appx.Package.Identity.Version -ne "$version.0") { throw 'MSIX version differs from Cargo' }
# Collect only runtime/build dependencies from the resolved dependency graph (exclude dev-only crates).
$nodeById = @{}
foreach ($node in $metaJson.resolve.nodes) { $nodeById[$node.id] = $node }
$visited = [System.Collections.Generic.HashSet[string]]::new()
$queue = [System.Collections.Generic.Queue[string]]::new()
$queue.Enqueue($rootPkg.id)
while ($queue.Count -gt 0) {
    $curId = $queue.Dequeue()
    if (!$visited.Add($curId)) { continue }
    $node = $nodeById[$curId]
    foreach ($dep in $node.deps) {
        $isNonDev = $dep.dep_kinds | Where-Object { $_.kind -ne 'dev' }
        if ($isNonDev) { $queue.Enqueue($dep.pkg) }
    }
}
$deps = $packages | Where-Object { $_.source -and $visited.Contains($_.id) } | Sort-Object name,version
$notices = "$stage\licenses"
New-Item -Type Directory -Path $notices | Out-Null
foreach ($pkg in $deps) {
    $dir = Split-Path $pkg.manifest_path
    $files = @(Get-ChildItem -LiteralPath $dir -File | Where-Object Name -Match '^(LICENSE|NOTICE|COPYING)')
    if (!$files.Count) { throw "Missing license for $($pkg.name)" }
    $sub = New-Item -Type Directory -Path "$notices\$($pkg.name)-$($pkg.version)"
    $files | Copy-Item -Destination $sub.FullName
    "$($pkg.name) $($pkg.version)  $($pkg.license)  $($pkg.repository)" | Add-Content "$notices\index.txt" -Encoding utf8
}
if (!$deps.Count) { throw "Empty dependency list" }
$rustDocs = Join-Path (rustc --print sysroot) 'share\doc\rust'
$rust = New-Item -ItemType Directory -Path "$notices\rust"
Copy-Item -LiteralPath "$rustDocs\COPYRIGHT-library.html" -Destination $rust.FullName
Copy-Item -LiteralPath "$rustDocs\licenses" -Recurse -Destination $rust.FullName
Compress-Archive -Path "$stage\*" -DestinationPath "$prefix.zip"
$unpack = Join-Path $dest "smoke install"
Expand-Archive -Path "$prefix.zip" -DestinationPath $unpack
if ((Get-FileHash "$unpack\ici.exe").Hash -ne (Get-FileHash $Binary).Hash) {throw 'Changed bytes'}
if (!$PortableOnly) {
    $sdk = Get-ChildItem -Path "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\makeappx.exe" | Sort-Object FullName -Descending | Select-Object -First 1
    if (!$sdk) { throw 'Install Windows SDK for MSIX packaging.' }
    Copy-Item -LiteralPath "$PSScriptRoot\AppxManifest.xml" -Destination $stage
    $assets = New-Item -Type Directory -Path "$stage\assets"
    $iconProc = Start-Process -FilePath "$stage\ici.exe" -ArgumentList @('--export-icons', $assets.FullName) -PassThru
    if (!$iconProc.WaitForExit(30000)) {
        $iconProc.Kill()
        throw "Timed out generating MSIX icons from brand_icon"
    }
    if ($iconProc.ExitCode) { throw "Failed to generate MSIX icons from brand_icon: $($iconProc.ExitCode)" }
    foreach ($tile in 'store.png','small.png','square.png') {
        if (!(Test-Path "$($assets.FullName)\$tile")) { throw "Missing MSIX asset $tile" }
    }
    & $sdk.FullName pack /d $stage /p "$prefix-unsigned.msix" /o
    if ($LASTEXITCODE) { throw "MakeAppx pack failed" }
    & $sdk.FullName unpack /p "$prefix-unsigned.msix" /d "$dest\unpacked" /o
    if ($LASTEXITCODE -or (Get-FileHash "$dest\unpacked\ici.exe").Hash -ne (Get-FileHash $Binary).Hash) { throw "MSIX round-trip failed" }
}
$proc = Start-Process -FilePath "$unpack\ici.exe" -ArgumentList '--self-test smoke' -WorkingDirectory $unpack -PassThru
if (!$proc.WaitForExit(90000)) {
    $proc.Kill()
    throw 'Timed out waiting for synthetic test'
}
if ($proc.ExitCode -or !(Test-Path "$unpack\smoke\complete.txt")) {
    Get-ChildItem "$unpack\smoke" -ErrorAction SilentlyContinue | Select-Object Name,Length
    Get-Content "$unpack\smoke\stage.txt" -ErrorAction SilentlyContinue
    throw "Native self-test failed: $($proc.ExitCode)"
}
foreach ($sample in 'select.png','edit.png','preview.png','split.png','difference.png','delta.png','pair.png','mark.png','table.png','enhanced.png') {
    $data = [IO.File]::ReadAllBytes("$unpack\smoke\$sample")
    if ($data.Length -lt 64 -or [BitConverter]::ToString($data,0,8) -ne '89-50-4E-47-0D-0A-1A-0A') {
        throw "Invalid PNG output $sample"
    }
}
if ((Get-Content "$unpack\smoke\version.txt" -Raw).Trim() -ne $version) { throw 'Packaged self-test version mismatch' }
if (!(Test-Path "$unpack\smoke\resources.txt")) { throw 'Missing smoke resource leak report' }
$resText = Get-Content "$unpack\smoke\resources.txt" -Raw
if ($resText -notmatch 'gdi=\d+->\d+' -or $resText -notmatch 'user=\d+->\d+') {
    throw "Unexpected smoke resources report: $resText"
}
Move-Item -LiteralPath "$unpack\smoke" -Destination "$dest\smoke"
Remove-Item -LiteralPath $unpack -Force -Recurse
Get-ChildItem -Path "$prefix*" -File | ForEach-Object {
    "$((Get-FileHash $_.FullName).Hash.ToLowerInvariant())  $($_.Name)"
} | Set-Content -Encoding ascii "$dest\SHA256SUMS"
