// Migrate an existing single-owner automatic release. Never change repository visibility.
import { createPublicKey, generateKeyPairSync } from 'node:crypto';
import { existsSync, readFileSync, realpathSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { checkPrivateAccess, contents, github, list, signingKey } from './setup.mjs';

const root = fileURLToPath(new URL('../', import.meta.url));
const signing = 'topbar-public-release';
const publishing = 'topbar-public-publish';
const oldSecret = 'TOPBAR_AUTO_SIGNING_KEY';
const signingSecret = 'TOPBAR_SIGNING_KEY';
const deploySecret = 'TOPBAR_DEPLOY_SSH';
const keyTitle = 'Topbar - automatic stack publication';
const readyVar = 'TOPBAR_PUBLIC_READY';
const approval = '/actions/permissions/fork-pr-contributor-approval';

function check(ok, message) {
    if (!ok) throw new Error(message);
}

function protect(api, userId, create) {
    const deployed = 'refs/heads/topbar-deploy';
    const main = 'refs/heads/main';
    const specs = [
        ['no force pushes or deletions', [main, deployed], ['deletion', 'non_fast_forward'], []],
        ['main owner', [main], ['creation', 'update'], [{ actor_type: 'User', actor_id: userId, bypass_mode: 'always' }]],
        ['stack publisher', [deployed], ['creation', 'update'], [{ actor_type: 'DeployKey', actor_id: null, bypass_mode: 'always' }]],
    ];
    const existing = api('/rulesets?includes_parents=false&per_page=100', 'GET', null, true).flat();
    for (const [label, include, types, actors] of specs) {
        const name = 'Topbar - ' + label;
        let ruleset = existing.find(r => r.name === name);
        if (!ruleset && create) {
            ruleset = api('/rulesets', 'POST', {
                name, target: 'branch', enforcement: 'active', bypass_actors: actors,
                conditions: { ref_name: { include, exclude: [] } }, rules: types.map(type => ({ type })),
            });
        }
        check(ruleset?.id, 'Missing ruleset ' + name);
        const saved = api('/rulesets/' + ruleset.id);
        const refs = saved.conditions?.ref_name;
        const bypass = saved.bypass_actors;
        check(saved.enforcement === 'active' && saved.target === 'branch' && refs?.exclude?.length === 0
            && include.every(ref => refs.include.includes(ref)) && types.every(type => saved.rules.some(r => r.type === type))
            && bypass?.length === actors.length && actors.every(a => bypass.some(b => b.actor_type === a.actor_type
                && (b.actor_id ?? null) === a.actor_id && b.bypass_mode === a.bypass_mode)),
            'Unexpected protections on ' + name + '. Review the existing ruleset. No rules were weakened.');
    }
}

function environment(api, name, secret, create) {
    const path = '/environments/' + name;
    const policies = path + '/deployment-branch-policies';
    if (!list(api, '/environments', 'environments').some(e => e.name.toLowerCase() === name)) {
        check(create, 'Missing environment ' + name);
        api(path, 'PUT', { deployment_branch_policy: { protected_branches: false, custom_branch_policies: true } });
    }
    const env = api(path);
    check(env.deployment_branch_policy?.custom_branch_policies === true
        && env.deployment_branch_policy.protected_branches === false
        && (env.protection_rules || []).every(r => r.type === 'branch_policy'),
        'Review ' + name + '. It must use selected branches with no approval or wait steps.');
    const secrets = list(api, path + '/secrets', 'secrets');
    check(secrets.every(s => s.name === secret) && !list(api, path + '/variables', 'variables').length,
        'Review unexpected credentials or overrides in ' + name);
    let allowed = list(api, policies, 'branch_policies');
    if (!allowed.length && !secrets.length && create) {
        api(policies, 'POST', { name: 'main', type: 'branch' });
        allowed = list(api, policies, 'branch_policies');
    }
    check(allowed.length === 1 && allowed[0].name === 'main' && allowed[0].type === 'branch',
        'Expected exactly the main branch in ' + name + '. Review deployment policies before retrying.');
    return secrets.length === 1;
}

// GitHub accepts an OpenSSH public key. Keep the separate deployment credential in memory only.
function newDeployKey() {
    const { privateKey, publicKey } = generateKeyPairSync('rsa', { modulusLength: 3072 });
    const { e, n } = publicKey.export({ format: 'jwk' });
    const field = bytes => {
        const size = Buffer.alloc(4);
        size.writeUInt32BE(bytes.length);
        return Buffer.concat([size, bytes]);
    };
    const mpint = value => {
        const bytes = Buffer.from(value, 'base64url');
        return field(bytes[0] & 0x80 ? Buffer.concat([Buffer.of(0), bytes]) : bytes);
    };
    const wire = Buffer.concat([field(Buffer.from('ssh-rsa')), mpint(e), mpint(n)]);
    return {
        publicKey: 'ssh-rsa ' + wire.toString('base64'),
        privateKey: privateKey.export({ type: 'pkcs1', format: 'pem' }),
    };
}

function inspect(api, repo, home) {
    check(/^[\w-]+\/[\w.-]+$/.test(repo) && !['.', '..'].includes(repo.split('/')[1]), 'Invalid GitHub repository.');
    const info = api('');
    const user = api('user');
    check(info.full_name.toLowerCase() === repo.toLowerCase() && !info.archived && !info.fork &&
        info.permissions?.admin && info.default_branch === 'main' && info.owner.type === 'User' && info.owner.id === user.id,
        'Sign in as the owner of the original personal Topbar repository.');
    const vars = Object.fromEntries(list(api, '/actions/variables', 'variables').map(v => [v.name, v.value]));
    const pub = vars.TOPBAR_UPDATE_KEY;
    check(vars.TOPBAR_AUTO_OWNER_ID === String(user.id) && /^[0-9a-f]{64}$/.test(pub) && vars.TOPBAR_UPDATE_HOST,
        'This command migrates an existing automatic release with its original owner, hostname and public key.');
    check(![oldSecret, signingSecret, deploySecret].some(k => Object.hasOwn(vars, k)), 'Credential name found in public variables. Investigate exposure.');
    const backup = join(home, 'TopbarRelease', String(info.id), 'auto-signing.pem');
    check(existsSync(backup), 'Restore the existing encrypted signing backup to ' + backup + '. No new key will be generated.');
    const sha = api('/git/ref/heads/main').object.sha;
    const deployed = api('/git/ref/heads/topbar-deploy').object.sha;
    for (const file of ['.github/workflows/build.yml', 'deploy/release.mjs', 'deploy/advance.mjs', 'deploy/public.mjs', 'deploy/setup.mjs']) {
        check(contents(api, file, sha) === readFileSync(join(root, file), 'utf8').replaceAll('\r\n', '\n'),
            file + ' differs from the published main branch. Review before continuing.');
    }
    const deployKey = api('/keys?per_page=100', 'GET', null, true).flat().find(k => k.title === keyTitle && k.read_only === false);
    checkPrivateAccess(api, user, info.private ? null : deployKey?.id);
    const secrets = list(api, '/actions/secrets', 'secrets').map(s => s.name);
    check(!secrets.includes(signingSecret) && !secrets.includes(deploySecret), 'Remove conflicting repository secrets after review.');
    const ready = vars[readyVar] === 'true';
    check(!ready || (!info.private && !secrets.includes(oldSecret)), 'Unexpected automatic signing state. Review the repository settings.');
    const identity = [info.id, user.id, sha, deployed, pub, vars.TOPBAR_UPDATE_HOST].join('-');
    return { identity, backup, pub, sha, userId: user.id, private: info.private, ready, deployKey, legacy: secrets.includes(oldSecret) };
}

function protections(api, userId, create) {
    const permissions = api('/actions/permissions/workflow');
    check(permissions.default_workflow_permissions === 'read' && !permissions.can_approve_pull_request_reviews,
        'Set the default Actions permissions to read-only and disable workflow PR approval.');
    if (create && api(approval).approval_policy !== 'all_external_contributors') {
        api(approval, 'PUT', { approval_policy: 'all_external_contributors' });
    }
    check(api(approval).approval_policy === 'all_external_contributors', 'Check fork workflow approval settings.');
    protect(api, userId, create);
    const signed = environment(api, signing, signingSecret, create);
    const published = environment(api, publishing, deploySecret, create);
    return { signed, published };
}

export function migrate({ api, putEnvironmentSecret }, { step, repo, home, expected, password, runId }) {
    const state = inspect(api, repo, home);
    const { identity, backup, pub, sha, userId, deployKey, ready } = state;
    if (step === 'plan') return { identity, backup, pub, sha, private: state.private, ready };
    check(identity === expected, 'The repository, owner, branches or trust settings changed. Restart the migration.');
    if (step === 'finish') {
        check(!state.private && !state.legacy && deployKey && /^\d+$/.test(runId), 'Incomplete migration.');
        const path = '/actions/runs/' + runId;
        const run = api(path);
        check(run.head_sha === sha && run.head_branch === 'main' && run.actor.id === userId &&
            run.path === '.github/workflows/build.yml' && run.event === 'workflow_dispatch' && run.conclusion === 'success',
            'The credential verification did not succeed for the expected main commit.');
        const jobs = list(api, path + '/jobs', 'jobs');
        check(['public-sign', 'public-deploy'].every(name => jobs.some(j => j.name === name && j.conclusion === 'success'))
            && jobs.every(j => ['public-sign', 'public-deploy'].includes(j.name) || j.conclusion === 'skipped'),
            'Both credential checks must pass without publishing.');
        const checked = protections(api, userId, false);
        check(checked.signed && checked.published, 'Environment credentials missing.');
        if (!ready) api('/actions/variables', 'POST', { name: readyVar, value: 'true' });
        check(api('/actions/variables/' + readyVar).value === 'true', 'Could not enable public releases.');
        return { ready: true };
    }

    check(step === 'prepare' || step === 'activate', 'Invalid migration operation.');
    const key = signingKey(backup, password, false);
    const actual = Buffer.from(createPublicKey(key).export({ format: 'jwk' }).x, 'base64url').toString('hex');
    check(actual === pub, 'Backup does not match the installed public key. No credential was changed.');
    if (step === 'prepare') {
        if (state.legacy) api('/actions/secrets/' + oldSecret, 'DELETE');
        check(!list(api, '/actions/secrets', 'secrets').some(s => s.name === oldSecret), 'Old signing secret still present.');
        return { private: state.private };
    }

    check(!state.private && !state.legacy, 'Finish changing visibility and rerun after the repository is public.');
    const targets = protections(api, userId, !ready);
    if (!ready) {
        putEnvironmentSecret(signingSecret, signing, key.export({ type: 'pkcs8', format: 'der' }).toString('base64'));
        if (!deployKey) {
            const ssh = newDeployKey();
            putEnvironmentSecret(deploySecret, publishing, ssh.privateKey);
            api('/keys', 'POST', { title: keyTitle, key: ssh.publicKey, read_only: false });
        }
    }
    check(!deployKey || targets.published, 'The stack deployment credential is missing. Review the Topbar deploy key.');
    const verified = inspect(api, repo, home);
    check(verified.identity === identity && !verified.private && !verified.legacy && verified.deployKey, 'Deployment state changed.');
    const run = api('/actions/workflows/build.yml/dispatches', 'POST', { ref: 'main', inputs: { verify_public: true } });
    check(Number.isSafeInteger(run?.workflow_run_id), 'No verification run ID returned. Check Actions.');
    return { runId: run.workflow_run_id };
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
    const [step, executable, repo, expected, runId] = process.argv.slice(2);
    try {
        const result = migrate(github(executable, repo), {
            step, repo, expected, runId, home: process.env.LOCALAPPDATA, password: readFileSync(0, 'utf8').replace(/\r?\n$/, ''),
        });
        console.log(JSON.stringify(result));
    } catch (error) {
        console.error(error.message);
        process.exitCode = 1;
    }
}
