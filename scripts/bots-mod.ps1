# Windows PowerShell 5.1 or PowerShell 7, from a Windows checkout.
[CmdletBinding()]
param([switch]$Install, [string]$Binary)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$base = $env:HERDR_APP_HOME
if (!$base) { $base = Join-Path $env:USERPROFILE '.config\herdr-app' }
$app = $env:HERDR_APP_EXE
if (!$app) { $app = (Get-Command herdr-app.exe -CommandType Application).Source }
$dest = Join-Path $base 'mods\bots'
if ($Install -and (Test-Path -LiteralPath $dest)) {
    throw "Bots already exists. Leaving it untouched: $dest"
}
if ($Install -and (Test-Path -LiteralPath "$base\settings.json")) {
    $settings = Get-Content -LiteralPath "$base\settings.json" -Encoding UTF8 -Raw | ConvertFrom-Json
    if ($settings.wsl -or $settings.core -like '/*') {
        throw 'Switch This computer to Windows and restart Herdr first. Existing settings were not changed.'
    }
}
foreach ($tool in 'hc.exe','git.exe') {
    Get-Command $tool -CommandType Application | Select-Object -ExpandProperty Source
}
if (!$Binary) {
    Push-Location $repo
    try {
        & cargo.exe build --release --locked --bin herdr-bots
        if ($LASTEXITCODE) { throw 'Cargo build failed' }
        $target = $env:CARGO_TARGET_DIR
        if (!$target) { $target = 'target' }
        $Binary = (Resolve-Path -LiteralPath "$target\release\herdr-bots.exe").Path
    } finally { Pop-Location }
}
$stageRoot = if ($Install) { $base } else { [IO.Path]::GetTempPath() }
$stage = Join-Path $stageRoot ('.bots-stage-' + [guid]::NewGuid().ToString('N'))
$mod = Join-Path $stage 'bots'
$utf8 = [Text.UTF8Encoding]::new($false)
try {
    [void][IO.Directory]::CreateDirectory($mod)
    Get-ChildItem -LiteralPath "$repo\mods\bots" -Filter '*.js' -File | Copy-Item -Destination $mod
    foreach ($entry in 'faces','outfits','icons','mod.json','ORCA-LICENSE') {
        Copy-Item -LiteralPath "$repo\mods\bots\$entry" -Destination $mod -Recurse
    }
    Copy-Item -LiteralPath "$repo\LICENSE" -Destination $mod
    Copy-Item -LiteralPath "$repo\bots\templates" -Destination $mod -Recurse
    # Source fallback for a different target CPU or OS. Exclude local configuration.
    foreach ($file in (Get-Content -LiteralPath "$repo\bots\runtime-files.txt")) {
        if ($file -notmatch '^(Cargo\.(toml|lock)|bots/(src/[a-zA-Z0-9_./-]+|v[0-9]+\.sql|schema\.sql|cleanup\.sql|folder-map\.csv|runtime-files\.txt)|mods/bots/(catalog\.js|sidebar-options\.json))$' -or $file.Contains('..')) { continue }
        $path = Join-Path "$mod\source" $file
        [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($path))
        Copy-Item -LiteralPath (Join-Path $repo $file) -Destination $path
    }
    Copy-Item -LiteralPath $Binary -Destination "$mod\herdr-bots.exe"
    $config = @'
import { appHome } from "herdr";
export const cli = appHome() + "\\mods\\bots\\herdr-bots.exe";
export const prefix = [];
'@
    [IO.File]::WriteAllText("$mod\config.js", $config, $utf8)
    & $app check $mod | Out-Host
    if ($LASTEXITCODE) { throw 'herdr-app check failed' }
    Write-Output "Windows Bots destination: $dest"
    if (!$Install) { return }
    foreach ($name in 'gpui-kit.d.ts','jsconfig.json') {
        if (Test-Path -LiteralPath "$mod\$name") { Remove-Item -LiteralPath "$mod\$name" }
    }
    [void][IO.Directory]::CreateDirectory("$base\mods")
    [IO.Directory]::Move($mod, $dest)
    $layout = "$base\layouts\bots.json"
    if ((Test-Path -LiteralPath "$base\layouts\main.json") -and !(Test-Path -LiteralPath $layout)) {
        $old = $OutputEncoding
        $console = [Console]::OutputEncoding
        try {
            $OutputEncoding = [Console]::OutputEncoding = $utf8
            $json = Get-Content -LiteralPath "$base\layouts\main.json" -Encoding UTF8 -Raw |
                & "$dest\herdr-bots.exe" layout
            if (!$LASTEXITCODE) {
                [IO.File]::WriteAllText("$stage\bots.json", $json, $utf8)
                [IO.File]::Move("$stage\bots.json", $layout)
            } else {
                Write-Warning 'Layout not supported. Open Bots in a tab.'
            }
        } finally {
            $OutputEncoding = $old
            [Console]::OutputEncoding = $console
        }
    }
} finally {
    if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
}
