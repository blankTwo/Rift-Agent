#Requires -Version 5.1
<#
.SYNOPSIS
    Assemble a self-contained Windows build of rift-agent: one folder with the
    exe, a bundled node, and a bundled pi, plus the zip of that folder.

.DESCRIPTION
    Nothing has to be installed on the machine that runs the result: the client
    looks for `resources/node` and `resources/pi/.../cli.js` next to its own exe
    before it ever falls back to PATH (see rpc::process::PiRuntime::discover).

    This script is intentionally ASCII-only: Windows PowerShell 5.1 reads a
    BOM-less UTF-8 script as ANSI, so a Chinese comment here would be mangled
    garbage on a stock machine.

.PARAMETER Install
    Also build the Inno Setup installer (needs ISCC.exe; see -Iscc).

.PARAMETER PiVersion
    Version of @earendil-works/pi-coding-agent to bundle. Defaults to the pin in
    packaging/pi-version.txt; `latest` is for experiments, not for a release.

.PARAMETER NodeVersion
    Exact node version to bundle. Must satisfy pi's `engines.node`.
#>
[CmdletBinding()]
param(
    [string]$Version,
    [string]$PiVersion,
    [string]$NodeVersion = '22.20.0',
    [string]$OutDir = 'dist',
    [string]$WorkDir,
    [string]$Iscc,
    [switch]$Install,
    [switch]$SkipBuild,
    [switch]$SelfTest
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$Repo = Split-Path -Parent $PSScriptRoot
Set-Location $Repo

function Write-Step([string]$Message) {
    Write-Host ''
    Write-Host "==> $Message" -ForegroundColor Cyan
}

function Stop-Build([string]$Message) {
    throw $Message
}

function Get-CommandOrFail([string]$Name, [string]$Hint) {
    $cmd = Get-Command $Name -ErrorAction SilentlyContinue
    if (-not $cmd) { Stop-Build "$Name not found on PATH. $Hint" }
    return $cmd.Source
}

function Get-IsccPath([string]$Explicit) {
    if ($Explicit) {
        if (-not (Test-Path $Explicit)) { Stop-Build "ISCC.exe not found at $Explicit" }
        return $Explicit
    }
    $onPath = Get-Command 'ISCC.exe' -ErrorAction SilentlyContinue
    if ($onPath) { return $onPath.Source }
    # Inno Setup's own installer defaults to these two places, per user and per
    # machine; a build tool elsewhere has to be named with -Iscc.
    $guess = @(
        (Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 6\ISCC.exe'),
        (Join-Path $env:ProgramFiles 'Inno Setup 6\ISCC.exe'),
        (Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6\ISCC.exe')
    )
    foreach ($path in $guess) {
        if ($path -and (Test-Path $path)) { return $path }
    }
    Stop-Build ("ISCC.exe was not found (PATH, %LOCALAPPDATA%\Programs, Program Files). " +
        "Install Inno Setup 6 or pass -Iscc <path>.")
}

function Test-AppStartsFrom([string]$AppExe, [string]$ExpectedRoot, [string]$ScratchRoot) {
    # An empty agent dir keeps the test from reading the operator's sessions,
    # models and MCP servers; the app still opens a session and starts pi.
    $probe = Join-Path $ScratchRoot ("run-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
    $agentDir = Join-Path $probe 'agent'
    New-Item -ItemType Directory -Force -Path $agentDir | Out-Null
    $savedAgentDir = $env:PI_CODING_AGENT_DIR
    $env:PI_CODING_AGENT_DIR = $agentDir
    try {
        $app = Start-Process -FilePath $AppExe -PassThru
        Start-Sleep -Seconds 12
        if ($app.HasExited) { Stop-Build "$AppExe exited on start with code $($app.ExitCode)" }

        $all = Get-CimInstance Win32_Process
        $descendants = New-Object System.Collections.ArrayList
        $queue = New-Object System.Collections.Queue
        $queue.Enqueue($app.Id)
        while ($queue.Count -gt 0) {
            $parent = $queue.Dequeue()
            foreach ($child in ($all | Where-Object { $_.ParentProcessId -eq $parent })) {
                [void]$descendants.Add($child)
                $queue.Enqueue($child.ProcessId)
            }
        }
        # The claim being checked is not "a pi started" but "the pi next to this
        # exe started": anything resolved from PATH would pass the first and fail
        # this one, which is exactly the release bug worth catching.
        $piProcess = $descendants | Where-Object {
            $_.Name -eq 'node.exe' -and $_.CommandLine -and
            ($_.CommandLine -replace '/', '\') -like "*$ExpectedRoot\resources\pi*dist*bundle*cli.js*" -and
            $_.CommandLine -like '*--mode rpc*'
        } | Select-Object -First 1
        if (-not $piProcess) {
            $children = $descendants | ForEach-Object { "$($_.Name): $($_.CommandLine)" }
            Stop-Build ("no pi child was started from $ExpectedRoot; " +
                "the client fell back to something else. Children seen:`n$($children -join "`n")")
        }
        Write-Host "    pi child $($piProcess.ProcessId) runs $($piProcess.CommandLine.Split(' ')[1])"

        # CloseMainWindow is not a packaging contract: Ask / tray intercepts
        # WM_CLOSE and the process stays up. Kill the tree we started.
        & taskkill.exe /PID $app.Id /T /F 2>$null | Out-Null
        if (-not $app.WaitForExit(20000)) {
            Stop-Build "the app (pid $($app.Id)) did not exit after taskkill"
        }
        Write-Host '    app tree stopped after bundled-pi check'
    }
    finally {
        $env:PI_CODING_AGENT_DIR = $savedAgentDir
        Remove-Item -Recurse -Force $probe -ErrorAction SilentlyContinue
    }
}

function Expand-Zip([string]$ZipPath, [string]$Destination) {
    # Expand-Archive on PowerShell 5.1 fails on the official node zip (its
    # cleanup walks entries it thinks it created and throws PathNotFound), so
    # the .NET API does the unpacking instead.
    if (Test-Path $Destination) { Remove-Item -Recurse -Force $Destination }
    New-Item -ItemType Directory -Force -Path $Destination | Out-Null
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [System.IO.Compression.ZipFile]::ExtractToDirectory($ZipPath, $Destination)
}

function ConvertTo-VersionTuple([string]$Text) {
    $clean = $Text.Trim().TrimStart('v', 'V')
    $parts = $clean.Split('.')
    if ($parts.Count -lt 2) { Stop-Build "cannot read a version out of '$Text'" }
    [pscustomobject]@{
        Raw   = $clean
        Major = [int]$parts[0]
        Minor = [int]$parts[1]
        Patch = if ($parts.Count -ge 3) { [int]($parts[2] -replace '[^0-9].*$', '') } else { 0 }
    }
}

function Assert-NodeSupportsPi($Node, [string]$Engines) {
    # pi declares e.g. ">=22.19.0". Only the ">=X.Y.Z" form is checked; anything
    # else is reported instead of silently ignored, because bundling a node the
    # child cannot start would only show up as "pi never answers" at runtime.
    if (-not $Engines) { return }
    if ($Engines -notmatch '^>=\s*v?(\d+)\.(\d+)') {
        Write-Host "    (pi asks for node '$Engines'; not machine-checked)" -ForegroundColor Yellow
        return
    }
    $needMajor = [int]$Matches[1]
    $needMinor = [int]$Matches[2]
    if ($Node.Major -lt $needMajor -or ($Node.Major -eq $needMajor -and $Node.Minor -lt $needMinor)) {
        Stop-Build ("bundled node v$($Node.Raw) is older than pi's requirement '$Engines'." +
            " Pass -NodeVersion with a newer release.")
    }
}

# Named-parameter splat must land on these, not on `$args`. A positional bind
# turns `-NodeVersion 22.20.0 -Version 0.1.0` into Version=-NodeVersion and
# NodeVersion=-Version, which then 404s nodejs.org/dist/v-Version/.
if ($NodeVersion -notmatch '^\d+\.\d+') {
    Stop-Build "NodeVersion '$NodeVersion' is not a node version (expected e.g. 22.20.0)."
}
if ($Version -and $Version -notmatch '^\d') {
    Stop-Build "Version '$Version' is not a version string."
}

# ---------------------------------------------------------------- version ----
if (-not $Version) {
    $cargo = Get-Content -Raw (Join-Path $Repo 'Cargo.toml')
    if ($cargo -notmatch '(?m)^version\s*=\s*"([^"]+)"') { Stop-Build 'no version in Cargo.toml' }
    $Version = $Matches[1]
}
$Name = "Rift-Agent-$Version-win-x64"
$Stage = Join-Path (Join-Path $Repo $OutDir) $Name
$ZipPath = Join-Path (Join-Path $Repo $OutDir) "$Name.zip"

# A shipped build must bundle a known pi, not whatever npm published this
# morning: the version comes from packaging/pi-version.txt unless the caller
# says otherwise, and the reason it is pinned is written down in that file.
$pinnedFile = Join-Path $Repo 'packaging/pi-version.txt'
if (-not $PiVersion) {
    if (-not (Test-Path $pinnedFile)) {
        Stop-Build ("no -PiVersion given and $pinnedFile is missing; " +
            "a release has to name the pi it ships")
    }
    $PiVersion = (Get-Content -Raw $pinnedFile).Trim()
    $piSource = 'pinned'
}
else {
    $piSource = 'requested'
}
if (-not $PiVersion) { Stop-Build "the pinned pi version in $pinnedFile is empty" }

Write-Step "rift-agent $Version  (pi: $PiVersion $piSource, node: v$NodeVersion)"

# Everything intermediate goes under the repo's target/: building next to the
# sources keeps a machine whose system drive is full from failing halfway
# through a 300 MB copy, and the directory is already ignored by git.
if (-not $WorkDir) { $WorkDir = Join-Path $Repo 'target/packaging' }
$Work = $WorkDir
New-Item -ItemType Directory -Force -Path $Work | Out-Null

$driveLetter = (Split-Path -Qualifier $Repo).TrimEnd(':')
$freeGb = [math]::Round((Get-PSDrive $driveLetter).Free / 1GB, 1)
Write-Host "    work dir $Work ($freeGb GB free on ${driveLetter}:)"
if ($freeGb -lt 2) {
    Stop-Build ("only $freeGb GB free on ${driveLetter}:; the stage plus the zip need about 1 GB.")
}

# ------------------------------------------------------------------ build ----
$cargo = Get-CommandOrFail 'cargo' 'Install the Rust toolchain first.'
if (-not $SkipBuild) {
    Write-Step 'cargo build --release'
    & $cargo build --release --locked
    if ($LASTEXITCODE -ne 0) { Stop-Build 'cargo build --release failed' }
}
$Exe = Join-Path $Repo 'target/release/rift-agent.exe'
if (-not (Test-Path $Exe)) { Stop-Build "$Exe is missing; run without -SkipBuild" }

# ------------------------------------------------------------------- node ----
Write-Step "fetch node v$NodeVersion"
$cache = Join-Path $Work 'cache'
New-Item -ItemType Directory -Force -Path $cache | Out-Null
$nodeZip = Join-Path $cache "node-v$NodeVersion-win-x64.zip"
$nodeDir = Join-Path $cache "node-v$NodeVersion-win-x64"
if (-not (Test-Path (Join-Path $nodeDir 'node.exe'))) {
    if (-not (Test-Path $nodeZip)) {
        $url = "https://nodejs.org/dist/v$NodeVersion/node-v$NodeVersion-win-x64.zip"
        Write-Host "    $url"
        Invoke-WebRequest -Uri $url -OutFile $nodeZip -UseBasicParsing
    }
    # The zip has one base folder; unpack it aside and move that folder into
    # place, so a cached download is never deleted by mistake.
    $unpack = Join-Path $cache '_unpack'
    Expand-Zip $nodeZip $unpack
    Move-Item -Path (Join-Path $unpack "node-v$NodeVersion-win-x64") -Destination $nodeDir
    Remove-Item -Recurse -Force $unpack
}
$nodeExe = Join-Path $nodeDir 'node.exe'
if (-not (Test-Path $nodeExe)) { Stop-Build "node.exe not found after unpacking $nodeZip" }
$nodeVersionReported = (& $nodeExe --version)
if ($LASTEXITCODE -ne 0) { Stop-Build "the fetched node does not run: $nodeVersionReported" }
Write-Host "    $nodeVersionReported"

# --------------------------------------------------------------------- pi ----
$npm = Get-CommandOrFail 'npm' 'Install Node.js (which ships npm) first.'
Write-Step "fetch pi $PiVersion"
$piTmp = Join-Path $Work 'pi'
if (Test-Path $piTmp) { Remove-Item -Recurse -Force $piTmp }
New-Item -ItemType Directory -Force -Path $piTmp | Out-Null
# --ignore-scripts: pi's only install-time scripts are its own build steps, and
# a release should not run third-party postinstall code on the build machine.
& $npm install --prefix $piTmp --no-audit --no-fund --no-package-lock --ignore-scripts `
    "@earendil-works/pi-coding-agent@$PiVersion"
if ($LASTEXITCODE -ne 0) { Stop-Build 'npm install of pi failed' }
$piPkg = Join-Path $piTmp 'node_modules/@earendil-works/pi-coding-agent'
if (-not (Test-Path $piPkg)) { Stop-Build "pi did not unpack into $piPkg" }
$piManifest = Get-Content -Raw (Join-Path $piPkg 'package.json') | ConvertFrom-Json
$piResolved = $piManifest.version
Write-Host "    resolved $piResolved"
Assert-NodeSupportsPi (ConvertTo-VersionTuple $nodeVersionReported) $piManifest.engines.node
$piEntryRel = 'dist/bundle/cli.js'
if (-not (Test-Path (Join-Path $piPkg $piEntryRel))) {
    Stop-Build "pi $piResolved has no $piEntryRel; the bundling assumption is stale"
}

# ------------------------------------------------------------------ stage ----
Write-Step "assemble $OutDir/$Name"
if (Test-Path $Stage) { Remove-Item -Recurse -Force $Stage }
New-Item -ItemType Directory -Force -Path $Stage | Out-Null
Copy-Item -Path $Exe -Destination (Join-Path $Stage 'rift-agent.exe')

$stageNode = Join-Path $Stage 'resources/node'
New-Item -ItemType Directory -Force -Path $stageNode | Out-Null
Copy-Item -Path $nodeExe -Destination $stageNode
Copy-Item -Path (Join-Path $nodeDir 'LICENSE') -Destination (Join-Path $stageNode 'LICENSE.txt')

# `resources/pi` is the package itself, so the entry point keeps the layout npm
# gives it; its dependencies go in its own `node_modules` (where node looks
# first while walking up from dist/bundle/cli.js).
$stagePi = Join-Path $Stage 'resources/pi'
New-Item -ItemType Directory -Force -Path $stagePi | Out-Null
Copy-Item -Path (Join-Path $piPkg '*') -Destination $stagePi -Recurse
Copy-Item -Path (Join-Path $piTmp 'node_modules') -Destination (Join-Path $stagePi 'node_modules') -Recurse
Remove-Item -Recurse -Force (Join-Path $stagePi 'node_modules/@earendil-works/pi-coding-agent')

$bundledEntry = Join-Path $stagePi $piEntryRel
Write-Step 'preflight: the copied tree still runs'
$printed = (& $nodeExe $bundledEntry --version 2>&1)
if ($LASTEXITCODE -ne 0) { Stop-Build "the bundled pi does not start: $printed" }
if ("$printed".Trim() -ne $piResolved) {
    Stop-Build "bundled pi reports '$printed', expected $piResolved"
}
Write-Host "    $printed"

$notices = @"
rift-agent $Version

Bundled, because the client starts pi itself and a user should not have to
install anything:

  resources/node            Node.js v$($nodeVersionReported.TrimStart('v'))  MIT
                            https://github.com/nodejs/node/blob/main/LICENSE
  resources/pi              @earendil-works/pi-coding-agent $piResolved  MIT
                            https://github.com/earendil-works/pi

The persona text, the /rift extension and the reverse-engineering handbook
under resources/skills/re-handbook are part of this project (MIT).
"@
Set-Content -Path (Join-Path $Stage 'THIRD-PARTY-NOTICES.txt') -Value $notices -Encoding ASCII

# -------------------------------------------------------------------- zip ----
Write-Step 'zip'
if (-not (Test-Path (Split-Path -Parent $ZipPath))) {
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $ZipPath) | Out-Null
}
if (Test-Path $ZipPath) { Remove-Item -Force $ZipPath }
Add-Type -AssemblyName System.IO.Compression.FileSystem
[System.IO.Compression.ZipFile]::CreateFromDirectory(
    $Stage, $ZipPath, [System.IO.Compression.CompressionLevel]::Optimal, $true)
$zipMb = [math]::Round((Get-Item $ZipPath).Length / 1MB, 1)
$folderMb = [math]::Round(((Get-ChildItem -Recurse -File $Stage | Measure-Object Length -Sum).Sum) / 1MB, 1)
Write-Host "    $ZipPath  ($zipMb MB, folder $folderMb MB)"
$artifacts = @($ZipPath)

# -------------------------------------------------------------- installer ----
$SetupPath = $null
if ($Install) {
    Write-Step 'installer (Inno Setup)'
    $iscc = Get-IsccPath $Iscc
    Write-Host "    $iscc"
    $SetupPath = Join-Path (Join-Path $Repo $OutDir) "Rift-Agent-$Version-win-x64-setup.exe"
    if (Test-Path $SetupPath) { Remove-Item -Force $SetupPath }
    & $iscc "/DStage=$Stage" "/DVersion=$Version" "/DOutDir=$(Join-Path $Repo $OutDir)" "/DRepoRoot=$Repo" (Join-Path $PSScriptRoot 'installer.iss')
    if ($LASTEXITCODE -ne 0) { Stop-Build "ISCC failed with exit code $LASTEXITCODE" }
    if (-not (Test-Path $SetupPath)) { Stop-Build "ISCC reported success but $SetupPath is missing" }
    $setupMb = [math]::Round((Get-Item $SetupPath).Length / 1MB, 1)
    Write-Host "    $SetupPath  ($setupMb MB)"
    $artifacts += $SetupPath
}

# ------------------------------------------------------------------ sums ----
$sums = foreach ($artifact in $artifacts) {
    "{0}  {1}" -f (Get-FileHash -Algorithm SHA256 -Path $artifact).Hash.ToLower(), (Split-Path -Leaf $artifact)
}
Set-Content -Path (Join-Path $OutDir 'SHA256SUMS.txt') -Value $sums -Encoding ASCII
$sums | ForEach-Object { Write-Host "    $_" }

# --------------------------------------------------------------- self test ----
if ($SelfTest) {
    Write-Step 'self test: unzip the portable build and see which pi it starts'
    $probe = Join-Path $Work ("zip-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
    Expand-Zip $ZipPath $probe
    $appExe = Join-Path (Join-Path $probe $Name) 'rift-agent.exe'
    if (-not (Test-Path $appExe)) { Stop-Build "the zip does not contain $Name/rift-agent.exe" }
    try {
        Test-AppStartsFrom $appExe (Join-Path $probe $Name) $Work
    }
    finally {
        Remove-Item -Recurse -Force $probe -ErrorAction SilentlyContinue
    }
}

if ($SelfTest -and $SetupPath) {
    # The installer is the artifact a user actually runs, and its failure mode is
    # a payload that silently is not there, so install it for real, start what
    # was installed, and then check the uninstaller removes it again.
    Write-Step 'self test: install silently, run the installed app, uninstall'
    $junk = [guid]::NewGuid().ToString('N').Substring(0, 8)
    $installDir = Join-Path $Work "install-$junk"
    $logPath = Join-Path $Work "install-$junk.log"
    $setup = Start-Process -FilePath $SetupPath -PassThru -Wait -ArgumentList @(
        '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/NOICONS',
        "/DIR=$installDir", "/LOG=$logPath")
    if ($setup.ExitCode -ne 0) { Stop-Build "setup exited with $($setup.ExitCode); see $logPath" }
    Write-Host "    installed into $installDir"

    foreach ($rel in @('rift-agent.exe', 'resources/node/node.exe', 'resources/pi/dist/bundle/cli.js')) {
        if (-not (Test-Path (Join-Path $installDir $rel))) {
            Stop-Build "the install is missing $rel"
        }
    }
    Test-AppStartsFrom (Join-Path $installDir 'rift-agent.exe') $installDir $Work

    $uninstaller = Join-Path $installDir 'unins000.exe'
    if (-not (Test-Path $uninstaller)) { Stop-Build 'the installer left no uninstaller behind' }
    Start-Process -FilePath $uninstaller -PassThru -Wait -ArgumentList @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART') | Out-Null
    # The stub copies itself to %TEMP% and returns before the files are gone.
    $deadline = (Get-Date).AddSeconds(60)
    while ((Test-Path $installDir) -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 500 }
    Start-Sleep -Seconds 1
    if (Test-Path $installDir) { Stop-Build "the uninstaller left $installDir behind" }
    Write-Host '    uninstalled cleanly'
}

Write-Step 'done'
Write-Host "    folder:  $Stage"
Write-Host "    zip:     $ZipPath"
if ($SetupPath) { Write-Host "    setup:   $SetupPath" }
