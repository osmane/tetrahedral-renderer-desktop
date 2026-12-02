// Document checks (CLAUDE.md "Belge ilkeleri"): size budgets (item 7), relative links that resolve, indexes that list
// exactly the files that exist (docs/mimari/README.md, docs/kararlar/README.md, GOREVLER.md, arsiv/DIZIN.md, the map
// in docs/README.md), counters ahead of every used number, and no other document in the root (item 9; README.md is its exception, K139). Adapted from
// the source project's tools/test/belgeler.test.js. Node is used only for this file:
// node --test tools/test/belgeler.test.mjs

import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const KB = 1024;

const rel = file => path.relative(ROOT, file).split(path.sep).join('/');
const read = file => fs.readFileSync(path.join(ROOT, file), 'utf8');

// Files under dir (repository-relative), recursively; [] if dir does not exist.
function listFiles(dir) {
    const full = path.join(ROOT, dir);
    if (!fs.existsSync(full)) return [];
    return fs.readdirSync(full, { recursive: true, withFileTypes: true })
        .filter(e => e.isFile())
        .map(e => rel(path.join(e.parentPath, e.name)))
        .sort();
}

// Targets of markdown links [text](target) in text.
function linkTargets(text) {
    return [...text.matchAll(/\[(?:[^\]\\]|\\.)*\]\(([^)\s]+)(?:\s+"[^"]*")?\)/g)].map(m => m[1]);
}

const isExternal = target => /^[a-z][a-z0-9+.-]*:/i.test(target) || target.startsWith('#');

// The relative link targets of a file, without their fragments.
const localLinks = file => linkTargets(read(file)).filter(t => !isExternal(t)).map(t => t.split('#')[0]);

function lineCount(text) {
    const lines = text.split(/\r?\n/);
    return text.endsWith('\n') ? lines.length - 1 : lines.length;
}

// Number n of a counter line such as "karar **K14**" in GOREVLER.md.
function counter(kind, prefix) {
    const match = read('GOREVLER.md').match(new RegExp(`${kind} \\*\\*${prefix}(\\d+)\\*\\*`));
    assert.ok(match, `GOREVLER.md has no counter for ${kind}`);
    return Number(match[1]);
}

const ROOT_DOCUMENTS = ['CLAUDE.md', 'GOREVLER.md', 'README.md'];

// The task lists: the general and Faz 3 one, and the tet mesh track's (K61). The counters are in GOREVLER.md.
const TASK_LISTS = ['GOREVLER.md', 'docs/tet-agi.md'];

const markdownFiles = () => [...ROOT_DOCUMENTS, ...listFiles('docs'), ...listFiles('arsiv')].filter(f => f.endsWith('.md'));

test('size budgets', () => {
    const over = [];
    const claudeLines = lineCount(read('CLAUDE.md'));
    if (claudeLines > 150) over.push(`CLAUDE.md: ${claudeLines} lines > 150`);
    const tasksSize = Buffer.byteLength(read('GOREVLER.md'));
    if (tasksSize > 16 * KB) over.push(`GOREVLER.md: ${tasksSize} B > 16 KB`);
    for (const file of listFiles('docs')) {
        const limit = /^docs\/(gorevler|bulgular)\//.test(file) ? 24 * KB : 40 * KB;
        const size = fs.statSync(path.join(ROOT, file)).size;
        if (size > limit) over.push(`${file}: ${size} B > ${limit / KB} KB`);
    }
    assert.deepEqual(over, [], 'split or shorten the file; the budget is not relaxed');
});

test('relative links resolve', () => {
    const broken = [];
    for (const file of markdownFiles()) {
        for (const target of linkTargets(read(file))) {
            if (isExternal(target)) continue;
            const targetPath = decodeURIComponent(target.split('#')[0]);
            const resolved = path.resolve(path.dirname(path.join(ROOT, file)), targetPath);
            if (!fs.existsSync(resolved)) broken.push(`${file} -> ${target}`);
        }
    }
    assert.deepEqual(broken, []);
});

test('the root holds no other document', () => {
    const present = fs.readdirSync(ROOT, { withFileTypes: true }).filter(e => e.isFile() && e.name.endsWith('.md')).map(e => e.name).sort();
    assert.deepEqual(present, ROOT_DOCUMENTS, 'a new document goes under docs/ and into the map of docs/README.md');
});

test('docs/README.md maps every document of docs/ and docs/mimari/', () => {
    const mapped = new Set(localLinks('docs/README.md'));
    const present = listFiles('docs')
        .map(f => f.slice('docs/'.length))
        .filter(f => f !== 'README.md' && (!f.includes('/') || f.startsWith('mimari/')));
    assert.deepEqual(present.filter(f => !mapped.has(f)), [], 'documents missing from the map');
});

test('docs/mimari/README.md lists exactly the architecture documents', () => {
    const listed = new Set(localLinks('docs/mimari/README.md'));
    const present = new Set(listFiles('docs/mimari').filter(f => f !== 'docs/mimari/README.md').map(f => path.basename(f)));
    assert.deepEqual([...present].filter(f => !listed.has(f)), [], 'documents missing from the index');
    assert.deepEqual([...listed].filter(f => !present.has(f)), [], 'index rows without a document');
});

test('docs/kararlar/README.md lists every decision and the counter is next', () => {
    const files = listFiles('docs/kararlar').map(f => path.basename(f)).filter(f => /^K\d+\.md$/.test(f));
    const listed = linkTargets(read('docs/kararlar/README.md')).filter(t => /^K\d+\.md$/.test(t));
    assert.deepEqual([...listed].sort(), [...files].sort(), 'decision files and index rows differ');
    const numbers = files.map(f => Number(f.slice(1, -3))).sort((a, b) => a - b);
    assert.deepEqual(numbers, numbers.map((_, i) => i + 1), 'decision numbers must be contiguous from K1');
    assert.equal(counter('karar', 'K'), numbers.length + 1, 'GOREVLER.md decision counter');
});

test('GOREVLER.md and docs/tet-agi.md list exactly the task and finding files', () => {
    const text = TASK_LISTS.map(read).join('\n');
    for (const dir of ['docs/gorevler', 'docs/bulgular']) {
        const referenced = new Set([...text.matchAll(new RegExp('`(' + dir + '/[\\w.-]+\\.md)`', 'g'))].map(m => m[1]));
        const present = new Set(listFiles(dir));
        assert.deepEqual([...present].filter(f => !referenced.has(f)), [], `${dir} files missing from the task lists`);
        assert.deepEqual([...referenced].filter(f => !present.has(f)), [], `task list rows without a file in ${dir}`);
    }
});

test('arsiv/DIZIN.md lists exactly the archived records', () => {
    // The archive opens with the first closed task.
    if (!fs.existsSync(path.join(ROOT, 'arsiv'))) return;
    const present = listFiles('arsiv').map(f => f.slice('arsiv/'.length)).filter(f => f !== 'DIZIN.md');
    const listed = new Set(localLinks('arsiv/DIZIN.md'));
    assert.deepEqual(present.filter(f => !listed.has(f)), [], 'records missing from the index');
    assert.deepEqual([...listed].filter(f => !present.includes(f)), [], 'index rows without a record');
});

test('finding and question counters are ahead of every used number', () => {
    const nextFinding = counter('bulgu', 'B-');
    for (const file of [...listFiles('docs/bulgular'), ...listFiles('arsiv/bulgular')]) {
        const n = Number(path.basename(file).match(/^B-(\d+)\.md$/)?.[1]);
        assert.ok(n < nextFinding, `${file}: finding number not below the counter B-${nextFinding}`);
    }
    const nextQuestion = counter('soru', 'S');
    const open = TASK_LISTS.map(file => read(file).split('## Açık sorular')[1] ?? '').join('\n');
    for (const [, n] of open.matchAll(/^- S(\d+):/gm)) {
        assert.ok(Number(n) < nextQuestion, `S${n}: question number not below the counter S${nextQuestion}`);
    }
});
