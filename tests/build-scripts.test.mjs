import { strict as assert } from 'node:assert';
import { spawnSync } from 'node:child_process';
import { chmod, copyFile, mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

for (const [platform, os, host] of [
    ['linux', 'Linux', 'x86_64-unknown-linux-gnu'],
    ['macos', 'Darwin', 'aarch64-apple-darwin'],
]) {
    test(`${platform} build uses the native target and preserves output on failure`, async () => {
        const temp = await mkdtemp(join(tmpdir(), 'cash-flow-build-test-'));
        const repo = join(temp, 'project with spaces');
        const bin = join(temp, 'bin');
        try {
            await mkdir(repo);
            await mkdir(bin);
            await copyFile(fileURLToPath(new URL(`../build-${platform}.sh`, import.meta.url)), join(repo, 'build.sh'));
            for (const [name, content] of Object.entries({
                uname: 'printf "%s\\n" "$TEST_OS"',
                rustc: 'printf "rustc test\\nhost: %s\\n" "$TEST_HOST"',
                cargo: `printf '%s\\n' "$@" > "$TEST_ARGS"
if [ "\${TEST_FAIL:-0}" = 1 ]; then exit 7; fi
mkdir -p "$(dirname "$TEST_BINARY")"
printf 'new executable' > "$TEST_BINARY"`,
            })) {
                const path = join(bin, name);
                await writeFile(path, `#!/bin/sh\nset -eu\n${content}\n`);
                await chmod(path, 0o755);
            }
            const output = join(repo, 'dist', platform, 'cash-flow');
            const args = join(temp, 'cargo-args');
            const env = {
                ...process.env, PATH: `${bin}:${process.env.PATH}`, TEST_OS: os,
                TEST_HOST: host, TEST_ARGS: args,
                TEST_BINARY: join(repo, 'target', host, 'release', 'cash-flow'),
            };
            const run = (extra = {}) => spawnSync('sh', [join(repo, 'build.sh')], { cwd: temp, env: { ...env, ...extra }, encoding: 'utf8' });
            let result = run();
            assert.equal(result.status, 0, result.stderr);
            assert.equal(await readFile(output, 'utf8'), 'new executable');
            assert.deepEqual((await readFile(args, 'utf8')).trimEnd().split('\n'), [
                'build', '--release', '--bin', 'cash-flow', '--no-default-features',
                '--target', host, '--target-dir', join(repo, 'target'),
            ]);
            await writeFile(output, 'existing executable');
            result = run({ TEST_FAIL: '1' });
            assert.notEqual(result.status, 0);
            assert.equal(await readFile(output, 'utf8'), 'existing executable');
            result = run({ TEST_OS: os === 'Linux' ? 'Darwin' : 'Linux' });
            assert.notEqual(result.status, 0);
            assert.match(result.stderr, /must be run on/);
            result = run({ TEST_HOST: 'x86_64-pc-windows-msvc' });
            assert.notEqual(result.status, 0);
            assert.match(result.stderr, /host target is not/);
            assert.equal(await readFile(output, 'utf8'), 'existing executable');
        } finally {
            await rm(temp, { recursive: true, force: true });
        }
    });
}
