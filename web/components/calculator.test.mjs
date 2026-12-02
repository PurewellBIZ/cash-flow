import { strict as assert } from 'node:assert';
import { test } from 'node:test';
import { readFile } from 'node:fs/promises';
import { createContext, SourceTextModule, SyntheticModule } from 'node:vm';
import { calculate, format, fraction, groupDigits, parsePastedNumber } from './calculator-math.mjs';

test('system and unknown calculator settings open the system calculator', async () => {
    let mode;
    const messages = [];
    const context = createContext({ window: { ipc: { postMessage: (value) => messages.push(value) } } });
    const lib = new SourceTextModule(await readFile(new URL('../lib.js', import.meta.url), 'utf8'), { context });
    await lib.link(() => new SyntheticModule(['openCalculator'], function () {
        this.setExport('openCalculator', () => {});
    }, { context }));
    await lib.evaluate();
    const source = await readFile(new URL('./calculator.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source, { context });
    await module.link((specifier) => {
        const exports = specifier === '../lib.js'
            ? { api: async () => ({ calculator_mode: mode }), calculatorMode: lib.namespace.calculatorMode,
                loadTemplates: async () => { throw Error('내장 계산기 로드'); }, cloneTemplate() {} }
            : specifier === './modal.js' ? { createModal() {} }
                : { calculate, format, fraction, groupDigits, parsePastedNumber };
        return new SyntheticModule(Object.keys(exports), function () {
            for (const [name, value] of Object.entries(exports)) this.setExport(name, value);
        }, { context });
    });
    await module.evaluate();
    const trigger = { isConnected: true };
    for (mode of ['system', 'windows', 'invalid', '', null, undefined]) {
        await module.namespace.openCalculator(trigger);
    }
    assert.deepEqual(messages, Array(6).fill('open-calculator'));
    mode = 'component';
    await assert.rejects(module.namespace.openCalculator(trigger), /내장 계산기 로드/);
    context.window.ipc = null;
    mode = 'system';
    await assert.rejects(module.namespace.openCalculator(trigger), /시스템 계산기/);
});

test('calculates decimals and large amounts exactly', () => {
    assert.equal(format(calculate(fraction('0.1'), fraction('0.2'), '+')), '0.3');
    assert.equal(format(calculate(fraction('9223372036854775807'), fraction('1'), '+')), '9223372036854775808');
    assert.equal(format(calculate(fraction('2'), fraction('5'), '-')), '-3');
    assert.equal(format(calculate(fraction('1.5'), fraction('2'), '*')), '3');
});

test('retains exact divisions and identifies truncated display', () => {
    const third = calculate(fraction('1'), fraction('3'), '/');
    assert.equal(format(third), '0.333333333333…');
    assert.equal(format(calculate(third, fraction('3'), '*')), '1');
    assert.throws(() => calculate(fraction('1'), fraction('0'), '/'), /0으로/);
});

test('groups only integer digits without changing decimal input or precision', () => {
    assert.equal(groupDigits('9223372036854775807'), '9,223,372,036,854,775,807');
    assert.equal(groupDigits('-1234567.123456…'), '-1,234,567.123456…');
    assert.equal(groupDigits('1000.'), '1,000.');
    assert.equal(groupDigits('0.001'), '0.001');
});

test('parses pasted numbers without guessing ambiguous formats', () => {
    assert.equal(parsePastedNumber('  1,000.000  '), '1000.000');
    assert.equal(parsePastedNumber('−₩１,２３４.５００'), '-1234.500');
    assert.equal(parsePastedNumber('(1,000원)'), '-1000');
    assert.equal(parsePastedNumber('+.5'), '0.5');
    assert.equal(parsePastedNumber('0001000'), '1000');
    assert.throws(() => parsePastedNumber('1,23'), /숫자/);
    assert.throws(() => parsePastedNumber('1.000,00'), /숫자/);
    assert.throws(() => parsePastedNumber('1,000 + 2'), /숫자/);
    assert.throws(() => parsePastedNumber('1'.repeat(31)), /30자리/);
});
