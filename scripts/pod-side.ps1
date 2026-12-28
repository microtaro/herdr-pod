# Optional sidebar for an existing Bots layout. Run without -Install to check only.
[CmdletBinding()]
param([switch]$Install)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$source = Join-Path $repo 'mods\pod-side'
$root = $env:HERDR_APP_HOME
if (!$root) { $root = Join-Path $env:USERPROFILE '.config\herdr-app' }
$app = $env:HERDR_APP_EXE
if (!$app) { $app = Join-Path $env:LOCALAPPDATA 'Programs\herdr-app\herdr-app.exe' }
if (!(Test-Path -LiteralPath $app)) { $app = (Get-Command herdr-app.exe -CommandType Application).Source }
$destination = Join-Path $root 'mods\pod-side'
$layout = Join-Path $root 'layouts\bots-compact.json'
$original = Join-Path $root 'layouts\bots.json'
$utf8 = [Text.UTF8Encoding]::new($false)

function Get-PodLayout([string]$text) {
    $tree = ConvertFrom-Json -InputObject $text
    $side = @($tree.children | Where-Object id -eq 'sidebar')
    $lists = @($side.children | Where-Object id -eq 'sidebar-lists')
    $group = @($lists.children | Where-Object id -eq 'herdr-lists')
    if ($side.Count -ne 1 -or $lists.Count -ne 1 -or $group.Count -ne 1) {
        throw 'This Bots layout has no compatible sidebar.'
    }
    foreach ($name in 'spaces','agents') {
        $block = @($group.children | Where-Object id -eq $name)
        if ($block.Count -ne 1 -or $block[0].content.mod -ne 'sheet-side' -or $block[0].content.props.part -ne $name) {
            throw "Unsupported Bots layout block $name"
        }
        $block[0].content.mod = 'pod-side'
    }
    $options = [IO.File]::ReadAllText("$source\layout-options.json") | ConvertFrom-Json
    # Also support a bots layout kept from an earlier Pod installation.
    $buttons = [IO.File]::ReadAllText("$repo\mods\bots\sidebar-options.json") | ConvertFrom-Json
    foreach ($entry in $buttons.PSObject.Properties) {
        if (!$tree.options.PSObject.Properties[$entry.Name]) {
            $options | Add-Member -NotePropertyName $entry.Name -NotePropertyValue $entry.Value
        }
    }
    foreach ($entry in $tree.options.PSObject.Properties) {
        $options | Add-Member -NotePropertyName $entry.Name -NotePropertyValue $entry.Value
    }
    $tree | Add-Member -NotePropertyName options -NotePropertyValue $options -Force
    $tree | Add-Member -NotePropertyName title -NotePropertyValue 'Bots Compact' -Force
    ConvertTo-Json -InputObject $tree -Depth 90 -Compress
}

if (!(Test-Path -LiteralPath $original -PathType Leaf)) { throw 'Install Bots and its bots layout first.' }
if ($Install -and ((Test-Path -LiteralPath $destination) -or (Test-Path -LiteralPath $layout))) {
    throw 'pod-side or bots-compact already exists. No changes made.'
}
$null = Get-PodLayout ([IO.File]::ReadAllText($original))
$parent = if ($Install) { $root } else { [IO.Path]::GetTempPath() }
$stage = Join-Path $parent ('.pod-side-' + [guid]::NewGuid().ToString('N'))
$mod = Join-Path $stage 'pod-side'
try {
    # Herdr resolves imports within one mod. Keep its own files local and untouched.
    [void][IO.Directory]::CreateDirectory("$mod\base")
    Get-ChildItem -LiteralPath "$root\mods\sheet-side" -Filter '*.js' -File |
        Copy-Item -Destination "$mod\base"
    foreach ($name in 'mod.json','main.js','rows.js','up.svg','down.svg') {
        Copy-Item -LiteralPath "$source\$name" -Destination $mod
    }
    Copy-Item -LiteralPath "$repo\LICENSE" -Destination $mod
    & $app check $mod | Out-Host
    if ($LASTEXITCODE) { throw 'Herdr did not accept this sidebar. No changes made.' }
    Write-Output "Sidebar destination: $destination"
    if (!$Install) { return }

    $before = & $app status | ConvertFrom-Json
    if ($LASTEXITCODE -or !$before.layout) { throw 'Open Herdr before installing this layout.' }
    if ($before.errors.Count) { throw 'Resolve the existing Herdr errors before switching layouts.' }
    foreach ($name in 'gpui-kit.d.ts','jsconfig.json') {
        if (Test-Path -LiteralPath "$mod\$name") { Remove-Item -LiteralPath "$mod\$name" }
    }
    # The native clone carries over width, divider positions and saved layout options.
    & $app do layout.clone --name bots --as bots-compact | Out-Host
    if ($LASTEXITCODE) { throw 'Could not duplicate the Bots layout.' }
    $placed = $false
    try {
        $snapshot = [IO.File]::ReadAllText($layout)
        $compact = Get-PodLayout $snapshot
        [IO.File]::WriteAllText("$stage\layout.json", $compact, $utf8)
        [IO.Directory]::Move($mod, $destination)
        $placed = $true
        if ([IO.File]::ReadAllText($layout) -cne $snapshot) { throw 'The new layout was edited during installation.' }
        [IO.File]::Replace("$stage\layout.json", $layout, "$stage\initial.json")
        Start-Sleep -Milliseconds 1200
        $after = & $app status | ConvertFrom-Json
        if ($LASTEXITCODE -or $after.layout -ne 'bots-compact' -or $after.errors.Count) {
            throw "Check the sidebar in Herdr. $($after.errors | ConvertTo-Json -Compress)"
        }
    } catch {
        & $app do layout.switch --name $before.layout | Out-Host
        # Never discard an edit made in the window while this script was running.
        if ((Test-Path -LiteralPath $layout) -and ([IO.File]::ReadAllText($layout) -cin @($snapshot, $compact))) {
            [IO.File]::Move($layout, "$stage\failed.json")
            if ($placed) { [IO.Directory]::Move($destination, $mod) }
        }
        throw
    }
    Write-Output 'Bots Compact is active. To go back, select bots under Settings > Look.'
} finally {
    if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
}
