param(
    [Parameter(Mandatory = $true)]
    [string]$Workspace,
    [string]$TestCmd = "",
    [string]$LogFile = "",
    [string]$Task = "Verify whether the test log proves the changed behavior in the git diff.",
    [ValidateSet("auto", "8gb", "16gb")]
    [string]$Profile = "auto",
    [string]$Workflow = "code-verification"
)

$ErrorActionPreference = "Stop"
$utf8NoBom = [System.Text.UTF8Encoding]::new($false)

$ontogen = Join-Path $env:LOCALAPPDATA "Ontogen\releases\Ontogen-AI-1.1.0-win64\ontogen.cmd"
if (-not (Test-Path $ontogen)) {
    $ontogen = Join-Path (Split-Path $PSScriptRoot -Parent) "ontogen-rs\target\release\ontogen.exe"
}
if (-not (Test-Path $ontogen)) {
    throw "Ontogen binary not found. Install Ontogen-AI-1.1.0-win64 or build ontogen-rs."
}
if (-not (Test-Path $Workspace)) {
    throw "Workspace not found: $Workspace"
}

$ts = Get-Date -Format "yyyyMMdd_HHmmss"
$patchPath = Join-Path $env:TEMP "ontogen_daily_$ts.patch"
$diffText = (git -C $Workspace diff 2>&1 | Out-String)
if ([string]::IsNullOrWhiteSpace($diffText)) {
    $diffText = (git -C $Workspace diff --cached 2>&1 | Out-String)
}
if ([string]::IsNullOrWhiteSpace($diffText)) {
    throw "No unstaged or staged git diff found in $Workspace."
}
[System.IO.File]::WriteAllText($patchPath, $diffText, $utf8NoBom)

if (-not [string]::IsNullOrWhiteSpace($TestCmd)) {
    $logPath = Join-Path $env:TEMP "ontogen_daily_$ts.log"
    Push-Location $Workspace
    try {
        $logText = (Invoke-Expression $TestCmd 2>&1 | Out-String)
    } finally {
        Pop-Location
    }
    [System.IO.File]::WriteAllText($logPath, $logText, $utf8NoBom)
} elseif (-not [string]::IsNullOrWhiteSpace($LogFile)) {
    if (-not (Test-Path $LogFile)) { throw "LogFile not found: $LogFile" }
    $logPath = $LogFile
} else {
    throw "Provide either -TestCmd or -LogFile."
}

$raw = & $ontogen --workspace $Workspace verify --workflow $Workflow --task $Task --diff $patchPath --log $logPath --profile $Profile
if ($LASTEXITCODE -ne 0) {
    throw "ontogen verify failed (exit $LASTEXITCODE): $raw"
}

$res = $raw | ConvertFrom-Json
Write-Host ""
Write-Host ("=== Ontogen Verify ({0}) ===" -f $res.run_id) -ForegroundColor Cyan
Write-Host ("Verdict     : {0}" -f $res.result.verdict)
Write-Host ("Valid Spans : {0} | Peak RSS: {1} MB | Wall: {2} ms" -f $res.valid_spans, $res.peak_rss_mb, $res.wall_ms)
Write-Host ("Evidence    : {0}" -f ($res.result.evidence_refs -join ", "))
Write-Host ("Explanation : {0}" -f $res.result.explanation)
$labelsPath = Join-Path $Workspace ".ontogen\organic_labels.jsonl"
Write-Host ""
Write-Host "If this verdict is CORRECT, confirm it for Ring 2.1:" -ForegroundColor Green
Write-Host ("  Add-Content `"$labelsPath`" '{0}'" -f (@{run_id=$res.run_id; status="approved"} | ConvertTo-Json -Compress))
Write-Host ""
Write-Host "If this verdict is WRONG, teach Ontogen and record a correction:" -ForegroundColor Yellow
Write-Host ("  `$fb = (& `"$ontogen`" --workspace `"$Workspace`" feedback --workflow $Workflow --summary `"<why wrong>`" | ConvertFrom-Json)" )
Write-Host ("  & `"$ontogen`" --workspace `"$Workspace`" remember `$fb.id --workflow $Workflow --instruction `"<rule>`"")
Write-Host ("  Add-Content `"$labelsPath`" '{`"run_id`":`"$($res.run_id)`",`"status`":`"corrected`",`"verdict`":`"insufficient_evidence`",`"explanation`":`"<why>`"}'")
