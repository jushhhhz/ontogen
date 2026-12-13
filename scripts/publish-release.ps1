param(
    [Parameter(Mandatory = $true)]
    [string]$Version,
    [switch]$DryRun
)

$ErrorActionPreference = 'Stop'
$ver = $Version.TrimStart('v')
$tag = "v$ver"
$repoRoot = Split-Path -Parent $PSScriptRoot

$dirty = git -C $repoRoot status --porcelain
if ($dirty) {
    throw "Working tree is not clean. Commit or stash changes before publishing $tag."
}

cargo test --workspace --locked --manifest-path (Join-Path $repoRoot 'Cargo.toml')
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

if ($DryRun) {
    Write-Output "[DryRun] Would bump plugin manifest, create tag $tag, and push master + $tag to origin."
    exit 0
}

$manifestPath = Join-Path $repoRoot 'distributions\plugin\plugin.json'
$manifest = Get-Content $manifestPath -Raw | ConvertFrom-Json
if ($manifest.version -ne $ver) {
    $manifest.version = $ver
    $manifest | ConvertTo-Json -Depth 10 | Set-Content $manifestPath -Encoding UTF8
    git -C $repoRoot add 'distributions/plugin/plugin.json'
    git -C $repoRoot commit -m "chore(release): bump plugin manifest to $tag"
}

git -C $repoRoot tag -a $tag -m "Release Ontogen Plugin $tag"
git -C $repoRoot push origin master
git -C $repoRoot push origin $tag
