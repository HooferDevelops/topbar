# Set up Topbar releases for me

**Manual protected-tag setup only.** If I used [the PowerShell wizard](README.md), follow the generated `target\topbar-dot.txt` instead. Leave GitHub keys, environments, rules and release tags as configured. I handle Cloudflare Tunnel myself. The private Free workflow releases from `main` and requires no tags or release approvals.

Please work through this setup in my browser. Use the signed-update workflow already built for my Windows app. Keep my local Docker completely untouched. The only container targets are GitHub-hosted Linux runners and my remote Portainer environment.

Ask me for any missing non-secret details together before starting.

- GitHub repository URL or owner and desired repository name
- Dedicated update hostname, such as `updates.example.com`
- Portainer URL and **remote** environment name
- DNS provider and reverse proxy, including whether the proxy runs on the host or in a container
- Who should be allowed to create release tags

Do not request passwords, private keys, tokens or recovery codes in chat. Hand control to me for sign-in, MFA and secret entry. Never open the signing key file, print credentials, include them in URLs or send them to Portainer as stack variables. Preserve existing access rules, repository visibility, DNS records and unrelated services. Confirm with me before replacing an existing resource, changing a public route or making the first deployment public.

## 1. Prepare the repository

1. Confirm the GitHub owner and repository. If it does not exist, offer to create an empty private repository with no initial files. Check that the plan supports active tag rulesets and environment secrets. If those controls are unavailable, tell me which one is missing and pause the release. Keep the repository private.
2. Verify that the remote host is Linux amd64 Docker Standalone. Reuse the existing `topbar-updates_default` network. For a fresh install only, create that bridge network in Portainer if missing. Verify that both the `updates` service and a containerized `cloudflared` belong to that network after deployment. Use `http://updates:8080` from the tunnel container or `http://127.0.0.1:8787` for a host proxy. Never open port 8787 to the internet.
3. Ask me to push the reviewed source to `main` if it is missing. Another agent is editing my local checkout. Leave local Git files and all pushing to me. Check that `.github/workflows/build.yml`, `deploy/release.mjs`, `deploy/advance.mjs`, `deploy/compose.yaml` and `src/services/update.rs` exist on GitHub. Check that the main branch build succeeds.

## 2. Configure GitHub protections

1. In **Settings → Rules → Rulesets**, protect `main` against force pushes and deletion. Preserve existing review requirements. Recommend a review policy that works for the number of maintainers.
2. Create an **active tag ruleset** targeting `v*` with **Restrict creations**. Give only the designated release maintainers bypass access to that rule. In a separate active tag ruleset for `v*`, restrict updates and deletions without granting the same bypass. Verify that I can create the first tag and GitHub will mark it protected.
3. Create **Settings → Environments → topbar-release**. Under **Selected branches and tags**, allow only a **Tag** rule for `v*`. Do not add a branch rule. Discuss any optional reviewer requirement with me before enabling it. Avoid locking out a solo maintainer.
4. Confirm the workflow may use `packages: write` for the image job and `contents: write` for the deployment job. Keep default token permissions read-only. Protect `topbar-deploy` against deletion and force pushes while allowing the workflow to create it and push fast-forward commits. Do not create that branch manually. Treat everyone able to modify its Compose file as a server administrator. If untrusted contributors have write access, pause before enabling GitOps.
5. Pause for me to generate the key and configure the following values from my own trusted PowerShell session. I will say **keys configured** when done. Verify these names and scopes in GitHub. Inspect only the public values and the existence of the secret.

| Location | Name | Expected value |
| --- | --- | --- |
| Actions repository variable | `TOPBAR_UPDATE_HOST` | The chosen hostname only |
| Actions repository variable | `TOPBAR_UPDATE_KEY` | 64 lowercase hexadecimal characters |
| `topbar-release` environment secret | `TOPBAR_SIGNING_KEY` | Present |

## 3. Monitor the first release

Read the Topbar version in `Cargo.toml` and confirm the latest reviewed `main` commit and the absence of a conflicting tag. Tell me the matching tag, for example `v0.1.0`. I will push it. Do not create a tag, trigger a second release or approve your own deployment.

Monitor **Actions → build** for that tag through **windows → sign → image → deploy**. If a job fails, report its link and the first actionable error with secrets redacted. Do not weaken security checks. After success, record the signing job's executable SHA-256, the published GHCR image and its digest. Inspect `topbar-deploy/compose.yaml` on the deployment branch. Confirm the image uses that digest, the container is unprivileged and read-only, and no host filesystem or Docker socket is mounted.

## 4. Deploy with Portainer

1. Reconfirm the remote environment. For a private image use **Registries → Add registry → Custom registry** with URL `ghcr.io`. I will enter a GitHub username and an expiring classic token limited to `read:packages` for an account with package read access. For a private Git repository, use a different read-only repository credential. I will enter it directly. Keep TLS verification enabled.
2. In **Stacks → Add stack → Git Repository**, create or select the Git source. Show me the following settings and the planned HTTPS route for confirmation before the first deployment.

| Field | Value |
| --- | --- |
| Stack name | `topbar-updates` |
| Git URL | `https://github.com/OWNER/REPO.git` using the confirmed repository |
| Reference | `refs/heads/topbar-deploy` |
| Compose path | `compose.yaml` |
| GitOps | Polling every 5 minutes |
| Stack variables | None by default. Only set `TOPBAR_PORT` if the host port must change. |

3. After confirmation, deploy and check container health. Configure the dedicated hostname in DNS and the existing reverse proxy if I authorized those changes. For a host proxy, use HTTP to `127.0.0.1:8787` and HTTPS on public port 443. Keep the Portainer admin interface private. The update files are publicly downloadable, even if the GitHub repository is private. Avoid redirects, authentication pages, caching, compression and content rewriting on these two paths.

## 5. Verify and report

Check that HTTPS with a valid certificate serves `/latest.json` and `/topbar.exe` directly with HTTP 200 and no content encoding. A 404 at `/` is expected. Do not run the download. Tell me the expected version and trusted signing-job hash so I can verify the actual download locally. Wait for my confirmation before marking client verification complete.

Return a short checklist of completed and pending items, the GitHub Actions run URL, release tag, image digest, deployment branch commit, Portainer stack name and health, public URLs, polling interval and any outstanding manual steps. Omit all secrets. Do not create another release to test polling.
