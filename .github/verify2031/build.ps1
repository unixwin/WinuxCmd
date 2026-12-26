param([Parameter(Mandatory)][string]$Snapshot)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path $Snapshot).Path
$sha = git -C $root rev-parse HEAD
if ($LASTEXITCODE -ne 0 -or $sha -ne '0de3fb614d7cfe4047e13f2054ac460d6503a43c') { throw 'Wrong snapshot HEAD' }
# Use Git blob bytes to avoid the runner's checkout CRLF conversion.
python -c "import pathlib,subprocess; p=pathlib.Path('snapshot2031'); f='catalogs/zh-CN/catalog.json'; (p/f).write_bytes(subprocess.check_output(['git','-C',str(p),'show','HEAD:'+f]))"
if ($LASTEXITCODE) { exit $LASTEXITCODE }
Write-Host "catalog=$sha VERSION=$(Get-Content $root/VERSION)"
$missing = Join-Path $env:RUNNER_TEMP 'missing-2031'
$log = & cmake "-DWINUXCMD_CATALOG_ROOT=$missing" -P cmake/ExperimentalCatalog.cmake 2>&1
$code = $LASTEXITCODE
Write-Host "missing snapshot exit=$code $log"
if ($code -ne 1 -or ($log -join ' ') -notmatch 'Missing zh-CN snapshot') { throw 'Wrong missing snapshot result' }
foreach ($name in 'embedded','control','dev') {
    $dir = "verify2031-$name"
    New-Item -ItemType Directory -Force "$dir/usr/bin" | Out-Null
    $mode = if ($name -eq 'dev') { 'DEV' } else { 'RELEASE' }
    $flag = if ($name -eq 'control') { 'OFF' } else { 'ON' }
    $opts = @("-DBUILD_MODE=$mode","-DWINUXCMD_EXPERIMENT_EMBED_ZH=$flag",
        '-DWINUXCMD_PACKAGE_ARCH=x64','-DWINUXCMD_ENABLE_RUST2=ON','-DUSE_STATIC_CRT=ON',
        '-DENABLE_TESTS=OFF','-DCMAKE_CXX_STANDARD=23','-DCMAKE_CXX_STANDARD_REQUIRED=ON',
        '-DCMAKE_EXPERIMENTAL_CXX_MODULE_STD=ON','-DCMAKE_CXX_MODULE_STD=ON','-DCMAKE_CXX_FLAGS=/std:c++latest /EHsc')
    if ($flag -eq 'ON') { $opts += "-DWINUXCMD_CATALOG_ROOT=$root" }
    ./scripts/build-with-vs.ps1 -BuildDir $dir -ConfigureOnly -Configuration Release -Arch x64 -CMakeExtraArgs $opts
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
    $targets = ninja -C $dir -t targets all | Where-Object { $_ -match 'std\.compat\.ixx\.obj:' } | ForEach-Object { ($_ -split ': ')[0] }
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
    foreach ($obj in $targets) {
        ./scripts/build-with-vs.ps1 -BuildDir $dir -SkipConfigure -Target $obj
        if ($LASTEXITCODE) { exit $LASTEXITCODE }
    }
    ./scripts/build-with-vs.ps1 -BuildDir $dir -SkipConfigure -Target winuxcmd
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
    if ($flag -eq 'ON') {
        python -u "tests/embedded_catalog/cut.py" "$dir/usr/bin/winuxcmd.exe" "$root/catalogs/zh-CN/catalog.json" $name
        if ($LASTEXITCODE) { exit $LASTEXITCODE }
    }
    python -u "$PSScriptRoot/logger.py" "$dir/usr/bin/winuxcmd.exe" "$root/catalogs/zh-CN/catalog.json" $name
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
    Get-FileHash "$dir/usr/bin/winuxcmd.exe" | Format-List
    Write-Host "$name bytes=$((Get-Item "$dir/usr/bin/winuxcmd.exe").Length)"
}
