import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { configure } from './setup.mjs';
import { migrate } from './public.mjs';

const tool = name => fileURLToPath(new URL(name + '.mjs', import.meta.url));

function scratch(t) {
    const root = realpathSync(tmpdir());
    const cwd = mkdtempSync(join(root, 'topbar-tests-'));
    t.after(() => {
        assert.equal(dirname(realpathSync(cwd)), root);
        rmSync(cwd, { recursive: true });
    });
    return cwd;
}

test('only a new version with a pinned image can advance the stack', t => {
    const cwd = scratch(t);
    const run = (cmd, ...args) => execFileSync(cmd, args, { cwd, encoding: 'utf8', stdio: 'pipe' }).trim();
    const git = (...args) => run('git', ...args);
    const advance = (...args) => run(process.execPath, tool('advance'), ...args);
    const image = 'ghcr.io/owner/topbar-updates@sha256:' + 'a'.repeat(64);
    git('init', '--bare', 'origin.git');
    git('init');
    git('remote', 'add', 'origin', join(cwd, 'origin.git'));
    advance('v0.9.0');
    advance('v0.9.0', image);
    advance('v0.10.0', image);
    const sha = git('--git-dir=origin.git', 'rev-parse', 'topbar-deploy');
    git('--git-dir=origin.git', 'update-ref', 'refs/heads/main', sha);
    const automatic = (tag, head = sha) => execFileSync(process.execPath, [tool('advance'), tag, '--auto'], {
        cwd, encoding: 'utf8', stdio: 'pipe', env: { ...process.env, GITHUB_SHA: head },
    }).trim();
    assert.equal(automatic('v0.11.0'), 'release=v0.11.0');
    assert.equal(automatic('v0.11.0', '0'.repeat(40)), '');
    assert.equal(automatic('v0.10.0'), '');
    assert.equal(automatic('v0.9.0'), '');
    assert.throws(() => advance('v0.10.0', image));
    assert.throws(() => advance('v0.8.0', image));
    assert.throws(() => advance('v1.0.0', 'ghcr.io/owner/topbar-updates:latest'));
    assert.throws(() => advance('v1.0.0-beta', image));
    const compose = git('--git-dir=origin.git', 'show', 'topbar-deploy:compose.yaml');
    assert(compose.startsWith('# Topbar v0.10.0'));
    assert(compose.includes('image: ' + image));
    assert.doesNotMatch(compose, /^\s*ports:|8787|TOPBAR_PORT/m);
    assert.match(compose, /^    networks:\n      - topbar\n\nnetworks:\n  topbar:\n    external: true\n    name: topbar-updates_default$/m);
    assert(!compose.includes('TOPBAR_IMAGE'));
});

test('a network change refreshes the current stack once without changing the signed release', t => {
    const cwd = scratch(t);
    const git = (...args) => execFileSync('git', args, { cwd, encoding: 'utf8', stdio: 'pipe' }).trim();
    const image = 'ghcr.io/owner/topbar-updates@sha256:' + 'a'.repeat(64);
    const tag = 'v0.1.0';
    git('init', '--bare', 'origin.git');
    git('init');
    git('remote', 'add', 'origin', join(cwd, 'origin.git'));
    writeFileSync(join(cwd, 'compose.yaml'), '# Topbar ' + tag + '\nservices:\n  updates:\n    image: ' + image + '\n    ports:\n      - "127.0.0.1:8787:8080"\n');
    git('add', 'compose.yaml');
    git('-c', 'user.name=test', '-c', 'user.email=test@example.org', 'commit', '-m', 'Previous deployment');
    git('push', 'origin', 'HEAD:refs/heads/main', 'HEAD:refs/heads/topbar-deploy');
    const sha = git('rev-parse', 'HEAD');
    const env = { ...process.env, GITHUB_SHA: sha, GITHUB_REPOSITORY: 'Owner/Topbar' };
    const run = (...args) => execFileSync(process.execPath, [tool('advance'), ...args], {
        cwd, encoding: 'utf8', stdio: 'pipe', env,
    }).trim();
    assert.equal(run(tag, '--auto'), 'refresh=' + image);
    assert.throws(() => run(tag, image.replace('a'.repeat(64), 'b'.repeat(64)), '--refresh'));
    assert.throws(() => run('v0.1.1', image, '--refresh'));
    assert.throws(() => run('v0.0.9', image, '--refresh'));
    env.GITHUB_REPOSITORY = 'Other/Topbar';
    assert.throws(() => run(tag, '--auto'));
    env.GITHUB_REPOSITORY = 'Owner/Topbar';
    env.GITHUB_SHA = 'f'.repeat(40);
    run(tag, image, '--refresh');
    assert.equal(git('--git-dir=origin.git', 'rev-parse', 'topbar-deploy'), sha);
    env.GITHUB_SHA = sha;
    run(tag, image, '--refresh');
    const deployed = git('--git-dir=origin.git', 'show', 'topbar-deploy:compose.yaml');
    assert(deployed.startsWith('# Topbar v0.1.0\n'));
    assert(deployed.includes('image: ' + image));
    assert(deployed.includes('name: topbar-updates_default'));
    assert.doesNotMatch(deployed, /^\s*ports:|8787|TOPBAR_PORT/m);
    assert.equal(git('--git-dir=origin.git', 'rev-parse', 'topbar-deploy^'), sha);
    assert.equal(run(tag, '--auto'), '');
});

test('independent verification rejects a different tag, key or binary', t => {
    const cwd = scratch(t);
    const run = (...args) => execFileSync(process.execPath, [tool('release'), ...args], { cwd, encoding: 'utf8', stdio: 'pipe', env });
    const env = { ...process.env };
    const key = run('generate', 'test.key').trim().split('=')[1];
    env.TOPBAR_SIGNING_KEY = readFileSync(join(cwd, 'test.key'), 'utf8');
    env.TOPBAR_UPDATE_KEY = '0'.repeat(64);
    assert.throws(() => run('check-key'));
    writeFileSync(join(cwd, 'topbar.exe'), 'test build');
    assert.throws(() => run('sign', '.', 'v1.0.2'));
    env.TOPBAR_UPDATE_KEY = key;
    assert.match(run('check-key'), /matches/);
    run('sign', '.', 'v1.0.2');
    delete env.TOPBAR_SIGNING_KEY;
    run('verify', '.', 'v1.0.2');
    assert.throws(() => run('verify', '.', 'v1.0.1'));
    writeFileSync(join(cwd, 'topbar.exe'), 'test Build');
    assert.throws(() => run('verify', '.', 'v1.0.2'));
});

function fakeSetup(t) {
    const home = scratch(t);
    const input = { home, profile: home, output: home, repo: 'owner/topbar', host: 'updates.example.org', password: 'test passphrase only' };
    const db = { rules: [], policies: [], vars: [], secrets: [], tags: [], writes: [], sha: 'a'.repeat(40), build: 'success' };
    const env = '/environments/topbar-release';
    const client = {
        api(url, method = 'GET', body) {
            const path = url.split('?')[0];
            if (method !== 'GET') {
                db.writes.push(path);
                if (path === '/rulesets') return db.rules.push({ ...body, id: db.rules.length });
                if (path === env) return db.environment = body;
                if (path === env + '/deployment-branch-policies') return db.policies.push(body);
                if (path === '/actions/variables') return db.vars.push(body);
                if (path === '/actions/workflows/build.yml/dispatches') {
                    assert.deepEqual(body, { ref: 'main' });
                    assert(db.repoSecrets.some(s => s.name === 'TOPBAR_AUTO_SIGNING_KEY'));
                    assert(db.vars.some(v => v.name === 'TOPBAR_AUTO_OWNER_ID' && v.value === '7'));
                    return { workflow_run_id: 777 };
                }
                if (path === '/git/refs') return db.tags.push(body);
                assert.fail('Unexpected write ' + path);
            }
            if (path === 'user') return { id: 7, login: 'owner' };
            if (path === '') return { id: 42, full_name: input.repo, visibility: 'private', private: !db.public,
                default_branch: 'main', permissions: { admin: true } };
            if (path === '/collaborators') return [[{ id: 7, permissions: { admin: true, push: true } }, ...(db.others || [])]];
            if (path === '/invitations') return [db.invites || []];
            if (path === '/keys') return [db.keys || []];
            if (path === '/git/ref/heads/main') return { object: { sha: db.sha } };
            if (path.startsWith('/contents/')) {
                const data = path === '/contents/compose.yaml' ? Buffer.from('# Topbar ' + db.deployed + '\n') :
                    readFileSync(new URL('../' + path.slice(10), import.meta.url));
                return { content: data.toString('base64'), encoding: 'base64' };
            }
            if (input.automatic && (path.startsWith('/environments') || path.startsWith('/rulesets'))) assert.fail('Paid API ' + path);
            if (path === '/environments') return [{ environments: db.environment ? [{ name: 'topbar-release' }] : [] }];
            if (path === env) return db.environment;
            if (path === env + '/deployment-branch-policies') return [{ branch_policies: db.policies }];
            if (path === env + '/secrets') return [{ secrets: db.secrets }];
            if (path === env + '/variables') return [{ variables: db.overrides ?? [] }];
            if (path === '/actions/secrets') return [{ secrets: db.repoSecrets ?? [] }];
            if (path === '/actions/variables') return [{ variables: db.vars }];
            if (path === '/rulesets') return [db.rules];
            if (path.startsWith('/rulesets/')) return db.rules.find(item => item.id === Number(path.split('/').pop()));
            if (path.startsWith('/git/matching-refs/')) return db.tags;
            if (path === '/actions/workflows/build.yml/runs') {
                return { workflow_runs: [{ id: 123, event: 'push', head_sha: db.sha, head_branch: 'main', conclusion: db.build }] };
            }
            assert.fail('Unexpected read ' + path);
        },
        upload(key, automatic) {
            if (automatic) {
                assert.equal(db.repoSecrets?.length ?? 0, 0);
                if (db.offline) throw new Error('offline');
                db.secret = key;
                db.repoSecrets = [{ name: 'TOPBAR_AUTO_SIGNING_KEY' }];
                return;
            }
            assert.equal(db.rules.length, 3);
            assert.deepEqual(db.policies, [{ name: 'v*', type: 'tag' }]);
            assert.equal(db.secrets.length, 0);
            if (db.offline) throw new Error('offline');
            db.secret = key;
            db.secrets.push({ name: 'TOPBAR_SIGNING_KEY' });
        },
    };
    const run = (step, options = {}) => configure(client, { ...input, step, ...options });
    return { db, input, run, client };
}

test('setup is repeatable and only an explicit release creates a tag', t => {
    const { db, input, run } = fakeSetup(t);
    const plan = run('plan');
    assert.deepEqual(db.writes, []);
    input.expected = plan.identity;
    const result = run('apply');
    assert.equal(db.tags.length, 0);
    assert.match(readFileSync(result.backup, 'utf8'), /^-----BEGIN ENCRYPTED PRIVATE KEY-----/);
    const handoff = readFileSync(result.handoff, 'utf8');
    assert(!handoff.includes(db.secret) && !handoff.includes(input.password) && handoff.includes(input.host));
    writeFileSync(join(input.home, 'topbar.exe'), 'test build');
    const env = { ...process.env, TOPBAR_SIGNING_KEY: db.secret, TOPBAR_UPDATE_KEY: db.vars.find(v => v.name === 'TOPBAR_UPDATE_KEY').value };
    execFileSync(process.execPath, [tool('release'), 'sign', input.home, plan.tag], { env });
    db.writes = [];
    db.build = null;
    assert.equal(run('apply', { password: '' }).pendingRun, 123);
    assert.deepEqual(db.writes, []);
    db.build = 'failure';
    assert.throws(() => run('release'), /main build/);
    db.build = 'success';
    run('release');
    assert.deepEqual(db.tags, [{ ref: 'refs/tags/' + plan.tag, sha: plan.sha }]);
    assert.throws(() => run('release'), /existing tags/);
});

test('interrupted setup resumes without replacing keys or weakening settings', t => {
    const { db, input, run } = fakeSetup(t);
    input.expected = run('plan').identity;
    db.offline = true;
    assert.throws(() => run('apply'), /offline/);
    const original = db.vars[0].value;
    db.offline = false;
    assert.throws(() => run('apply', { password: 'wrong backup password' }), /Cannot unlock/);
    run('apply');
    assert.equal(db.vars[0].value, original);
    assert.throws(() => run('apply', { host: 'new.example.org' }), /hostname differs/);
    assert.throws(() => run('plan', { host: 'other.org/file' }), /DNS hostname/);
    db.sha = 'b'.repeat(40);
    assert.throws(() => run('release'), /account changed/);
    db.policies.push({ name: '*', type: 'branch' });
    assert.throws(() => run('apply'), /deployment rules/);
});

test('setup stops on unsafe secret scope, variable overrides or widened tag permissions', t => {
    const { db, input, run } = fakeSetup(t);
    db.repoSecrets = [{ name: 'TOPBAR_SIGNING_KEY' }];
    assert.throws(() => run('plan'), /repository-wide/);
    db.repoSecrets = [];
    input.expected = run('plan').identity;
    run('apply');
    db.writes = [];
    db.overrides = [{ name: 'TOPBAR_UPDATE_KEY' }];
    assert.throws(() => run('release'), /conflicting/);
    db.overrides = [];
    db.rules[0].bypass_actors.push({ actor_type: 'User', actor_id: 123, bypass_mode: 'always' });
    assert.throws(() => run('release'), /existing ruleset/);
    assert.deepEqual(db.writes, []);
});

test('private automatic setup starts main without a tag or paid features and survives retries', t => {
    const { db, input, run } = fakeSetup(t);
    input.automatic = true;
    const plan = run('plan');
    input.expected = plan.identity;
    assert.deepEqual(db.writes, []);
    db.offline = true;
    assert.throws(() => run('apply'), /offline/);
    assert(!db.vars.some(v => v.name === 'TOPBAR_AUTO_OWNER_ID'));
    db.offline = false;
    const result = run('apply');
    assert.equal(result.runId, 777);
    assert.equal(db.tags.length, 0);
    assert.deepEqual(db.rules, []);
    assert.match(result.backup, /auto-signing\.pem$/);
    const handoff = readFileSync(result.handoff, 'utf8');
    assert.match(handoff, /actions\/runs\/777/);
    assert(!handoff.includes(db.secret) && !handoff.includes(input.password));
    writeFileSync(join(input.home, 'topbar.exe'), 'test automatic build');
    const env = { ...process.env, TOPBAR_SIGNING_KEY: db.secret, TOPBAR_UPDATE_KEY: db.vars.find(v => v.name === 'TOPBAR_UPDATE_KEY').value };
    execFileSync(process.execPath, [tool('release'), 'sign', input.home, plan.tag], { env });
    assert.throws(() => run('release'), /never create/);
    assert.throws(() => run('plan', { automatic: false }), /private automatic/);
    db.deployed = plan.tag;
    db.tags.push({ ref: 'refs/heads/topbar-deploy', object: { sha: db.sha } });
    db.writes = [];
    assert.equal(run('apply', { password: '' }).deployed, true);
    assert.deepEqual(db.writes, []);
});

test('automatic signing rejects public repos, other writers, invitations and writable deploy keys', t => {
    const { db, input, run } = fakeSetup(t);
    input.automatic = true;
    db.public = true;
    assert.throws(() => run('plan'), /private, non-fork/);
    db.public = false;
    db.others = [{ id: 42, permissions: { push: true } }];
    assert.throws(() => run('plan'), /only repository writer/);
    db.others = [];
    db.invites = [{ id: 42 }];
    assert.throws(() => run('plan'), /invitations/);
    db.invites = [];
    db.keys = [{ read_only: false }];
    assert.throws(() => run('plan'), /deploy key/);
    assert.deepEqual(db.writes, []);
});

function migrationFixture(t) {
    const { db, input, run, client } = fakeSetup(t);
    input.automatic = true;
    input.expected = run('plan').identity;
    run('apply');
    input.automatic = false;
    db.writes = [];
    db.publicEnvs = {};
    db.keys = [];
    db.jobs = ['public-sign', 'public-deploy'].map(name => ({ name, conclusion: 'success' }));
    const secrets = {};
    const api = (url, method = 'GET', body, pages) => {
        const path = url.split('?')[0];
        if (path === '') return { ...client.api(''), owner: { type: 'User', id: 7 } };
        if (path === '/git/ref/heads/topbar-deploy') return { object: { sha: 'b'.repeat(40) } };
        if (path === '/actions/secrets/TOPBAR_AUTO_SIGNING_KEY' && method === 'DELETE') {
            db.writes.push(path);
            db.repoSecrets = [];
            return;
        }
        if (path === '/actions/permissions/workflow') return { default_workflow_permissions: 'read', can_approve_pull_request_reviews: false };
        if (path === '/actions/permissions/fork-pr-contributor-approval') {
            if (method === 'PUT') db.approval = body;
            return db.approval ?? {};
        }
        if (path === '/rulesets' && method === 'POST') {
            const item = { ...body, id: db.rules.length + 1 };
            db.rules.push(item);
            return item;
        }
        if (path === '/environments') return [{ environments: Object.keys(db.publicEnvs).map(name => ({ name })) }];
        if (path.startsWith('/environments/')) {
            const [, , name, sub] = path.split('/');
            if (method === 'PUT') db.publicEnvs[name] = { ...body, policies: [] };
            const env = db.publicEnvs[name];
            if (!sub) return env;
            if (sub === 'secrets') return [{ secrets: Object.keys(secrets[name] ?? {}).map(name => ({ name })) }];
            if (sub === 'variables') return [{ variables: [] }];
            if (sub === 'deployment-branch-policies') {
                if (method === 'POST') env.policies.push(body);
                return [{ branch_policies: env.policies }];
            }
        }
        if (path === '/keys' && method === 'POST') {
            db.keys.push({ ...body, id: 1234 });
            return;
        }
        if (path === '/actions/workflows/build.yml/dispatches') {
            assert.deepEqual(body, { ref: 'main', inputs: { verify_public: true } });
            return { workflow_run_id: 567 };
        }
        if (path === '/actions/runs/567') return { head_sha: db.sha, head_branch: 'main', actor: { id: 7 },
            path: '.github/workflows/build.yml', event: 'workflow_dispatch', conclusion: 'success' };
        if (path === '/actions/runs/567/jobs') return [{ jobs: db.jobs }];
        if (path === '/actions/variables/TOPBAR_PUBLIC_READY') return db.vars.find(v => v.name === 'TOPBAR_PUBLIC_READY');
        return client.api(url, method, body, pages);
    };
    const putEnvironmentSecret = (secret, target, value) => {
        assert.equal(db.rules.length, 3);
        assert.deepEqual(db.publicEnvs[target].policies, [{ name: 'main', type: 'branch' }]);
        (secrets[target] ??= {})[secret] = value;
    };
    const step = (step, opts = {}) => migrate({ api, putEnvironmentSecret }, { ...input, step, ...opts });
    input.expected = step('plan').identity;
    return { step, db, secrets };
}

test('public migration validates the original key before retiring the private-mode secret', t => {
    const { db, step } = migrationFixture(t);
    assert.throws(() => step('prepare', { password: 'incorrect backup password' }), /Cannot unlock/);
    const variable = db.vars.find(v => v.name === 'TOPBAR_UPDATE_KEY');
    variable.value = 'c'.repeat(64);
    assert.throws(() => step('prepare', { expected: step('plan').identity }), /does not match/);
    assert.deepEqual(db.writes, []);
    assert.equal(db.repoSecrets.length, 1);
});

test('public migration preserves signing identity, isolates deploy access and requires both checks', t => {
    const { step, db, secrets } = migrationFixture(t);
    assert.equal(step('prepare').private, true);
    assert.deepEqual(db.repoSecrets, []);
    assert.throws(() => step('activate'), /changing visibility/);
    db.public = true;
    const { runId } = step('activate');
    assert.equal(secrets['topbar-public-release'].TOPBAR_SIGNING_KEY, db.secret);
    assert.deepEqual(Object.keys(secrets['topbar-public-publish']), ['TOPBAR_DEPLOY_SSH']);
    assert.equal(db.keys.length, 1);
    assert.match(db.keys[0].key, /^ssh-rsa /);
    assert.equal(db.rules[1].bypass_actors[0].actor_type, 'User');
    assert.equal(db.rules[2].bypass_actors[0].actor_type, 'DeployKey');
    assert.equal(db.approval.approval_policy, 'all_external_contributors');
    db.jobs[1].conclusion = 'skipped';
    assert.throws(() => step('finish', { runId }), /Both credential/);
    assert(!db.vars.some(v => v.name === 'TOPBAR_PUBLIC_READY'));
    db.jobs[1].conclusion = 'success';
    assert.equal(step('finish', { runId }).ready, true);
    step('activate');
    assert.equal(db.keys.length, 1);
    db.publicEnvs['topbar-public-release'].policies.push({ name: 'main', type: 'tag' });
    assert.throws(() => step('activate'), /deployment policies/);
    db.publicEnvs['topbar-public-release'].policies.pop();
    db.rules[1].bypass_actors.push({ actor_type: 'DeployKey' });
    assert.throws(() => step('activate'), /Unexpected protections/);
    assert.equal(db.tags.length, 0);
});
