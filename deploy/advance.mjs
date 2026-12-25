// Publish only the digest-pinned Compose file. Never check out or execute the deployment branch.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';

const [tag, image, flag] = process.argv.slice(2);
const branch = 'refs/heads/topbar-deploy';
const git = (args, input) => execFileSync('git', args, { input, encoding: 'utf8' }).trim();

function version(tag) {
    assert.match(tag, /^v(0|[1-9]\d{0,4})\.(0|[1-9]\d{0,4})\.(0|[1-9]\d{0,4})$/);
    const parts = tag.slice(1).split('.').map(Number);
    assert(parts.every(part => part <= 65535));
    return parts.reduce((v, part) => v * 65536 + part, 0);
}

function render(pinned) {
    assert.match(pinned, /^ghcr\.io\/[a-z0-9_.-]+\/[a-z0-9_.-]+@sha256:[a-f0-9]{64}$/);
    const template = readFileSync(new URL('./compose.yaml', import.meta.url), 'utf8').replaceAll('\r\n', '\n');
    const compose = template.replace(/image: \$\{TOPBAR_IMAGE:[^}]+\}/, 'image: ' + pinned);
    assert(compose.includes('image: ' + pinned) && !compose.includes('TOPBAR_IMAGE'));
    return '# Topbar ' + tag + '\n' + compose;
}

const next = version(tag);
const automatic = image === '--auto';
const refresh = flag === '--refresh';
assert(!flag || (refresh && !automatic));
if (automatic || refresh) {
    const head = git(['ls-remote', '--heads', 'origin', 'refs/heads/main']).split(/\s/)[0];
    assert.match(head, /^[a-f0-9]{40}$/);
    if (head !== process.env.GITHUB_SHA) process.exit(0);
}
const parent = [];
if (git(['ls-remote', '--heads', 'origin', branch])) {
    git(['fetch', '--no-tags', '--depth=1', 'origin', branch]);
    const head = git(['rev-parse', 'FETCH_HEAD']);
    assert.equal(git(['ls-tree', '--name-only', head]), 'compose.yaml', 'Unexpected deployment branch contents');
    const current = git(['show', head + ':compose.yaml']).replaceAll('\r\n', '\n');
    const previous = current.split('\n')[0];
    assert(previous.startsWith('# Topbar '));
    const deployed = version(previous.slice(9));
    if (automatic && next < deployed) process.exit(0);
    if ((automatic || refresh) && next === deployed) {
        // Configuration-only deployments must keep the exact image on the deployment branch.
        const pinned = current.match(/^    image: (\S+)$/m)?.[1];
        const desired = render(pinned);
        if (desired.trimEnd() === current) process.exit(0);
        assert(pinned.startsWith('ghcr.io/' + process.env.GITHUB_REPOSITORY.toLowerCase() + '-updates@sha256:'),
            'Unexpected deployment image repository');
        if (automatic) {
            console.log('refresh=' + pinned);
            process.exit(0);
        }
        assert.equal(image, pinned, 'Cannot replace the image during a configuration refresh');
    } else {
        assert(!refresh && next > deployed, 'Publish a higher version than ' + previous.slice(9));
    }
    parent.push('-p', head);
}
assert(!refresh || parent.length, 'Cannot refresh a missing deployment');
if (automatic) {
    console.log('release=' + tag);
} else if (image) {
    const blob = git(['hash-object', '-w', '--stdin'], render(image));
    const tree = git(['mktree'], '100644 blob ' + blob + '\tcompose.yaml\n');
    const commit = git(['-c', 'user.name=github-actions[bot]', '-c', 'user.email=41898282+github-actions[bot]@users.noreply.github.com',
        'commit-tree', tree, ...parent, '-m', (refresh ? 'Refresh stack for Topbar ' : 'Deploy Topbar ') + tag]);
    git(['push', 'origin', commit + ':' + branch]);
}
