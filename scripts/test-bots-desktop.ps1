# Run in a separate PowerShell process. All commands, including providers, run on Windows.
[CmdletBinding()]
param([string]$Runner, [string[]]$Cases, [int]$Threads = 4)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location -LiteralPath $repo
$utf8 = [Text.UTF8Encoding]::new($false)
$OutputEncoding = [Console]::OutputEncoding = $utf8
$app = $env:HERDR_APP_EXE
if (!$app) { $app = (Get-Command herdr-app.exe -CommandType Application).Source }
if (!$Runner) {
    $build = & cargo.exe test --locked --offline --release --test cli --no-run --message-format=json
    if ($LASTEXITCODE) { throw 'Cannot build test runner' }
    $Runner = $build | ForEach-Object { $_ | ConvertFrom-Json } |
        Where-Object { $_.target.name -eq 'cli' -and $_.executable } | Select-Object -ExpandProperty executable -First 1
}
$Runner = (Resolve-Path -LiteralPath $Runner).Path
$binary = Join-Path (Split-Path -Parent (Split-Path -Parent $Runner)) 'herdr-bots.exe'
$uid = [Guid]::NewGuid().ToString('N').Substring(0,12)
$root = Join-Path ([IO.Path]::GetTempPath()) "bots-ui-$uid"
# The Windows socket address has room for 107 path bytes and the terminator.
if ($utf8.GetByteCount("$root\app\herdr-app.sock") -gt 107) {
    $root = Join-Path ([IO.Path]::GetTempPath()) "b-$uid"
}
Write-Output "Windows test directory $root"
$inbox = "$root\inbox"
$env:HERDR_APP_HOME = "$root\app"
$env:HERDR_BOTS_HOME = "$root\data"
$env:HC_SESSION = "bots-ui-$uid"
$env:HERDR_APP_NO_UPDATE = '1'
$env:TMP = $env:TEMP = $root
foreach ($key in 'HC_SOCKET','HC_TERMINAL_ID','HC_TERMINAL_SOCKET','HERDR_BOTS_BIN','HERDR_BOTS_TEST_DESKTOP','OPENAI_API_KEY','ANTHROPIC_API_KEY','GEMINI_API_KEY','GOOGLE_API_KEY') {
    [Environment]::SetEnvironmentVariable($key,$null,'Process')
}
foreach ($dir in $inbox,"$root\app\mods","$root\project","$root\data") {
    [void][IO.Directory]::CreateDirectory($dir)
}
[IO.File]::WriteAllText("$root\app\settings.json",'{"telemetry":false,"updates":"off","appearance":"light"}',$utf8)
[IO.File]::WriteAllText("$root\app\shared.json",'{"frame.welcomed":"skipped"}',$utf8)
& "$PSScriptRoot\bots-mod.ps1" -Binary $binary -Install
foreach ($name in 'bots-smoke','bots-test') {
    $stage = "$root\$name"
    [void][IO.Directory]::CreateDirectory($stage)
    Copy-Item -LiteralPath "$repo\tests\desktop\mod.json" -Destination $stage
    if ($name -eq 'bots-smoke') {
        Copy-Item -LiteralPath "$repo\tests\desktop\windows.js" -Destination "$stage\main.js"
        Copy-Item -LiteralPath "$root\app\mods\bots\host.js","$root\app\mods\bots\rpc.js","$root\app\mods\bots\config.js","$root\app\mods\bots\hosts.js","$root\app\mods\bots\fleet.js" -Destination $stage
    } else {
        Copy-Item -LiteralPath "$repo\tests\desktop\main.js" -Destination $stage
        $config = 'export const runner = ' + ($Runner | ConvertTo-Json -Compress) + ';' +
            'export const inbox = ' + ($inbox | ConvertTo-Json -Compress) + ';'
        [IO.File]::WriteAllText("$stage\test-config.js",$config,$utf8)
    }
    & $app check $stage | Out-Host
    if ($LASTEXITCODE) { throw "check failed $name" }
    [IO.Directory]::Move($stage,"$root\app\mods\$name")
}
function Invoke-HerdrAction([string]$name,[hashtable]$params) {
    $options = @()
    foreach ($key in $params.Keys) { $options += "--$key"; $options += $params[$key] }
    # The socket can appear before hc has supplied its first machine layout.
    for ($try=0; $try -lt 40; $try++) {
        $reply = & $app do $name @options | Out-String
        if (!$LASTEXITCODE) { Write-Host $reply; return }
        if ($name -ne 'space.new' -or $reply -notmatch 'layout is unavailable') { break }
        Start-Sleep -Milliseconds 250
    }
    throw "action failed $name $reply"
}
$process = $null
try {
    & hc.exe server start --json | Out-Null
    if ($LASTEXITCODE) { throw 'Cannot start isolated Windows hc' }
    $process = Start-Process -FilePath $app -WorkingDirectory $root -PassThru
    for ($i=0; $i -lt 80 -and !(Test-Path -LiteralPath "$root\app\herdr-app.sock"); $i++) {
        Start-Sleep -Milliseconds 250
    }
    if (!(Test-Path -LiteralPath "$root\app\herdr-app.sock")) { throw 'Herdr did not start' }
    Start-Sleep -Milliseconds 600
    Invoke-HerdrAction 'space.new' @{name='Windows Bots Test';folder="$root\project"}
    Invoke-HerdrAction 'tab.new' @{mod='bots-smoke';name='Native'}
    for ($i=0; $i -lt 100 -and !(Test-Path -LiteralPath "$root\app\native.json"); $i++) {
        Start-Sleep -Milliseconds 250
    }
    $check = Get-Content -LiteralPath "$root\app\native.json" -Encoding UTF8 -Raw | ConvertFrom-Json
    if (!$check.ok) { throw $check.error }
    if ($check.doctor.root -ne $env:HERDR_BOTS_HOME) { throw 'Wrong Windows test database' }
    Write-Output "Native profile confirmed. Characters $($check.length)"
    Invoke-HerdrAction 'tab.new' @{mod='bots-test';name='Windows test'}
    $env:HERDR_BOTS_TEST_DESKTOP = $inbox
    & $Runner "--test-threads=$Threads" @Cases
    $result = $LASTEXITCODE
    [IO.File]::WriteAllText("$inbox\stop",'',$utf8)
    for ($i=0; $i -lt 80; $i++) {
        $readers = @(Get-ChildItem -LiteralPath $inbox -Filter 'reader-*.json')
        if ($readers.Count -eq 4) { break }
        Start-Sleep -Milliseconds 125
    }
    Start-Sleep -Milliseconds 250
    & $app shot "$root\verified.png" | Out-Host
    $status = & $app status | ConvertFrom-Json
    if ($result -or $status.errors.Count) { throw 'Desktop test failed' }
    if ($readers.Count -ne 4) { throw 'Not all four desktop readers stopped' }
    foreach ($reader in $readers) {
        $exit = [IO.File]::ReadAllText($reader.FullName) | ConvertFrom-Json
        if (!$exit.stopped -or $exit.errors.Count) { throw "Desktop reader failed $($exit.errors)" }
    }
    $operations = @{}
    $total = 0
    $ok = 0
    Get-ChildItem -LiteralPath $inbox -Filter '*.done' | ForEach-Object {
        $r = [IO.File]::ReadAllText($_.FullName) | ConvertFrom-Json
        $total++
        if ($r.ok) {
            $ok++
            $operations[$r.op] = $true
        }
    }
    $covered = $operations.Count
    if (@(Get-ChildItem -LiteralPath $inbox -Filter '*.claim').Count -ne $total) { throw 'Unfinished calls' }
    Write-Output "Calls $total successful $ok covered $covered"
    if (!$Cases -and $covered -lt 143) { throw 'Incomplete coverage' }
} finally {
    [IO.File]::WriteAllText("$inbox\stop",'',$utf8)
    if ($process -and !$process.HasExited) {
        if (Test-Path -LiteralPath "$root\app\herdr-app.sock") {
            & $app do window.close | Out-Null
        } else {
            # If binding the test socket failed, close only the process we started.
            [void]$process.CloseMainWindow()
        }
        [void]$process.WaitForExit(6000)
    }
    & hc.exe server stop --json | Out-Null
}
