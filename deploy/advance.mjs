// Publish only the digest-pinned Compose file. Never check out or execute the deployment branch.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';

const [tag, image] = process.argv.slice(2);
const branch = 'refs/heads/topbar-deploy';
const git = (args, input) => execFileSync('git', args, { input, encoding: 'utf8' }).trim();

function version(tag) {
    assert.match(tag, /^v(0|[1-9]\d{0,4})\.(0|[1-9]\d{0,4})\.(0|[1-9]\d{0,4})$/);
    const parts = tag.slice(1).split('.').map(Number);
    assert(parts.every(part => part <= 65535));
    return parts.reduce((v, part) => v * 65536 + part, 0);
}

const next = version(tag);
const automatic = image === '--auto';
if (automatic) {
    const head = git(['ls-remote', '--heads', 'origin', 'refs/heads/main']).split(/\s/)[0];
    assert.match(head, /^[a-f0-9]{40}$/);
    if (head !== process.env.GITHUB_SHA) process.exit(0);
}
const parent = [];
if (git(['ls-remote', '--heads', 'origin', branch])) {
    git(['fetch', '--no-tags', '--depth=1', 'origin', branch]);
    const head = git(['rev-parse', 'FETCH_HEAD']);
    assert.equal(git(['ls-tree', '--name-only', head]), 'compose.yaml', 'Unexpected deployment branch contents');
    const previous = git(['show', head + ':compose.yaml']).split('\n')[0];
    assert(previous.startsWith('# Topbar '));
    const deployed = version(previous.slice(9));
    if (automatic && next <= deployed) process.exit(0);
    assert(next > deployed, 'Publish a higher version than ' + previous.slice(9));
    parent.push('-p', head);
}
if (automatic) {
    console.log('release=' + tag);
} else if (image) {
    assert.match(image, /^ghcr\.io\/[a-z0-9_.-]+\/[a-z0-9_.-]+@sha256:[a-f0-9]{64}$/);
    const template = readFileSync(new URL('./compose.yaml', import.meta.url), 'utf8');
    const compose = template.replace(/image: \$\{TOPBAR_IMAGE:[^}]+\}/, 'image: ' + image);
    assert(compose.includes('image: ' + image) && !compose.includes('TOPBAR_IMAGE'));
    const blob = git(['hash-object', '-w', '--stdin'], '# Topbar ' + tag + '\n' + compose);
    const tree = git(['mktree'], '100644 blob ' + blob + '\tcompose.yaml\n');
    const commit = git(['-c', 'user.name=github-actions[bot]', '-c', 'user.email=41898282+github-actions[bot]@users.noreply.github.com',
        'commit-tree', tree, ...parent, '-m', 'Deploy Topbar ' + tag]);
    git(['push', 'origin', commit + ':' + branch]);
}
