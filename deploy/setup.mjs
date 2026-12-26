// PowerShell handles prompts. Keep decrypted signing material out of its output and arguments.
import { spawnSync } from 'node:child_process';
import { createPrivateKey, createPublicKey, generateKeyPairSync } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, realpathSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../', import.meta.url));
const environment = 'topbar-release';
const secret = 'TOPBAR_SIGNING_KEY';
const autoSecret = 'TOPBAR_AUTO_SIGNING_KEY';
const ownerVar = 'TOPBAR_AUTO_OWNER_ID';
const hostVar = 'TOPBAR_UPDATE_HOST';
const keyVar = 'TOPBAR_UPDATE_KEY';

function requireThat(condition, message) {
    if (!condition) throw new Error(message);
}

export function github(executable, repo) {
    function run(args, input, failure) {
        const result = spawnSync(executable, args, {
            input, encoding: 'utf8', windowsHide: true, timeout: 60000, maxBuffer: 8 * 1024 * 1024,
            env: { ...process.env, GH_HOST: 'github.com', GH_DEBUG: '', GH_PROMPT_DISABLED: '1' },
        });
        if (result.status !== 0) {
            // API failure messages may contain server data. Never forward secret command output.
            if (failure) throw new Error(failure);
            const detail = result.stderr?.split('\n').find(line => line.startsWith('gh: ')) || 'Check GitHub CLI authentication and network access.';
            const help = /\/rulesets|\/environments/.test(args[1])
                ? ' Check admin permissions and that your GitHub plan supports active rulesets and environments.' : '';
            throw new Error(`GitHub failed at ${args[1]}. ${detail}${help}`);
        }
        return result.stdout;
    }
    return {
        api(path, method = 'GET', body, pages = false) {
            const endpoint = path === 'user' ? 'user' : 'repos/' + repo + path;
            const args = ['api', endpoint, '--hostname', 'github.com', '--method', method,
                '--header', 'X-GitHub-Api-Version: 2026-03-10'];
            if (pages) args.push('--paginate', '--slurp');
            if (body) args.push('--input', '-');
            const data = run(args, body && JSON.stringify(body));
            return data.trim() ? JSON.parse(data) : null;
        },
        upload(key, automatic) {
            const args = ['secret', 'set', automatic ? autoSecret : secret, '--repo', 'github.com/' + repo];
            if (!automatic) args.push('--env', environment);
            run(args, key, 'Could not upload the signing secret. The encrypted backup is safe. Rerun setup to resume.');
        },
        putEnvironmentSecret(name, environment, value) {
            run(['secret', 'set', name, '--repo', 'github.com/' + repo, '--env', environment], value,
                'Could not set ' + name + ' in ' + environment + '. Retry the migration.');
        },
    };
}

function rulesets(userId) {
    const rule = (name, target, include, types, bypass = []) => ({
        name: 'Topbar - ' + name, target, enforcement: 'active',
        conditions: { ref_name: { include, exclude: [] } },
        bypass_actors: bypass, rules: types.map(type => ({ type })),
    });
    return [
        rule('release creators', 'tag', ['refs/tags/v*'], ['creation'], [{ actor_type: 'User', actor_id: userId, bypass_mode: 'always' }]),
        rule('immutable releases', 'tag', ['refs/tags/v*'], ['update', 'deletion']),
        rule('release branches', 'branch', ['refs/heads/main', 'refs/heads/topbar-deploy'], ['deletion', 'non_fast_forward']),
    ];
}

function missingRules(api, userId) {
    const existing = api('/rulesets?includes_parents=false&per_page=100', 'GET', null, true).flat();
    return rulesets(userId).filter(spec => {
        const match = existing.find(item => item.name === spec.name);
        if (!match) return true;
        const saved = api('/rulesets/' + match.id);
        const refs = saved.conditions?.ref_name;
        const actors = saved.bypass_actors;
        const ok = saved.target === spec.target && saved.enforcement === 'active'
            && refs?.exclude?.length === 0 && spec.conditions.ref_name.include.every(ref => refs.include.includes(ref))
            && spec.rules.every(rule => saved.rules.some(item => item.type === rule.type))
            && actors?.length === spec.bypass_actors.length
            && actors.every(a => a.actor_type === 'User' && a.actor_id === userId && a.bypass_mode === 'always');
        requireThat(ok, 'Review the existing ruleset "' + spec.name + '". It differs from the expected policy and was left unchanged.');
        return false;
    });
}

export function list(api, path, property) {
    return api(path + '?per_page=100', 'GET', null, true).flatMap(page => {
        requireThat(Array.isArray(page[property]), 'Unexpected response for ' + path);
        return page[property];
    });
}

const envPath = '/environments/' + environment;
const policyPath = envPath + '/deployment-branch-policies';
function inspectEnvironment(api) {
    if (!list(api, '/environments', 'environments').some(e => e.name.toLowerCase() === environment)) {
        return { create: true, addTag: true, hasSecret: false };
    }
    const policy = api(envPath).deployment_branch_policy;
    requireThat(policy?.custom_branch_policies === true && policy.protected_branches === false,
        'The existing topbar-release environment must use Selected branches and tags. Allow only the Tag pattern v* and rerun.');
    const policies = list(api, policyPath, 'branch_policies');
    requireThat(policies.every(p => p.type === 'tag' && p.name === 'v*'),
        'The existing topbar-release deployment rules are not restricted to v* tags. Review them in GitHub.');
    const overrides = list(api, envPath + '/variables', 'variables');
    requireThat(!overrides.some(v => [keyVar, hostVar, secret].includes(v.name)),
        'Remove conflicting Topbar environment variables after review. The host and public key belong in repository variables.');
    const hasSecret = list(api, envPath + '/secrets', 'secrets').some(s => s.name === secret);
    requireThat(!hasSecret || policies.length > 0, 'The existing signing secret needs a v* tag policy. Review its environment.');
    return { create: false, addTag: policies.length === 0, hasSecret };
}

function variables(api) {
    const vars = list(api, '/actions/variables', 'variables');
    requireThat(!vars.some(v => [secret, autoSecret].includes(v.name)), 'The signing key name is in public variables. Stop and investigate possible exposure.');
    return Object.fromEntries(vars.filter(v => [hostVar, keyVar, ownerVar].includes(v.name)).map(v => [v.name, v.value]));
}

export function checkPrivateAccess(api, user, allowedKeyId = null) {
    const pages = path => api(path + '?per_page=100', 'GET', null, true).flat();
    const writers = pages('/collaborators').filter(c => c.permissions?.push !== false);
    requireThat(writers.length === 1 && writers[0].id === user.id && writers[0].permissions?.admin,
        'Automatic signing requires the signed-in administrator to be the only repository writer. Review access before using this mode.');
    requireThat(pages('/invitations').length === 0, 'Review outstanding repository invitations before enabling automatic signing.');
    requireThat(pages('/keys').every(k => k.read_only === true || (allowedKeyId && k.id === allowedKeyId)),
        'A deploy key can write to this repository. Automatic signing was stopped.');
}

function signingScope(api, automatic) {
    const secrets = list(api, '/actions/secrets', 'secrets');
    requireThat(!secrets.some(s => s.name === secret),
        'A repository-wide signing secret already exists. Review its exposure before continuing.');
    const hasSecret = secrets.some(s => s.name === autoSecret);
    if (automatic) return { hasSecret };
    requireThat(!hasSecret, 'This repository uses private automatic signing. Use setup.ps1 -Free.');
    return inspectEnvironment(api);
}

export function contents(api, file, sha) {
    const data = api('/contents/' + file + '?ref=' + sha);
    requireThat(data.encoding === 'base64', 'Cannot read ' + file + ' from main.');
    return Buffer.from(data.content, 'base64').toString('utf8').replaceAll('\r\n', '\n');
}

function inspect(api, repo, host, home, profile, automatic) {
    requireThat(/^[a-z0-9][a-z0-9-]*\/[a-z0-9_.-]+$/i.test(repo) && !['.', '..'].includes(repo.split('/')[1]), 'Enter the repository as owner/repo.');
    requireThat(host.length <= 253 && host.includes('.') && host.split('.').every(s => /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/.test(s)),
        'Enter a DNS hostname without a port or path.');
    const user = api('user');
    const info = api('');
    requireThat(info.full_name.toLowerCase() === repo.toLowerCase() && info.permissions?.admin && !info.archived,
        'Confirm the repository URL and sign in as its administrator.');
    if (automatic) {
        requireThat(info.private && !info.fork && info.default_branch === 'main',
            'Free automatic signing needs a private, non-fork repository with main as its default branch.');
        checkPrivateAccess(api, user);
    }
    const sha = api('/git/ref/heads/main').object.sha;
    for (const file of ['.github/workflows/build.yml', 'deploy/release.mjs', 'deploy/advance.mjs']) {
        const local = readFileSync(join(root, file), 'utf8').replaceAll('\r\n', '\n');
        requireThat(contents(api, file, sha) === local, file + ' on GitHub differs from this checkout. Review the difference before setting up signing.');
    }
    const cargo = contents(api, 'Cargo.toml', sha);
    const version = cargo.match(/^version\s*=\s*"(\d+\.\d+\.\d+)"\s*$/m)?.[1];
    requireThat(/^name\s*=\s*"topbar"\s*$/m.test(cargo) && version && version.split('.').every(n => String(Number(n)) === n && +n <= 65535),
        'Expected a stable Topbar version in Cargo.toml on main.');
    const env = signingScope(api, automatic);
    const vars = variables(api);
    requireThat(!Object.hasOwn(vars, ownerVar) || (automatic && vars[ownerVar] === String(user.id)),
        'Automatic signing is already assigned. Use -Free with the original GitHub account.');
    requireThat(!Object.hasOwn(vars, hostVar) || vars[hostVar] === host, 'The configured hostname differs. Setup will not redirect an existing update feed.');
    requireThat(!Object.hasOwn(vars, keyVar) || (/^[a-f0-9]{64}$/.test(vars[keyVar]) && !/^0+$/.test(vars[keyVar])),
        'Invalid existing public key. Review it before continuing.');
    requireThat(!env.hasSecret || vars[keyVar], 'A signing secret already exists without a matching public variable. Restore the original public key first.');
    const dir = join(home, 'TopbarRelease', String(info.id));
    const backup = join(dir, automatic ? 'auto-signing.pem' : 'signing.pem');
    const newKey = !existsSync(backup);
    if (automatic && !env.hasSecret && newKey) {
        requireThat(!existsSync(join(dir, 'signing.pem')) && !vars[ownerVar],
            'Existing signing setup detected. Restore the original automatic signing backup or keep the protected workflow.');
    }
    requireThat(env.hasSecret || !newKey || !vars[keyVar], 'Restore the encrypted signing backup to ' + backup + ' before retrying. No key was rotated.');
    if (!env.hasSecret && newKey) {
        requireThat(!existsSync(join(profile, 'topbar-signing.key')), 'A manual signing key already exists in your profile. Use the existing-key instructions in deploy/README.md.');
        requireThat(!api('/git/matching-refs/heads/topbar-deploy').some(r => r.ref === 'refs/heads/topbar-deploy'),
            'This repository already has a deployment. Restore the original signing configuration before continuing.');
    }
    const rules = automatic ? [] : missingRules(api, user.id);
    const tag = 'v' + version;
    const identity = [info.id, user.id, sha, automatic ? 'auto' : 'protected'].join('-');
    const plan = {
        repo: info.full_name, visibility: info.visibility, login: user.login, sha, tag, identity, automatic,
        needsKey: !env.hasSecret, newKey, rulesNeeded: rules.length,
        keyAction: env.hasSecret ? 'Keep existing GitHub secret' : newKey ? 'Generate Ed25519 key and encrypted backup' : 'Resume from encrypted backup',
    };
    return { plan, vars, rules, backup, env, user };
}

export function signingKey(backup, password, newKey) {
    requireThat(password.length >= 16, 'Use a backup password of at least 16 characters.');
    if (newKey) {
        const { privateKey } = generateKeyPairSync('ed25519');
        const pem = privateKey.export({ type: 'pkcs8', format: 'pem', cipher: 'aes-256-cbc', passphrase: password });
        mkdirSync(dirname(backup), { recursive: true });
        writeFileSync(backup, pem, { flag: 'wx', mode: 0o600 });
    }
    try {
        const pem = readFileSync(backup, 'utf8');
        if (!pem.startsWith('-----BEGIN ENCRYPTED PRIVATE KEY-----')) throw new Error();
        const key = createPrivateKey({ key: pem, passphrase: password });
        if (key.asymmetricKeyType !== 'ed25519') throw new Error();
        return key;
    } catch {
        throw new Error('Cannot unlock the encrypted Ed25519 key at ' + backup + '. Check the password. No replacement key was created.');
    }
}

function releaseState(api, plan) {
    const tagExists = api('/git/matching-refs/tags/' + plan.tag).some(r => r.ref === 'refs/tags/' + plan.tag);
    const builds = api('/actions/workflows/build.yml/runs?branch=main&head_sha=' + plan.sha + '&per_page=10');
    const build = builds.workflow_runs.find(r => ['push', 'workflow_dispatch'].includes(r.event) && r.head_sha === plan.sha && r.head_branch === 'main');
    return { tagExists, buildPassed: build?.conclusion === 'success', pendingRun: build?.conclusion === null ? build.id : null };
}

function writeHandoff(output, plan, host, publicKey, runId) {
    const file = join(output, 'topbar-dot.txt');
    mkdirSync(output, { recursive: true });
    const firstStep = plan.automatic
        ? `This private repository uses automatic signing on main. No tag, approval, GitHub environment or ruleset is required. Check ${runId ? 'https://github.com/' + plan.repo + '/actions/runs/' + runId : 'the existing release in Actions'} for ${plan.tag}. Wait for windows, auto, image and deploy. The separate sign job is normally skipped. If the version is already deployed, find the previous successful release. Check that the only writer is ${plan.login} and review GitHub Apps with write access. Stop before enabling polling if any other party can edit workflows or the deployment branch. Verify that paid Actions overages are blocked with the owner.`
        : `Check the Actions build for ${plan.tag}. If it is missing, tell me to run setup.ps1 again after main passes and choose to start the release. Wait for windows, sign, image and deploy.`;
    writeFileSync(file, `Finish my Topbar deployment in the browser. GitHub signing is configured. I handle Cloudflare Tunnel.
Do not run local Docker, change DNS or tunnel settings, create tags, push source, change repository visibility or weaken access rules.
Ask for my Portainer URL and remote environment name. Hand control to me for login, MFA and credential entry. Never ask for secrets in chat.

Repository https://github.com/${plan.repo}
Release ${plan.tag}, main at setup ${plan.sha}
Update hostname ${host}
Public verification key ${publicKey}

1. ${firstStep} Report actionable failures without exposing secrets. Record the signing job's SHA-256 and confirm the generated topbar-deploy branch pins the GHCR image digest.
2. Review access to the repository, main and topbar-deploy with me before enabling automatic stack updates. Treat anyone who can edit the deployed Compose file as a server administrator. Use only my remote Linux amd64 Docker Standalone environment. If the image is private, help me add a Custom registry at ghcr.io with a classic GitHub token scoped to read:packages. For private Git, use a separate read-only credential limited to this repository. I will enter credentials directly. Never use the signing key in Portainer.
3. Check for an existing stack before deploying. Verify the remote network topbar-updates_default exists and reuse it. For a fresh install only, create that bridge network in the remote environment if missing. In Portainer use Stacks > Add stack > Git Repository, name topbar-updates, URL https://github.com/${plan.repo}.git, reference refs/heads/topbar-deploy, Compose path compose.yaml, GitOps polling every five minutes, TLS verification on. No image variable or Docker socket. Confirm the target with me before the first deployment. Verify the updates container is healthy and attached to topbar-updates_default.
4. Tell me when to route ${host} via cloudflared. Confirm cloudflared is connected to topbar-updates_default and use http://updates:8080 as the origin. The service has no published host port. Keep the Portainer dashboard private.
5. After I enable the tunnel, check https://${host}/latest.json and https://${host}/topbar.exe for HTTP 200 without redirects, challenges or compression when requesting identity encoding. A 404 at / is expected. Do not run the binary. Give me the release workflow URL, its signed-update artifact for my first install, the signing job's SHA-256, stack status, and any pending verification. Remind me to compare the extracted topbar.exe with that hash using Get-FileHash before launching. Only report a successful rollout once confirmed.
`, 'utf8');
    return file;
}

function startAutomatic(api, plan) {
    const deployed = api('/git/matching-refs/heads/topbar-deploy').find(r => r.ref === 'refs/heads/topbar-deploy');
    if (deployed) {
        const compose = contents(api, 'compose.yaml', deployed.object.sha);
        const previous = compose.match(/^# Topbar (v\d+\.\d+\.\d+)\n/)?.[1];
        requireThat(previous, 'Unrecognized deployment branch. Review compose.yaml.');
        if (previous === plan.tag) return { deployed: true };
    }
    requireThat(api('/git/ref/heads/main').object.sha === plan.sha, 'main changed during setup. Review and rerun.');
    const result = api('/actions/workflows/build.yml/dispatches', 'POST', { ref: 'main' });
    return { runId: result?.workflow_run_id };
}

export function configure({ api, upload }, { step, repo, host, home, output, expected, password, profile = homedir(), automatic = false }) {
    const { plan, vars, rules, backup, env, user } = inspect(api, repo, host, home, profile, automatic);
    if (step === 'plan') return plan;
    requireThat(expected === plan.identity, 'The repository, main commit or signed-in account changed. Review and retry.');
    if (step === 'release') {
        requireThat(!automatic, 'Automatic releases never create Git tags.');
        requireThat(!rules.length && !env.addTag && env.hasSecret && vars[hostVar] === host, 'Complete setup before releasing.');
        const state = releaseState(api, plan);
        requireThat(state.buildPassed && !state.tagExists, 'Check the main build and existing tags before releasing.');
        api('/git/refs', 'POST', { ref: 'refs/tags/' + plan.tag, sha: plan.sha });
        return { tag: plan.tag };
    }
    requireThat(step === 'apply', 'Unknown operation.');
    for (const rule of rules) api('/rulesets', 'POST', rule);
    if (env.create) api(envPath, 'PUT', { deployment_branch_policy: { protected_branches: false, custom_branch_policies: true } });
    if (env.addTag) api(policyPath, 'POST', { name: 'v*', type: 'tag' });
    const verified = signingScope(api, automatic);
    requireThat(!verified.addTag && verified.hasSecret === env.hasSecret && (automatic || missingRules(api, user.id).length === 0),
        'Could not verify release protections. Check GitHub rules and the topbar-release environment.');
    let publicKey = vars[keyVar];
    if (!verified.hasSecret) {
        const key = signingKey(backup, password, plan.newKey);
        const hex = Buffer.from(createPublicKey(key).export({ format: 'jwk' }).x, 'base64url').toString('hex');
        requireThat(!publicKey || publicKey === hex, 'The backup does not match the existing public key. No key was rotated.');
        publicKey = hex;
        if (!vars[keyVar]) api('/actions/variables', 'POST', { name: keyVar, value: publicKey });
        if (!vars[hostVar]) api('/actions/variables', 'POST', { name: hostVar, value: host });
        if (automatic) checkPrivateAccess(api, user);
        const beforeUpload = signingScope(api, automatic);
        requireThat(!beforeUpload.addTag && !beforeUpload.hasSecret, 'Environment changed during setup. Review it before retrying.');
        upload(key.export({ type: 'pkcs8', format: 'der' }).toString('base64'), automatic);
    } else if (!vars[hostVar]) {
        api('/actions/variables', 'POST', { name: hostVar, value: host });
    }
    const saved = variables(api);
    const final = signingScope(api, automatic);
    requireThat(saved[keyVar] === publicKey && saved[hostVar] === host && !final.addTag && final.hasSecret, 'GitHub settings could not be verified.');
    if (automatic && !saved[ownerVar]) {
        api('/actions/variables', 'POST', { name: ownerVar, value: String(user.id) });
        requireThat(variables(api)[ownerVar] === String(user.id), 'Could not verify automatic signing account.');
    }
    const state = automatic ? startAutomatic(api, plan) : releaseState(api, plan);
    const handoff = writeHandoff(output, plan, host, publicKey, state.runId);
    return { identity: plan.identity, ...state, tag: plan.tag, handoff, backup: existsSync(backup) ? backup : null };
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
    const [step, executable, repo, host, expected, mode] = process.argv.slice(2);
    try {
        const result = configure(github(executable, repo), {
            step, repo, host, expected, automatic: mode === 'auto', home: process.env.LOCALAPPDATA, output: join(root, 'target'),
            password: readFileSync(0, 'utf8').replace(/\r?\n$/, ''),
        });
        console.log(JSON.stringify(result));
    } catch (e) {
        console.error(e.message);
        process.exitCode = 1;
    }
}
