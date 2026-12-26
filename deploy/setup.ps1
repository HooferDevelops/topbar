#Requires -Version 5.1
<#
.SYNOPSIS
    Configure a published Topbar repository from a trusted Windows checkout.
.EXAMPLE
    .\deploy\setup.ps1 -Free
.EXAMPLE
    .\deploy\setup.ps1 -Public
.EXAMPLE
    .\deploy\setup.ps1
.EXAMPLE
    .\deploy\setup.ps1 -Repository owner/topbar -UpdateHost updates.example.org -PlanOnly
#>
[CmdletBinding()]
param(
    [string]$Repository,
    [string]$UpdateHost,
    [switch]$Free,
    [switch]$Public,
    [switch]$PlanOnly
)

$ErrorActionPreference = 'Stop'
if ($Free -and $Public) { throw 'Use -Public by itself to migrate an existing automatic signing setup.' }
$OutputEncoding = [Text.UTF8Encoding]::new($false)
$helper = Join-Path $PSScriptRoot 'setup.mjs'
$root = Split-Path -Parent $PSScriptRoot
$mode = if ($Free) { 'auto' } else { 'protected' }

function Confirm-TopbarStep([string]$Question) {
    (Read-Host "$Question [y/N]") -match '^(y|yes)$'
}

function Get-TopbarProgram([string]$Name) {
    $app = Get-Command "$Name.exe" -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($app) { return $app.Source }
    if ($Name -eq 'gh') {
        $standard = Join-Path $env:ProgramFiles 'GitHub CLI\gh.exe'
        if (Test-Path -LiteralPath $standard -PathType Leaf) { return $standard }
    }
}

function Invoke-TopbarSetup([string]$Step, [string]$Expected = '-', [string]$Passphrase = '') {
    # The helper accepts sensitive input only via stdin.
    $reply = $Passphrase | & $node $helper $Step $gh $Repository $UpdateHost $Expected $mode
    if ($LASTEXITCODE -ne 0) { throw 'Setup stopped. See the message above. Correct the issue and rerun this script.' }
    $reply | ConvertFrom-Json
}

function Read-TopbarPassphrase([string]$Label) {
    $secure = Read-Host $Label -AsSecureString
    try { [System.Net.NetworkCredential]::new('', $secure).Password }
    finally { $secure.Dispose() }
}

function Invoke-TopbarMigration([string]$Step, [string]$Expected = '-', [string]$RunId = '-') {
    $inputText = ''
    if ($Step -in 'prepare', 'activate') {
        $inputText = [System.Net.NetworkCredential]::new('', $backupPassword).Password
    }
    try {
        $reply = $inputText | & $node (Join-Path $PSScriptRoot 'public.mjs') $Step $gh $Repository $Expected $RunId
        if ($LASTEXITCODE -ne 0) { throw 'Migration paused. Correct the issue above and rerun setup.ps1 -Public. Keep the original backup.' }
        $reply | ConvertFrom-Json
    } finally { $inputText = $null }
}

if (-not (Test-Path -LiteralPath $helper -PathType Leaf)) { throw 'Run setup.ps1 from the full Topbar deploy folder.' }
$node = Get-TopbarProgram 'node'
if (-not $node -or [int](& $node -p 'parseInt(process.versions.node)') -lt 22) {
    throw 'Install Node.js 22 or newer and open a new terminal.'
}

$gh = Get-TopbarProgram 'gh'
if (-not $gh -and -not $PlanOnly -and (Get-TopbarProgram 'winget') -and (Confirm-TopbarStep 'Install the official GitHub CLI using WinGet?')) {
    & winget.exe install --id GitHub.cli --exact --source winget
    $gh = Get-TopbarProgram 'gh'
}
if (-not $gh) { throw 'Install GitHub CLI with winget install --id GitHub.cli --source winget and open a new terminal.' }

$authenticated = & {
    $ErrorActionPreference = 'Continue'
    & $gh auth status --hostname github.com *> $null
    $LASTEXITCODE -eq 0
}
if (-not $authenticated) {
    if ($PlanOnly) { throw 'Sign in first with gh auth login --hostname github.com --web' }
    Write-Host 'Sign in to the account that administers your GitHub repository.'
    & $gh auth login --hostname github.com --web --git-protocol https
    if ($LASTEXITCODE -ne 0) { throw 'GitHub sign-in failed.' }
}

if (-not $Repository -and (Get-TopbarProgram 'git')) {
    $url = & {
        $ErrorActionPreference = 'Continue'
        & git.exe -C $root remote get-url origin 2>$null
    }
    if ($url -and $url -match '^(?:https://github\.com/|git@github\.com:|ssh://git@github\.com/)([\w.-]+/[\w.-]+?)(?:\.git)?/?$') {
        $Repository = $Matches[1]
    }
}
if (-not $Repository) { $Repository = Read-Host 'GitHub repository (owner/repo or GitHub URL)' }
$Repository = ($Repository.Trim() -replace '^https://github\.com/', '') -replace '(\.git)?/?$', ''
if (-not $Repository) { throw 'A GitHub repository is required.' }
if ($Public) {
    $plan = Invoke-TopbarMigration 'plan'
    Write-Host "Repository  https://github.com/$Repository at $($plan.sha.Substring(0,12))"
    Write-Host "Backup      $($plan.backup)"
    Write-Host "Public key  $($plan.pub)"
    Write-Host 'After validating this backup, setup removes the private-mode repository secret.'
    Write-Host 'You control repository visibility. Publishing exposes source history and Actions logs.'
    Write-Host 'Setup restricts main to you, and topbar-deploy to deploy keys. It creates one SSH write key for publishing.'
    Write-Host 'It restricts both environments to main and requires approval for outside fork workflows.'
    Write-Host 'Automatic releases resume after the two credential checks pass. No release is published by this command.'
    if ($PlanOnly) { Write-Host 'Read-only migration check complete.'; return }
    if (-not (Confirm-TopbarStep 'Do you have an offline backup and want to proceed with this migration?')) { return }
    $backupPassword = Read-Host 'Existing signing backup password' -AsSecureString
    try {
        Write-Host 'Checking your backup against the existing public key...'
        $prepared = Invoke-TopbarMigration 'prepare' $plan.identity
        if ($prepared.private) {
            Write-Host 'Backup verified. The old repository secret is absent. Keep this window open.'
            Write-Host "In https://github.com/$Repository/settings choose Danger Zone > Change visibility > Public."
            Write-Host 'If you decide to stay private, stop here and rerun setup.ps1 -Free with the same hostname and password.'
            [void](Read-Host 'Press Enter once GitHub shows Public')
        }
        Write-Host 'Configuring branch protection, environments and deployment credentials...'
        $verification = Invoke-TopbarMigration 'activate' $plan.identity
    } finally { $backupPassword.Dispose() }
    Write-Host "Checking credentials at https://github.com/$Repository/actions/runs/$($verification.runId)"
    & $gh run watch $verification.runId --repo "github.com/$Repository" --exit-status --interval 10
    if ($LASTEXITCODE) { throw 'Verification failed. Check the run and rerun setup.ps1 -Public.' }
    $verified = Invoke-TopbarMigration 'finish' $plan.identity $verification.runId
    if ($verified.ready) { Write-Host 'Public automatic releases enabled. Push a higher version to main as usual.' -ForegroundColor Green }
    return
}
if (-not $UpdateHost) { $UpdateHost = Read-Host 'Update hostname (for example updates.yourdomain.com)' }
$UpdateHost = ($UpdateHost.Trim().ToLowerInvariant() -replace '^https://', '').TrimEnd('/')
if (-not $UpdateHost) { throw 'An update hostname is required.' }

Write-Host 'Checking the published workflow, permissions and existing settings...'
$plan = Invoke-TopbarSetup 'plan'
Write-Host ""
Write-Host "GitHub       $($plan.login) at https://github.com/$($plan.repo) ($($plan.visibility))"
Write-Host "Release      $($plan.tag) from main at $($plan.sha.Substring(0, 12))"
Write-Host "Update host  https://$UpdateHost"
Write-Host "Signing      $($plan.keyAction)"
if ($Free) {
    Write-Host 'Private automatic mode uses a repository signing secret. No paid rulesets or environment.'
    Write-Host 'Only you should have write access. Anyone who can edit workflows can steal the signing key.'
    Write-Host 'Check GitHub Apps with write permissions and block paid Actions usage in your billing settings.'
    Write-Host "Setup starts a build now. Future $($plan.login) pushes to main publish higher versions automatically."
} else {
    Write-Host "Environment  topbar-release, restricted to v* tags"
    Write-Host "Protections  $($plan.rulesNeeded) new rulesets. Only $($plan.login) may create v* tags."
    Write-Host 'Tags are locked against edits and deletion. main and topbar-deploy block deletion and force pushes.'
    Write-Host 'Only trusted server administrators should have write access to this repository.'
}
if ($PlanOnly) { Write-Host 'Read-only check complete.'; return }
$question = if ($Free) { 'Enable automatic signing and publication on main?' } else { 'Configure this repository? This does not push code or create a release' }
if (-not (Confirm-TopbarStep $question)) { return }

$passphrase = ''
try {
    if ($plan.needsKey) {
        Write-Host 'Save a strong backup password in your password manager. It stays on this computer.'
        $passphrase = Read-TopbarPassphrase 'Signing key backup password'
        if ($passphrase.Length -lt 16) { throw 'Use a backup password of at least 16 characters.' }
        if ($plan.newKey -and -not $passphrase.Equals((Read-TopbarPassphrase 'Repeat the password'))) { throw 'Passwords differ.' }
    }
    Write-Host 'Setting up GitHub and verifying the saved settings...'
    $setup = Invoke-TopbarSetup 'apply' $plan.identity $passphrase
} finally {
    $passphrase = $null
}

Write-Host 'GitHub settings and secret name verified. The signing job will check the key pair.' -ForegroundColor Green
if ($setup.backup) {
    Write-Host "Keep an offline copy of your encrypted key at $($setup.backup)"
} else {
    Write-Host 'Existing GitHub secret preserved. Keep your original private key backup.'
}
if ($setup.pendingRun -and -not $setup.tagExists) {
    Write-Host "Waiting for the main build. You can stop with Ctrl+C and rerun setup later."
    & $gh run watch $setup.pendingRun --repo "github.com/$($plan.repo)" --exit-status --interval 15
    $setup.buildPassed = $LASTEXITCODE -eq 0
}
if ($Free) {
    if ($setup.deployed) {
        Write-Host "$($setup.tag) is already deployed. No new build requested."
    } else {
        Write-Host "Automatic build requested. Follow https://github.com/$($plan.repo)/actions"
    }
} elseif ($setup.tagExists) {
    Write-Host "$($setup.tag) already exists. Its release was left unchanged."
} elseif (-not $setup.buildPassed) {
    Write-Host "The main build needs to pass first. Check https://github.com/$($plan.repo)/actions and rerun this script."
    return
} elseif (Confirm-TopbarStep "Create $($setup.tag) on GitHub now and start the release workflow?") {
    $release = Invoke-TopbarSetup 'release' $setup.identity
    Write-Host "Started $($release.tag). Follow https://github.com/$($plan.repo)/actions"
} else {
    Write-Host 'No tag created. Run this script again when ready to release.'
    return
}
Write-Host "Give only this file to Dot: $($setup.handoff)" -ForegroundColor Cyan
Write-Host "Your Cloudflare Tunnel hostname is $UpdateHost. The handoff covers both host and container networking."
