# Signed Windows updates

## Moving an existing automatic release to a public repo

Start with the private repository, its original owner account, the local encrypted `auto-signing.pem` backup and its password. Keep an offline copy. Check the [visibility implications](https://docs.github.com/en/repositories/managing-your-repositorys-settings-and-features/managing-repository-settings/setting-repository-visibility), including history, old branches, workflow logs and retained artifacts. Review any installed apps with write access. Wait for current runs to finish and avoid pushing until setup completes.

From your up-to-date checkout, run this command **before changing visibility**.

```powershell
powershell.exe -NoProfile -ExecutionPolicy RemoteSigned -File .\deploy\setup.ps1 -Public
```

1. Confirm the repo, key and backup path. Enter the **existing** backup password locally. The script checks that the backup yields the public key your installations already trust. It never generates a replacement signing key. Add `-PlanOnly` for a read-only preview.
2. After checking the key, the script removes the old repository-wide signing secret and pauses automatic releases. Leave the terminal open. **Only when prompted**, change visibility in GitHub under **Settings → General → Danger Zone → Change repository visibility**. Press Enter in the terminal after GitHub shows Public. GitHub Free requires public visibility to configure [environments](https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/manage-environments) and [rulesets](https://docs.github.com/en/rest/repos/rules).
3. Wait for both verification jobs and the success message. The jobs compare the signing key against the public key and check SSH access with a dry run. They do not publish an image, change the stack or require an app version bump. Once ready, push higher versions on `main` as usual. No local approval is required for subsequent releases.

The owner is the only permitted writer to `main`. A separate [SSH deploy key](https://docs.github.com/en/authentication/connecting-to-github-with-ssh/managing-deploy-keys) writes `topbar-deploy`. GitHub grants that key repository write access, with branch rules limiting its use on protected branches. GitHub's deploy-key bypass applies to **all** deploy keys, so never add another writable deploy key. Both branches reject force pushes and deletion. Keep Portainer's Git credentials read-only.

Only an owner-triggered run on protected `main` can use the two automatic release environments. The **public-sign** job gets `TOPBAR_SIGNING_KEY` from `topbar-public-release`. The **public-deploy** job gets `TOPBAR_DEPLOY_SSH` from `topbar-public-publish`. Outside fork workflows require maintainer approval, use a read-only token and skip release jobs. Review workflow and build changes before merging. Avoid running contributor code in a privileged workflow.

If setup stops, correct the reported issue and rerun `-Public` from the same checkout. Public automatic releases stay off until verification succeeds and `TOPBAR_PUBLIC_READY` is set. The existing feed continues serving the last signed version. If you decide to remain private **before changing visibility**, rerun `-Free` with the original hostname and backup password. Never delete the backup or run key generation to resolve a migration error.

## Private repository on GitHub Free

Use this mode if you are the only writer. **One setup confirmation enables automatic releases.** Only grant write access to trusted tools. Anyone who can edit a workflow can use its [repository secrets](https://docs.github.com/en/actions/reference/security/secure-use) and anyone who can change the Portainer Compose branch can deploy code to your server. Review installed GitHub Apps before starting. Use two-factor authentication and keep the repository private.

1. Check billing **before pushing**. GitHub Free includes a limited amount of [private Actions compute and storage](https://docs.github.com/en/billing/concepts/product-billing/github-actions). Without a payment method, GitHub stops builds when the included compute runs out. If you have a payment method, set an Actions [budget](https://docs.github.com/en/billing/how-tos/set-up-budgets) of $0 with **Stop usage when budget limit is reached**. The wizard does not change billing. [GitHub Container Registry storage and bandwidth](https://docs.github.com/en/billing/concepts/product-billing/github-packages) are currently free.
2. Publish the reviewed project including `.github/workflows/build.yml` and `deploy/` to a private non-fork repository with `main` as its default branch. From the project root on Windows with Node.js 22 or later, run once.

   ```powershell
   powershell.exe -NoProfile -ExecutionPolicy RemoteSigned -File .\deploy\setup.ps1 -Free
   ```

3. Sign in when prompted. Enter your dedicated hostname, check the owner and repository, confirm automatic publication and save the backup password in your password manager. Keep an offline copy of `%LOCALAPPDATA%\TopbarRelease\<repository-id>\auto-signing.pem`. Add `-PlanOnly` for a read-only preview when GitHub CLI is already signed in.
4. Send only the contents of `target\topbar-dot.txt` to Dot. Supply credentials directly in Portainer when needed. For Cloudflare Tunnel, connect the cloudflared container to `topbar-updates_default` and point the hostname at `http://updates:8080`. The two download URLs will be accessible to anyone who can reach them. Your GitHub source stays private.
5. For the first installation, extract `topbar.exe` from the **signed-update** artifact and compare `Get-FileHash .\topbar.exe` with the SHA-256 in the **auto** job summary. Install it once in a private, writable folder. Existing copies built without the host and public key require this first manual upgrade.

### Subsequent releases

Increase the package version in `Cargo.toml` (for example, `0.1.0` to `0.1.1`), update `Cargo.lock` with `cargo check` and push your changes to `main` from the same GitHub account. No tag, local signing or approval step is needed. The workflow builds and tests on Windows, checks the latest commit and deployed version, signs in a separate Linux job, publishes a tested image and advances `topbar-deploy`. Portainer polls that branch. The **sign** job is for protected tags and will appear skipped. If you need to retry after a failure, run **Actions → build → Run workflow** on `main`.

For a Compose-only change on `main`, the automatic workflow tests the existing pinned image against the new template and refreshes `topbar-deploy` at the same app version. No new binary is signed or published. Older versions and unchanged templates are skipped.

### How private automatic signing works

The wizard checks the repository's writers, pending invitations and deploy keys at setup. It sends the private key through [GitHub CLI standard input](https://cli.github.com/manual/gh_secret_set) to the **repository** secret `TOPBAR_AUTO_SIGNING_KEY`. It configures three repository variables, `TOPBAR_UPDATE_HOST`, `TOPBAR_UPDATE_KEY` and `TOPBAR_AUTO_OWNER_ID`, then requests the first build. It does not access paid environments or rulesets. The workflow checks the repository visibility, actor ID, branch and event before automatic signing. Those checks cannot prevent someone who gains write access from replacing the workflow. Keep access restricted after setup. To stop automatic signing, remove the auto secret and owner variable and disable polling in Portainer. If the signing key may have leaked, follow the key compromise guidance below.

**That completes the Free setup.** The next section is an alternative for repositories with environments and rulesets.

## Protected tag setup with Dot

1. Publish your reviewed checkout to GitHub on `main`, including the workflow and the entire `deploy` folder. Choose a stable update hostname such as `updates.example.com`. You can configure the tunnel later. Only give repository write access to people you trust to administer the server. Portainer will deploy changes to the Compose file automatically.
2. From the project root, run this in PowerShell with Node.js 22 or newer. The [setup wizard](setup.ps1) uses the included [Node helper](setup.mjs). It offers to install GitHub CLI through WinGet and opens browser sign-in if needed.

   ```powershell
   powershell.exe -NoProfile -ExecutionPolicy RemoteSigned -File .\deploy\setup.ps1
   ```

3. Enter the hostname. Check the account, repository, version and commit shown. Approve setup and enter a strong, unique password of at least 16 characters twice. Save it in your password manager. Keep a separate offline copy of the encrypted signing key at the path the wizard prints. Approve the release tag once the `main` build passes.
4. Give Dot **only the contents of `target\topbar-dot.txt`**. It includes the repository, version, public key and remote Portainer instructions. You handle login, credentials and the Cloudflare Tunnel. Attach the `cloudflared` container to `topbar-updates_default` and route the hostname to `http://updates:8080`. Configure the two paths for direct downloads without interactive login. Anyone who can reach them can download the app. Nginx sends [no-transform](https://developers.cloudflare.com/speed/optimization/content/compression/) to prevent changes in transit.
5. For your first installation, extract `topbar.exe` from **signed-update** in the tag's Actions run. Compare `Get-FileHash .\topbar.exe` with the SHA-256 in the signing job summary before launching. That build has the update host and public key embedded. See [verification and installation](#4-verify-and-install) for checking a download from your own server.

### What the wizard changes

The wizard requires GitHub admin access and support for [environments](https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/manage-environments) and [rulesets](https://docs.github.com/en/rest/repos/rules). Private repositories need a plan that includes both. Add `-PlanOnly` for a read-only preview with an already authenticated GitHub CLI. Use `-Repository owner/repo` to specify the repository explicitly. The wizard never pushes local files, changes visibility or runs Docker.

- It reserves creation of `v*` tags for the signed-in account, locks release tags against changes and deletion, and blocks force pushes and deletion on `main` and `topbar-deploy`. Ordinary writes to those branches remain possible. Review collaborators and existing protections before enabling polling.
- It creates a [tag-only deployment policy](https://docs.github.com/en/rest/deployments/branch-policies) on `topbar-release`, sets the repository variables `TOPBAR_UPDATE_HOST` and `TOPBAR_UPDATE_KEY`, and sends the Ed25519 private key to the environment secret `TOPBAR_SIGNING_KEY` through [GitHub CLI standard input](https://cli.github.com/manual/gh_secret_set). The backup under `%LOCALAPPDATA%\TopbarRelease\<repository-id>\signing.pem` is encrypted with your password. Never give either to Dot.
- It verifies the saved settings and secret name. GitHub does not return the secret value. The release workflow checks that the keys match. A separate prompt creates the release tag at the reviewed commit after a successful build. For future versions, publish a higher version on `main` and rerun the same command.
- If interrupted, rerun the command. It preserves existing keys and tags and stops on conflicting settings. Restore a missing encrypted backup to the printed path if requested. If you already created a manual `topbar-signing.key`, follow the manual instructions below with your original key and skip key generation.

**The rest of this guide is a reference.** Skip the manual setup if you used the wizard. The [manual Dot checklist](DOT.md) is for a browser-led setup without the wizard.

## How releases work

The [workflow](../.github/workflows/build.yml) tests branch pushes and pull requests. In protected mode, pushing a protected `vX.Y.Z` tag at the tip of `main` starts a release. In private automatic mode, a push to `main` by the configured account with a higher version starts a release. Only the release jobs sign and publish. The Docker build and HTTP smoke tests run on GitHub's Linux runner.

| Stage | Result |
| --- | --- |
| Windows | Lint, tests and the x64 MSVC build run in parallel. Signing waits for all three. Tag and automatic releases skip caches and embed the public key and HTTPS host. |
| Sign | An isolated job signs the version, target, issue time, byte count and SHA-256 digest with Ed25519. It produces the `signed-update` artifact and records the executable hash in the job summary. |
| Image | A Linux amd64 Nginx image serves exactly `/latest.json` and `/topbar.exe`. CI compares both responses to the signed artifact before pushing `ghcr.io/<owner>/<repo>-updates:vX.Y.Z`. |
| Deploy | The job publishes a digest-pinned `compose.yaml` on the dedicated `topbar-deploy` branch. Portainer polls that branch and pulls each new image. GitHub has no Portainer token, webhook or server login. |

## 0. Choose the host and prepare the source

Choose a stable hostname that you control, such as `updates.example.com`. The app uses HTTPS on port 443. Anyone who can reach that host can download the two update files, even with a private GitHub repository. Use private DNS and a trusted HTTPS certificate on a restricted network if only your devices should reach them.

The stack assumes a Linux amd64 Docker Standalone server with a bridge network named `topbar-updates_default`. The GitHub smoke test uses a temporary network on the runner and verifies service-name access from a second container and checks that no host ports are published. No local Docker commands are required.

For the manual protected-tag instructions below, check that your GitHub plan supports [environment secrets](https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/manage-environments) and [rulesets](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/creating-rulesets-for-a-repository). GitHub Free supports these controls on public repositories. For a private Free repository use the automatic mode above.

Run the following in PowerShell. If `gh` is missing, install [GitHub CLI](https://github.com/cli/cli/blob/trunk/docs/install_windows.md) with `winget install --id GitHub.cli --source winget` and open a new terminal window. Use Node.js 22 or later.

```powershell
node --version
gh auth login --hostname github.com --git-protocol https --web
gh auth status --hostname github.com
$repo = 'OWNER/REPO'                       # Replace with your GitHub owner and repository
$updateHost = 'updates.example.com'       # Replace with your own host
gh repo view $repo --json nameWithOwner,url,visibility
```

If you need a repository, create an empty one first with no README, license or .gitignore. Verify that the repository URL above is correct. Use a reviewed checkout that includes the updater. Avoid staging unrelated work from a shared folder. From your release checkout run

```powershell
git status --short --branch
git remote -v
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings -A clippy::style -A clippy::complexity
node --test deploy/test.mjs
cargo test --locked
```

Resolve any failures before publishing. For a **new empty repository only**, once your reviewed source is committed on local `main`, add the remote if there is none and push. Check the commit history for private data before sharing it. For an existing repository, use the normal reviewed merge process instead.

```powershell
git remote add origin "https://github.com/$repo.git"   # Only when origin is absent
git push -u origin main
```

Check **GitHub → Actions → build**. An ordinary push builds the app. Signing and deployment wait for a release tag.

## 1. Prepare GitHub

Use a GitHub repository with `main` as the release branch. Review and commit the source, `Cargo.lock`, workflow and `deploy/` together. Keep signing keys outside the checkout.

1. Protect `main`, particularly workflows, build scripts, dependencies and deployment files. Under **Settings → Rules → Rulesets → New tag ruleset**, target `v*` and set enforcement to **Active**. Choose **Restrict creations** and put only trusted release maintainers on that rule's bypass list. Create a second active `v*` ruleset with **Restrict updates** and **Restrict deletions** and no maintainer bypass. This lets maintainers create a tag while keeping existing tags fixed. [GitHub ruleset behavior](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/available-rules-for-rulesets)
2. Reserve `topbar-deploy` for the workflow. Restrict writes, force pushes and deletion while allowing the deployment job to create and fast-forward this branch. **Treat anyone who can change a Portainer stack's Compose file as a server administrator.** Limit repository write access to trusted maintainers. If other contributors need write access, isolate deployment in a separate trusted repository or use manual stack review.
3. Create the [GitHub environment](https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/manage-environments) `topbar-release` with a selected **tag** rule `v*`. Enable required reviewers if you want a second approval before signing. Without that extra gate, an authorized tag push runs the whole release.
4. Allow the workflow's scoped token permissions. The registry job needs `packages: write` and the deployment job needs `contents: write`. Keep default workflow permissions read-only. If the GHCR package already exists, grant the repository Actions write access to that package. [GitHub Container Registry](https://docs.github.com/en/packages/working-with-a-github-packages-registry/working-with-the-container-registry)

### Create the key once

In your own private PowerShell session, open the reviewed checkout root. Confirm the two repository variables and the environment secret below do not already exist. If any are present, verify the existing setup before changing anything. Never regenerate keys as a routine release step.

```powershell
gh variable list --repo $repo
gh secret list --repo $repo --env topbar-release
```

For a first setup, use a private, access-controlled directory outside the checkout. The example uses your Windows profile. Keep this PowerShell window open through verification.

```powershell
$keyFile = Join-Path $HOME 'topbar-signing.key'
$result = node deploy/release.mjs generate $keyFile
if ($LASTEXITCODE -ne 0 -or $result -cnotmatch '^TOPBAR_UPDATE_KEY=[0-9a-f]{64}$') {
    throw 'Key generation failed. Check the path and any existing key before continuing.'
}
$publicKey = $result.Split('=')[1]
$publicKey
```

The tool prints the public key and refuses to overwrite an existing file. The file contains the unencrypted base64 PKCS#8 private key. Keep an encrypted offline backup. Anyone holding that key can sign updates. Never put it in the app, image, repository or Portainer.

| GitHub location | Name | Value |
| --- | --- | --- |
| Actions repository variable | `TOPBAR_UPDATE_HOST` | A dedicated DNS name like `updates.example.com`, without a scheme, port or path |
| Actions repository variable | `TOPBAR_UPDATE_KEY` | The 64 lowercase hex characters printed after `=` |
| `topbar-release` environment secret | `TOPBAR_SIGNING_KEY` | Contents of the private key file |

Use [GitHub CLI variables](https://cli.github.com/manual/gh_variable_set) and [secret input over stdin](https://cli.github.com/manual/gh_secret_set) to send the values directly to the confirmed repository. Check the destination again. Do not paste the private key into chat, a shell command or a repository variable.

```powershell
gh repo view $repo --json nameWithOwner,url,visibility
if ($LASTEXITCODE) { throw 'Check the repository and account' }
gh variable set TOPBAR_UPDATE_HOST --repo $repo --body $updateHost
if ($LASTEXITCODE) { throw 'Host variable failed' }
gh variable set TOPBAR_UPDATE_KEY --repo $repo --body $publicKey
if ($LASTEXITCODE) { throw 'Public key variable failed' }
Get-Content -LiteralPath $keyFile -Raw -ErrorAction Stop | gh secret set TOPBAR_SIGNING_KEY --repo $repo --env topbar-release
if ($LASTEXITCODE) { throw 'Signing secret upload failed' }
gh variable list --repo $repo
gh secret list --repo $repo --env topbar-release
```

In GitHub, verify both variables under **Settings → Secrets and variables → Actions → Variables**. Verify the secret name under **Settings → Environments → topbar-release → Environment secrets**. Tell Dot **keys configured**. The workflow supplies its own `GITHUB_TOKEN`.

Keep the host and key stable across versions. Changing either in GitHub will not change the trust settings of installed copies. If the signing key is lost or compromised, pause publishing, disable the affected feed, revoke the secret and distribute a new trusted build and key out of band.

## 2. Publish the first release

Use a stable version with three numeric components in `Cargo.toml`, each at most 65535. Run `cargo check` to update `Cargo.lock` after changing versions. Merge the reviewed change into `main`. From that commit, push the matching tag. For example, for version 0.1.0 use

```powershell
git fetch origin main --tags
if ($LASTEXITCODE -or (git rev-parse HEAD) -ne (git rev-parse origin/main)) { throw 'Check the main commit' }
git status --short --branch
git tag --list v0.1.0
```

Check that the working tree is clean, the tag is unused and the main branch build passed. If an existing tag already points at a failed release, investigate that run before proceeding. Do not move or overwrite the tag.

```powershell
git tag -a v0.1.0 -m "Topbar 0.1.0"
if ($LASTEXITCODE) { throw 'Tag creation failed' }
git push origin refs/tags/v0.1.0
```

Check the four jobs in Actions. The first successful run creates the package and the deployment branch. Each subsequent release needs a higher version. Concurrent deployments use normal fast-forward Git pushes. If a newer release wins a race, leave the older one unpublished.

## 3. Connect Portainer

In **Networks**, reuse `topbar-updates_default` on the remote server. For a fresh installation only, create a bridge network with this name before deploying. The stack declares it as [external](https://docs.docker.com/compose/how-tos/networking/#use-an-existing-external-network), so Compose attaches `updates` on each deployment and leaves the network in place when the stack is removed. If the network is missing, deployment fails.

For a containerized Cloudflare Tunnel, verify both containers appear on that network and route the hostname to `http://updates:8080`. Keep the network in cloudflared's own stack definition as well if you recreate the tunnel container. Preserve its other networks. The stack publishes no port on the server. If a previous deployment failed to bind port 8787, leave the existing listener alone and pull the new Compose revision from `topbar-deploy`. Test `/latest.json` through the tunnel since the container health check alone only tests loopback.

Select the remote Docker Standalone environment in Portainer. There are two independent permissions. Skip each credential if its resource is public.

1. **Private container image** — In GitHub personal settings, open **Developer settings → Personal access tokens → Tokens (classic) → Generate new token (classic)**. Give it an expiry and only `read:packages`. The account needs read access to the package. Authorize organization SSO if applicable. In **Portainer → Registries → Add registry → Custom registry**, enter `topbar-ghcr` as the name, `ghcr.io` as the URL, and enable authentication. Enter your GitHub username and the token directly as the password. Grant the target environment access to the registry. [GitHub package scopes](https://docs.github.com/en/packages/working-with-a-github-packages-registry/working-with-the-container-registry) · [Portainer custom registry](https://docs.portainer.io/admin/registries/add/custom)
2. **Private Git repository** — Create a separate [fine-grained GitHub token](https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/managing-your-personal-access-tokens) with an expiry, only this repository selected, and **Contents → Read-only**. Use it with your GitHub username for HTTPS Git authentication. If Portainer asks for a [Git source](https://docs.portainer.io/user/app-delivery/sources/git), create or select it first. Keep credentials out of the URL and Compose file.

In [Stacks → Add stack → Repository](https://docs.portainer.io/user/docker/stacks/add), use these settings.

| Field | Value |
| --- | --- |
| Stack name | `topbar-updates` |
| Repository URL | `https://github.com/<owner>/<repo>.git` |
| Reference | `refs/heads/topbar-deploy` |
| Compose path | `compose.yaml` |
| GitOps updates | Polling, for example every 5 minutes |
| Stack variables | None |

Keep TLS verification enabled. Click **Deploy the stack** and confirm the `updates` container becomes healthy. The generated file already includes the image digest, so leave `TOPBAR_IMAGE` unset. There is no build context, host volume, Docker socket or signing key. The container runs unprivileged with a read-only filesystem and a small temporary filesystem. [Portainer checks the branch commit](https://docs.portainer.io/faqs/troubleshooting/stacks-deployments-and-updates/how-do-automatic-updates-for-stacks-applications-work) to detect a release.

Route the hostname to `http://updates:8080` from a proxy container on the shared network. Use a valid certificate for the configured host on port 443. Serve the two paths directly with no redirects, login page, compression, response rewriting or caching. Keep the Portainer management interface private. For a Caddy container on the shared network, a minimal site block is

```caddyfile
updates.example.com {
    reverse_proxy updates:8080
}
```

## 4. Verify and install

An HTTP 404 at the host root is expected. Both file paths should return HTTP 200. Download the two files to a fresh folder. If you used the wizard, set `$publicKey` and `$updateHost` from the public verification key and hostname in your local `target\topbar-dot.txt`. Replace `v0.1.0` below with the expected release tag. Never trust a key supplied by the download server.

```powershell
$env:TOPBAR_UPDATE_KEY = $publicKey
$base = "https://$updateHost"
$out = New-Item -ItemType Directory -Path (Join-Path $env:LOCALAPPDATA "Topbar-check-$([guid]::NewGuid())") -ErrorAction Stop
foreach ($file in 'latest.json', 'topbar.exe') {
    Invoke-WebRequest "$base/$file" -UseBasicParsing -Headers @{ 'Accept-Encoding' = 'identity' } -MaximumRedirection 0 -OutFile (Join-Path $out.FullName $file) -ErrorAction Stop
}
node deploy/release.mjs verify $out.FullName v0.1.0
if ($LASTEXITCODE) { throw 'Verification failed' }
$out.FullName
Remove-Item Env:TOPBAR_UPDATE_KEY
```

Compare the printed hash with the signing job summary. For users without Node.js, distribute that trusted hash independently and have them compare it to `Get-FileHash .\topbar.exe -Algorithm SHA256` before first launch. This scheme signs the update manifest. It does not provide Authenticode publisher identity or eliminate SmartScreen prompts.

Quit any existing copy before replacing it. Use a private local directory writable only by the intended user and trusted administrators. Keep the existing executable path if Start with Windows is already enabled. Launch the verified executable as a standard user. No separate updater or administrator prompt is needed.

## Operations

- **Check a rollout** in Settings → About → Check now. The client checks after 20 seconds and every six hours while enabled. It accepts a matching signed x64 release up to 64 MiB, rejects downgrades and refuses new installations from a manifest older than 90 days. If a release ages out, publish a higher version to bring older clients forward. A server outage or withheld release can delay delivery.
- **Restart** when the new version appears. The worker uses [ReplaceFileW](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-replacefilew) with a same-directory backup. The running process continues using its old image. Turning off automatic updates prevents future installations. It does not undo a completed replacement.
- **Recover** by quitting Topbar, setting `auto_update = false` in `config.toml`, moving the faulty executable aside and renaming `topbar.exe.previous` back to `topbar.exe`. Publish a corrected higher version and enable checks again. Keep the `.previous` filename reserved for the rolling backup.
- **Diagnose** failures in `%USERPROFILE%\.topbar\topbar.log`. Check the system clock, TLS certificate, host, proxy, permissions, and Portainer stack status. Debug builds, simulations, elevated processes and unconfigured builds skip the updater.
- **Maintain** the pinned GitHub Actions and Nginx digest with reviewed dependency updates. Run `node --test deploy/test.mjs` and `cargo test --locked` locally. For a faster clean build, use `cargo test --profile ci --locked`. The workflow also tests the signer against the Rust verifier and runs the container checks on GitHub.
