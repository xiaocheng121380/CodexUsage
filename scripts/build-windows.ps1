[CmdletBinding()]
param([switch]$Package)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
Push-Location (Split-Path $PSScriptRoot -Parent)
try {
    function Invoke-CheckedCargo {
        & cargo @args
        if ($LASTEXITCODE -ne 0) { throw "cargo failed ($LASTEXITCODE)" }
    }

    $sdk = Join-Path $PWD 'third_party\webview2'
    foreach ($line in Get-Content -LiteralPath (Join-Path $sdk 'SHA256SUMS')) {
        $hash, $file = $line -split '  ', 2
        if ((Get-FileHash -LiteralPath (Join-Path $sdk $file)).Hash -ne $hash) {
            throw "WebView2 SDK checksum mismatch for $file"
        }
    }
    Invoke-CheckedCargo fmt --check
    Invoke-CheckedCargo clippy --locked --all-targets '--' -D warnings
    Invoke-CheckedCargo test --locked
    # Keep local source paths out of release diagnostics embedded by Rust.
    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME '.cargo' }
    $remap = "target.x86_64-pc-windows-msvc.rustflags=['--remap-path-prefix=$cargoHome=/cargo','--remap-path-prefix=$($PWD.Path)=/source']"
    Invoke-CheckedCargo build --locked --release --config $remap
    $meta = Invoke-CheckedCargo metadata --locked --format-version 1 --filter-platform x86_64-pc-windows-msvc | ConvertFrom-Json
    $exe = Join-Path $meta.target_directory 'release\CodexUsage.exe'
    $version = ($meta.packages | Where-Object id -eq $meta.resolve.root).version

    $dumpbin = Get-Command dumpbin.exe -ErrorAction SilentlyContinue
    if ($dumpbin) {
        $tool = $dumpbin.Source
    } else {
        $vswhere = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Microsoft Visual Studio\Installer\vswhere.exe'
        $tool = & $vswhere -latest -products '*' -find 'VC\Tools\MSVC\**\bin\Hostx64\x64\dumpbin.exe' | Select-Object -First 1
    }
    if (!$tool) { throw 'Run from a VS x64 tools prompt with dumpbin.exe.' }
    $headers = & $tool /dependents $exe
    if ($LASTEXITCODE -ne 0) { throw 'dumpbin failed' }
    $libraries = @($headers | Where-Object { $_ -match '^\s+\S+\.dll\s*$' } | ForEach-Object { $_.Trim() })
    if (!$libraries.Count) { throw 'No DLL dependencies found by dumpbin.' }
    $libraries | Write-Output
    foreach ($dll in $libraries) {
        if ($dll -notmatch '^(api-ms-win-.*|user32|ole32|oleaut32|shell32|advapi32|bcryptprimitives|kernel32|ntdll|userenv|gdi32|version|shlwapi|oleacc|ws2_32|bcrypt)\.dll$') {
            throw "Unexpected runtime dependency $dll"
        }
    }
    $stopwatch = [System.Diagnostics.Stopwatch]::StartNew()
    $smoke = Start-Process -FilePath $exe -ArgumentList '--smoke-test' -WindowStyle Hidden -PassThru -Wait
    if ($smoke.ExitCode -ne 0) { throw "WebView2 smoke test failed ($($smoke.ExitCode))" }
    Write-Output "WebView2 smoke passed in $($stopwatch.ElapsedMilliseconds) ms."
    Get-FileHash -LiteralPath $exe | Format-List
    if (!$Package) { return }

    $name = "CodexUsage-$version-windows-x64"
    $stage = Join-Path $PWD "dist\$name"
    New-Item -Path $stage -ItemType Directory -Force | Out-Null
    Copy-Item -LiteralPath $exe, 'LICENSE' -Destination $stage -Force
    Copy-Item -LiteralPath 'docs/usage.md' -Destination (Join-Path $stage 'README.md') -Force
    Copy-Item -LiteralPath (Join-Path $sdk 'LICENSE.txt') -Destination (Join-Path $stage 'WebView2-LICENSE.txt') -Force
    Copy-Item -LiteralPath (Join-Path $sdk 'NOTICE.txt') -Destination (Join-Path $stage 'WebView2-NOTICE.txt') -Force

    $notices = [System.Text.StringBuilder]::new()
    foreach ($pkg in ($meta.packages | Where-Object source | Sort-Object name,version)) {
        $null = $notices.AppendLine("=== $($pkg.name) $($pkg.version) ($($pkg.license)) ===")
        $files = @(Get-ChildItem -LiteralPath (Split-Path $pkg.manifest_path) -File |
            Where-Object Name -Match '^(LICENSE($|\.txt$|-MIT$|-UNICODE$)|COPYING|NOTICE)')
        if (!$files.Count) { throw "Review third-party license for $($pkg.name) before packaging" }
        foreach ($file in $files) {
            $null = $notices.AppendLine([System.IO.File]::ReadAllText($file.FullName))
        }
    }
    [System.IO.File]::WriteAllText((Join-Path $stage 'Rust-NOTICES.txt'), $notices.ToString())
    $entries = @('CodexUsage.exe','README.md','LICENSE','WebView2-LICENSE.txt','WebView2-NOTICE.txt','Rust-NOTICES.txt') |
        ForEach-Object { Join-Path $stage $_ }
    $archive = "$stage.zip"
    Compress-Archive -LiteralPath $entries -DestinationPath $archive -Force
    $sum = (Get-FileHash -LiteralPath $archive).Hash
    "$sum  $name.zip" | Set-Content -LiteralPath "$archive.sha256" -Encoding ASCII
    Write-Output "$archive  SHA256 $sum"
} finally {
    Pop-Location
}
