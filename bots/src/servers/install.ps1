$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
if ($env:POD_STAGE -cnotmatch '^[a-f0-9]{32}$' -or $env:POD_SHA -cnotmatch '^[a-f0-9]{64}$' -or
    $env:POD_VERSION -notmatch '^[0-9.]+$' -or ![IO.Path]::IsPathRooted($env:USERPROFILE)) { throw 'Invalid stage' }
$root = Join-Path $env:USERPROFILE '.herdr-pod'
$stage = Join-Path $root ".stage-$env:POD_STAGE"
$slot = Join-Path $stage 'slot'
$dest = Join-Path $root "$env:POD_VERSION-$($env:POD_SHA.Substring(0,16))"
$tar = Join-Path $stage 'data.tar'
foreach ($path in @($root,$stage,$dest)) {
    if ((Test-Path -LiteralPath $path) -and ((Get-Item -Force -LiteralPath $path).Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw 'Unexpected link' }
}
function FileHash($path) {
    (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant()
}
function VerifyPod($dir) {
    if ([IO.File]::ReadAllText("$dir\receipt").Trim() -cne $env:POD_SHA) { throw 'Invalid receipt' }
    foreach ($line in [IO.File]::ReadAllLines("$dir\runtime.sha256")) {
        if ($line -cnotmatch '^([0-9a-f]{64})  (.+)$') { throw 'Invalid checksum list' }
        $expected = $Matches[1]
        if ((FileHash (Join-Path $dir $Matches[2])) -cne $expected) { throw 'Runtime file changed' }
    }
    $version = & "$dir\herdr-bots.exe" --version
    if ($LASTEXITCODE -ne 0 -or $version -cne "Herdr Pod $env:POD_VERSION") { throw 'Unexpected version' }
}
switch ($env:POD_STEP) {
    'start' {
        if (Test-Path -LiteralPath $dest) {
            VerifyPod $dest
            "reuse $dest\herdr-bots.exe"
        } else {
            [void][IO.Directory]::CreateDirectory($root)
            $null = New-Item -ItemType Directory -Path $stage
            [IO.File]::Open($tar,'CreateNew','Write').Dispose()
            'ready'
        }
    }
    'chunk' {
        if (!(Test-Path -LiteralPath $tar -PathType Leaf) -or ((Get-Item -LiteralPath $tar).Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw 'Invalid stage file' }
        $out = [IO.File]::Open($tar,'Append','Write')
        try { [Console]::OpenStandardInput().CopyTo($out) } finally { $out.Dispose() }
    }
    'finish' {
        if ((FileHash $tar) -cne $env:POD_SHA) { throw 'Transfer checksum failed' }
        $null = New-Item -ItemType Directory -Path $slot
        & tar.exe -xf $tar -C $slot
        if ($LASTEXITCODE -ne 0) { throw 'Extraction failed' }
        if ($env:POD_BUILD -eq '1') {
            Push-Location -LiteralPath "$slot\source"
            try {
                & cargo.exe build --locked --release --bin herdr-bots -j 1 --target-dir "$stage\build" | Out-Null
                if ($LASTEXITCODE -ne 0) { throw 'Build failed' }
            } finally { Pop-Location }
            Copy-Item -LiteralPath "$stage\build\release\herdr-bots.exe" -Destination $slot
            [IO.Directory]::Delete("$slot\source", $true)
        }
        [IO.File]::AppendAllText("$slot\runtime.sha256","$(FileHash "$slot\herdr-bots.exe")  herdr-bots.exe`n")
        [IO.File]::WriteAllText("$slot\receipt",$env:POD_SHA)
        VerifyPod $slot
        [IO.Directory]::Move($slot,$dest)
        [IO.Directory]::Delete($stage,$true)
        "$dest\herdr-bots.exe"
    }
    'cancel' { if ([IO.Directory]::Exists($stage)) { [IO.Directory]::Delete($stage,$true) } }
    default { throw 'Invalid installation step' }
}
