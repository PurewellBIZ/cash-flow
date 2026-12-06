import { strict as assert } from 'node:assert';
import { spawnSync } from 'node:child_process';
import { chmod, copyFile, mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { basename, delimiter, join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

test('Windows build copies the license and MSIX requires it', { skip: process.platform !== 'win32' }, async () => {
    const temp = await mkdtemp(join(tmpdir(), 'cash-flow-windows-build-test-'));
    try {
        for (const name of ['build-windows.ps1', 'build-msix.ps1', 'LICENSE', 'README.md', 'THIRD_PARTY_NOTICES_WINDOWS.md']) {
            await copyFile(fileURLToPath(new URL(`../${name}`, import.meta.url)), join(temp, name));
        }
        await writeFile(join(temp, 'sync-cargo-version.ps1'), '');
        await writeFile(join(temp, 'test-build.ps1'), `
function global:cargo {
    $release = Join-Path $PSScriptRoot 'target\\x86_64-pc-windows-msvc\\release'
    New-Item -ItemType Directory -Path $release -Force | Out-Null
    foreach ($name in @('cash-flow.exe', 'cash-flow-import.exe')) {
        [System.IO.File]::WriteAllText((Join-Path $release $name), 'executable')
    }
    $global:LASTEXITCODE = 0
}
& (Join-Path $PSScriptRoot 'build-windows.ps1')
`);
        const run = (args) => spawnSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', ...args], { encoding: 'utf8' });
        const build = run(['-File', join(temp, 'test-build.ps1')]);
        assert.equal(build.status, 0, build.stderr);
        assert.equal(await readFile(join(temp, 'dist', 'LICENSE'), 'utf8'), await readFile(join(temp, 'LICENSE'), 'utf8'));

        await rm(join(temp, 'dist', 'LICENSE'));
        const packageResult = run(['-File', join(temp, 'build-msix.ps1'), '-Executable', join(temp, 'dist', 'cash-flow.exe')]);
        assert.notEqual(packageResult.status, 0);
        assert.match(packageResult.stderr, /Required MSIX input was not found:/);
        assert.match(packageResult.stderr, /LICENSE/);
    } finally {
        await rm(temp, { recursive: true, force: true });
    }
});

for (const kind of ['dmg', 'pkg']) {
        test(`macOS ${kind} packages the built app bundle`, async () => {
        const temp = await mkdtemp(join(tmpdir(), 'cash-flow-package-test-'));
        const repo = join(temp, 'project with spaces');
        const bin = join(temp, 'bin');
        const output = join(temp, 'resources');
        try {
            await mkdir(repo);
            await mkdir(bin);
            await mkdir(output);
            for (const name of [`build-${kind}.sh`, 'LICENSE', 'THIRD_PARTY_NOTICES_MACOS.md']) {
                await copyFile(fileURLToPath(new URL(`../${name}`, import.meta.url)), join(repo, name));
            }
            await writeFile(join(repo, 'Cargo.toml'), 'version = "1.0.0"\n');
            await writeFile(join(repo, 'build-macos.sh'), `#!/bin/sh
set -eu
[ "$MACOS_ARCH" = host ]
root=$(CDPATH= cd "$(dirname "$0")" && pwd -P)
app="$root/dist/macos/Cash Flow.app"
mkdir -p "$app/Contents/Resources"
cp "$root/LICENSE" "$root/THIRD_PARTY_NOTICES_MACOS.md" "$app/Contents/Resources/"
printf icon > "$app/Contents/Resources/icon.icns"
`);
            for (const [name, content] of Object.entries({
                uname: 'if [ "$1" = "-s" ]; then echo Darwin; else echo arm64; fi',
                hdiutil: 'cp -R "$TEST_REPO/dist/dmg-stage/Cash Flow.app/Contents/Resources/." "$TEST_OUTPUT/"',
                pkgbuild: 'cp -R "$TEST_REPO/dist/pkg-stage/Cash Flow.app/Contents/Resources/." "$TEST_OUTPUT/"',
                ln: ':',
            })) {
                const path = join(bin, name);
                await writeFile(path, `#!/bin/sh\nset -eu\n${content}\n`);
                await chmod(path, 0o755);
            }
            const env = {
                ...process.env, PATH: `${bin}${delimiter}${process.env.PATH}`,
                TEST_BIN: bin, TEST_OUTPUT: output, TEST_REPO: repo, MACOS_ARCH: 'all',
            };
            const shellArgs = process.platform === 'win32'
                ? ['-c', `PATH="$(cygpath -u "$TEST_BIN"):$PATH"; export PATH
TEST_OUTPUT=$(cygpath -u "$TEST_OUTPUT"); export TEST_OUTPUT
TEST_REPO=$(cygpath -u "$TEST_REPO"); export TEST_REPO
exec sh "$(cygpath -u "$1")"`, 'test', join(repo, `build-${kind}.sh`)]
                : [join(repo, `build-${kind}.sh`)];
            const result = spawnSync('sh', shellArgs, { cwd: temp, env, encoding: 'utf8' });
            assert.equal(result.status, 0, result.stderr);
            for (const name of ['LICENSE', 'THIRD_PARTY_NOTICES_MACOS.md']) {
                assert.equal(await readFile(join(output, name), 'utf8'), await readFile(join(repo, name), 'utf8'));
            }
            assert.equal(await readFile(join(output, 'icon.icns'), 'utf8'), 'icon');
        } finally {
            await rm(temp, { recursive: true, force: true });
        }
    });
}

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
            await copyFile(fileURLToPath(new URL('../sync-cargo-version.sh', import.meta.url)), join(repo, 'sync-cargo-version.sh'));
            await mkdir(join(repo, 'scripts'));
            await copyFile(fileURLToPath(new URL('../scripts/sync-cargo-version.rs', import.meta.url)), join(repo, 'scripts', 'sync-cargo-version.rs'));
            await mkdir(join(repo, 'src'));
            await copyFile(fileURLToPath(new URL('../src/version.rs', import.meta.url)), join(repo, 'src', 'version.rs'));
            const noticeFile = `THIRD_PARTY_NOTICES_${platform.toUpperCase()}.md`;
            await copyFile(fileURLToPath(new URL(`../${noticeFile}`, import.meta.url)), join(repo, noticeFile));
            await copyFile(fileURLToPath(new URL('../LICENSE', import.meta.url)), join(repo, 'LICENSE'));
            if (platform === 'macos') {
                await mkdir(join(repo, 'assets'));
                await copyFile(fileURLToPath(new URL('../assets/icon.icns', import.meta.url)), join(repo, 'assets', 'icon.icns'));
                await writeFile(join(repo, 'Cargo.toml'), 'version = "1.0.0"\n');
            }
            for (const [name, content] of Object.entries({
                uname: 'printf "%s\\n" "$TEST_OS"',
                rustc: `if [ "$1" = "-vV" ]; then
    printf "rustc test\\nhost: %s\\n" "$TEST_HOST"
else
    while [ "$#" -gt 0 ]; do
        if [ "$1" = "-o" ]; then output=$2; shift 2; else shift; fi
    done
    printf '%s\\n' '#!/bin/sh' 'printf "sync\\\\n" >> "$TEST_ORDER"' > "$output"
    chmod +x "$output"
fi`,
                cargo: `printf '%s\\n' "$@" > "$TEST_ARGS"
printf '%s\\n' cargo >> "$TEST_ORDER"
if [ "\${TEST_FAIL:-0}" = 1 ]; then exit 7; fi
mkdir -p "$(dirname "$TEST_BINARY")"
printf 'new executable' > "$TEST_BINARY"`,
                codesign: ':',
            })) {
                const path = join(bin, name);
                await writeFile(path, `#!/bin/sh\nset -eu\n${content}\n`);
                await chmod(path, 0o755);
            }
            const output = platform === 'macos'
                ? join(repo, 'dist', platform, 'Cash Flow.app', 'Contents', 'MacOS', 'cash-flow')
                : join(repo, 'dist', platform, 'cash-flow');
            const args = join(temp, 'cargo-args');
            const order = join(temp, 'build-order');
            const env = {
                ...process.env, PATH: `${bin}${delimiter}${process.env.PATH}`, TEST_OS: os,
                TEST_HOST: host, TEST_ARGS: args, TEST_ORDER: order,
                TEST_BIN: bin, MACOS_ARCH: 'host',
                TEST_BINARY: join(repo, 'target', host, 'release', 'cash-flow'),
            };
            const shellArgs = process.platform === 'win32'
                ? ['-c', `PATH="$(cygpath -u "$TEST_BIN"):$PATH"; export PATH
TEST_ARGS=$(cygpath -u "$TEST_ARGS")
TEST_ORDER=$(cygpath -u "$TEST_ORDER")
TEST_BINARY=$(cygpath -u "$TEST_BINARY")
export TEST_ARGS TEST_ORDER TEST_BINARY
exec sh "$(cygpath -u "$1")"`, 'test', join(repo, 'build.sh')]
                : [join(repo, 'build.sh')];
            const run = (extra = {}) => spawnSync('sh', shellArgs, { cwd: temp, env: { ...env, ...extra }, encoding: 'utf8' });
            let result = run();
            assert.equal(result.status, 0, result.stderr);
            assert.equal(await readFile(output, 'utf8'), 'new executable');
            if (platform === 'macos') {
                const contents = join(repo, 'dist', platform, 'Cash Flow.app', 'Contents');
                assert.deepEqual(await readFile(join(contents, 'Resources', 'icon.icns')), await readFile(join(repo, 'assets', 'icon.icns')));
                assert.match(await readFile(join(contents, 'Info.plist'), 'utf8'), /<key>CFBundleIconFile<\/key><string>icon\.icns<\/string>/);
                for (const name of ['LICENSE', noticeFile]) {
                    assert.equal(await readFile(join(contents, 'Resources', name), 'utf8'), await readFile(join(repo, name), 'utf8'));
                }
            }
            assert.equal(
                await readFile(join(repo, 'dist', platform, 'LICENSE'), 'utf8'),
                await readFile(fileURLToPath(new URL('../LICENSE', import.meta.url)), 'utf8'),
            );
            assert.equal(
                await readFile(join(repo, 'dist', platform, noticeFile), 'utf8'),
                await readFile(fileURLToPath(new URL(`../${noticeFile}`, import.meta.url)), 'utf8'),
            );
            assert.equal(await readFile(order, 'utf8'), 'sync\ncargo\n');
            const cargoArgs = (await readFile(args, 'utf8')).trimEnd().split('\n');
            assert.deepEqual(cargoArgs.slice(0, -1), [
                'build', '--release', '--bin', 'cash-flow', '--no-default-features',
                '--target', host, '--target-dir',
            ]);
            assert.ok(cargoArgs.at(-1).includes(basename(temp)));
            assert.match(cargoArgs.at(-1), /project with spaces[/\\]target$/);
            await writeFile(output, 'existing executable');
            await writeFile(order, '');
            result = run({ TEST_FAIL: '1' });
            assert.notEqual(result.status, 0);
            assert.equal(await readFile(order, 'utf8'), 'sync\ncargo\n');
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

test('macOS build selects architectures and preserves outputs when a build fails', async () => {
    const temp = await mkdtemp(join(tmpdir(), 'cash-flow-macos-arch-test-'));
    const repo = join(temp, 'project with spaces');
    const bin = join(temp, 'bin');
    try {
        await mkdir(repo);
        await mkdir(bin);
        for (const name of ['build-macos.sh', 'LICENSE', 'THIRD_PARTY_NOTICES_MACOS.md']) {
            await copyFile(fileURLToPath(new URL(`../${name}`, import.meta.url)), join(repo, name));
        }
        await writeFile(join(repo, 'sync-cargo-version.sh'), 'exit 0\n');
        await writeFile(join(repo, 'Cargo.toml'), 'version = "1.0.0"\n');
        await mkdir(join(repo, 'assets'));
        await copyFile(fileURLToPath(new URL('../assets/icon.icns', import.meta.url)), join(repo, 'assets', 'icon.icns'));
        for (const [name, content] of Object.entries({
            uname: 'echo Darwin',
            rustc: 'printf "host: aarch64-apple-darwin\\n"',
            cargo: `while [ "$#" -gt 0 ]; do
    case "$1" in
    --target) target=$2; shift 2 ;;
    --target-dir) target_dir=$2; shift 2 ;;
    *) shift ;;
    esac
done
printf '%s\\n' "$target" >> "$TEST_LOG"
if [ "\${TEST_FAIL_TARGET:-}" = "$target" ]; then exit 7; fi
mkdir -p "$target_dir/$target/release"
printf '%s' "$target" > "$target_dir/$target/release/cash-flow"`,
            codesign: 'if [ "${TEST_FAIL_SIGN:-0}" = 1 ]; then exit 7; fi',
        })) {
            await writeFile(join(bin, name), `#!/bin/sh\nset -eu\n${content}\n`);
            await chmod(join(bin, name), 0o755);
        }
        const log = join(temp, 'targets');
        const env = { ...process.env, PATH: `${bin}${delimiter}${process.env.PATH}`, TEST_BIN: bin, TEST_LOG: log };
        const shellArgs = process.platform === 'win32'
            ? ['-c', `PATH="$(cygpath -u "$TEST_BIN"):$PATH"; export PATH
TEST_LOG=$(cygpath -u "$TEST_LOG"); export TEST_LOG
exec sh "$(cygpath -u "$1")"`, 'test', join(repo, 'build-macos.sh')]
            : [join(repo, 'build-macos.sh')];
        const run = (extra) => spawnSync('sh', shellArgs, { cwd: temp, env: { ...env, ...extra }, encoding: 'utf8' });
        const output = (arch) => join(repo, 'dist', 'macos', `Cash Flow${arch ? `-${arch}` : ''}.app`, 'Contents', 'MacOS', 'cash-flow');
        let result = run({ MACOS_ARCH: undefined });
        assert.equal(result.status, 0, result.stderr);
        assert.equal(await readFile(output(''), 'utf8'), 'aarch64-apple-darwin');
        for (const [selection, arch, target] of [
            ['x86', 'x86_64', 'x86_64-apple-darwin'],
            ['x86_64', 'x86_64', 'x86_64-apple-darwin'],
            ['arm64', 'arm64', 'aarch64-apple-darwin'],
            ['aarch64', 'arm64', 'aarch64-apple-darwin'],
        ]) {
            const result = run({ MACOS_ARCH: selection });
            assert.equal(result.status, 0, result.stderr);
            assert.equal(await readFile(output(arch), 'utf8'), target);
        }
        await writeFile(log, '');
        result = run({ MACOS_ARCH: 'all' });
        assert.equal(result.status, 0, result.stderr);
        assert.equal(await readFile(log, 'utf8'), 'x86_64-apple-darwin\naarch64-apple-darwin\n');
        assert.equal(await readFile(output('x86_64'), 'utf8'), 'x86_64-apple-darwin');
        assert.equal(await readFile(output('arm64'), 'utf8'), 'aarch64-apple-darwin');

        await writeFile(output('x86_64'), 'existing x86');
        await writeFile(output('arm64'), 'existing arm');
        result = run({ MACOS_ARCH: 'all', TEST_FAIL_TARGET: 'aarch64-apple-darwin' });
        assert.notEqual(result.status, 0);
        assert.equal(await readFile(output('x86_64'), 'utf8'), 'existing x86');
        assert.equal(await readFile(output('arm64'), 'utf8'), 'existing arm');
        result = run({ MACOS_ARCH: 'all', TEST_FAIL_SIGN: '1' });
        assert.notEqual(result.status, 0);
        assert.equal(await readFile(output('x86_64'), 'utf8'), 'existing x86');
        assert.equal(await readFile(output('arm64'), 'utf8'), 'existing arm');
        await writeFile(log, '');
        result = run({ MACOS_ARCH: 'invalid' });
        assert.notEqual(result.status, 0);
        assert.match(result.stderr, /Invalid MACOS_ARCH/);
        assert.equal(await readFile(log, 'utf8'), '');
    } finally {
        await rm(temp, { recursive: true, force: true });
    }
});
