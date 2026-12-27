# Embedded zh-CN catalog experiment

The CMake option `WINUXCMD_EXPERIMENT_EMBED_ZH` defaults to OFF. The control
build keeps the external WPM lookup. The opt-in build stores a single copy of
the pinned JSON and its provenance in Windows resources. With
`WINUX_LANG=zh-CN`, C++ and Rust share the same immutable message table.
English fallback remains available with `WINUX_LANG=off`. Other locales keep
the existing lookup behavior. Only an opt-in `BUILD_MODE=DEV` build accepts
`WINUX_I18N_DEV_FILE` for explicit per-key overrides. Start a fresh process
after changing the file.

## Reproduce on Windows x64

From the repository root in PowerShell, use the project's MSVC, Ninja,
CMake and Rust prerequisites plus Python 3.12. Use a new sibling directory
for the translation checkout. Keep the original Git bytes because CMake
checks VERSION 0.6.87 and the SHA-256 of the JSON before staging it. A
missing or mismatched input stops configuration. To change the snapshot,
review the upstream commit, version and digest together in
`cmake/ExperimentalCatalog.cmake`.

```powershell
$ErrorActionPreference = 'Stop'
git clone --no-checkout -c core.autocrlf=false https://github.com/unixwin/winuxcmd-i18n.git ../catalog-input
if ($LASTEXITCODE) { throw 'Checkout failed' }
git -C ../catalog-input checkout --detach 0de3fb614d7cfe4047e13f2054ac460d6503a43c
if ($LASTEXITCODE) { throw 'Snapshot unavailable' }
$root = (Resolve-Path ../catalog-input).Path
$env:PYTHONUTF8 = '1'
$env:PYTHONIOENCODING = 'utf-8'
$env:RUSTUP_TOOLCHAIN = '1.99.1'
$missing = Join-Path $env:TEMP ([guid]::NewGuid().ToString())
$log = & cmake "-DWINUXCMD_CATALOG_ROOT=$missing" -P cmake/ExperimentalCatalog.cmake 2>&1
if ($LASTEXITCODE -ne 1 -or ($log -join ' ') -notmatch 'Missing zh-CN snapshot') { throw 'Expected missing input failure' }
foreach ($name in 'embedded','control','dev') {
    $dir = "build-catalog-$name"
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
    Get-FileHash "$dir/usr/bin/winuxcmd.exe" | Format-List
    Write-Host "$name bytes=$((Get-Item "$dir/usr/bin/winuxcmd.exe").Length)"
}
python -u tests/embedded_catalog/verify.py build-catalog-control/usr/bin/winuxcmd.exe build-catalog-embedded/usr/bin/winuxcmd.exe build-catalog-dev/usr/bin/winuxcmd.exe
if ($LASTEXITCODE) { throw 'CLI checks failed' }
```

Each test starts with only the executable under a temporary root. The
checks cover help, the Rust field diagnostic, ordinary output bytes,
language selection and explicit overrides. The size comparison uses the
two RELEASE executables. The optional single-file ZIP measurement does
not represent the distribution bundle.
