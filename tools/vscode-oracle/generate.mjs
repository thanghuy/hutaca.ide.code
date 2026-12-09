// Produces crates/text/tests/fixtures/piece_tree.json: edits on text buffers and what VS Code's own piece tree
// returns after them. The Rust tests replay the edits and compare. Then text_model.json (text-model.mjs).
//
//   npm install
//   node generate.mjs --vscode /path/to/vscode      (a checkout of the commit in VSCODE_COMMIT)
//
// Offsets and columns in the file are VS Code's: UTF-16 code units, lines and columns 1-based.

import * as esbuild from 'esbuild';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { extractCases } from './extract.mjs';
import { generateTextModel } from './text-model.mjs';
import { generateCursor } from './cursor.mjs';
import { generateDecorations } from './decorations.mjs';
import { generateDiff } from './diff.mjs';
import { generateSearch } from './search.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const args = process.argv.slice(2);
const arg = (name, fallback) => {
	const i = args.indexOf(name);
	return i >= 0 ? args[i + 1] : fallback;
};
const vscode = arg('--vscode', process.env.VSCODE_SRC);
if (!vscode) {
	console.error('usage: node generate.mjs --vscode <path to a VS Code checkout>');
	process.exit(2);
}
const out = arg('--out', join(here, '../../crates/text/tests/fixtures/piece_tree.json'));
const pinned = readFileSync(join(here, 'VSCODE_COMMIT'), 'utf8').trim();
let commit = 'unknown';
try {
	commit = execFileSync('git', ['-C', vscode, 'rev-parse', 'HEAD'], { encoding: 'utf8' }).trim();
} catch { /* not a git checkout */ }
if (commit !== pinned) {
	console.error(`warning: ${vscode} is at ${commit}, VSCODE_COMMIT pins ${pinned}`);
}

// VS Code's piece tree, bundled from its sources.
const dir = mkdtempSync(join(tmpdir(), 'vscode-oracle-'));
const bundle = join(dir, 'pieceTree.mjs');
await esbuild.build({
	entryPoints: [join(vscode, 'src/vs/editor/common/model/pieceTreeTextBuffer/pieceTreeTextBufferBuilder.ts')],
	bundle: true,
	format: 'esm',
	platform: 'node',
	outfile: bundle,
	logLevel: 'warning',
	tsconfigRaw: { compilerOptions: { experimentalDecorators: true } },
});
const { PieceTreeTextBufferBuilder } = await import(pathToFileURL(bundle).href);
const DEFAULT_EOL_LF = 1;

function build(chunks, normalizeEol) {
	const b = new PieceTreeTextBufferBuilder();
	for (const c of chunks) {
		b.acceptChunk(c);
	}
	return b.finish(normalizeEol).create(DEFAULT_EOL_LF).textBuffer;
}

const isLowSurrogate = (s, i) => i > 0 && i < s.length && s.charCodeAt(i) >= 0xdc00 && s.charCodeAt(i) <= 0xdfff;

/** Line starts of `text` worked out from the string alone: after each \r\n, \r or \n. */
function modelStarts(text) {
	const starts = [0];
	for (const m of text.matchAll(/\r\n|\r|\n/g)) {
		starts.push(m.index + m[0].length);
	}
	return starts;
}

/** Answers where VS Code disagrees with the string itself: its bugs. The fixture keeps the right answer. */
const disagreements = [];

/**
 * What the piece tree answers about its content. Every answer is also worked out from the plain string; where
 * VS Code's differs, the string's goes in the fixture and VS Code's is listed in `vscode_bugs`.
 */
function state(pt, extraOffsets = [], where = '') {
	const text = pt.getLinesRawContent();
	const model = modelStarts(text);
	const bugs = [];
	const pick = (what, vscode, expected) => {
		if (JSON.stringify(vscode) !== JSON.stringify(expected)) {
			bugs.push({ what, vscode, expected });
		}
		return expected;
	};
	const lineCount = pick('line count', pt.getLineCount(), model.length);
	const lines = [];
	const starts = [];
	for (let i = 1; i <= lineCount; i++) {
		const end = i < model.length ? model[i] : text.length;
		const line = text.slice(model[i - 1], end).replace(/\r\n$|\r$|\n$/, '');
		lines.push(pick(`line ${i}`, pt.getLineContent(i), line));
		starts.push(pick(`start of line ${i}`, pt.getOffsetAt(i, 1), model[i - 1]));
	}
	const offsets = new Set([0, text.length, ...extraOffsets]);
	for (const s of starts) {
		offsets.add(s);
		offsets.add(s - 1); // between \r and \n too, as VS Code's own tests check
	}
	const positions = [...offsets]
		.filter((o) => o >= 0 && o <= text.length && !isLowSurrogate(text, o))
		.sort((a, b) => a - b)
		.map((o) => {
			const p = pt.getPositionAt(o);
			let line = 0;
			while (line + 1 < model.length && model[line + 1] <= o) {
				line++;
			}
			const [l, c] = pick(`position of ${o}`, [p.lineNumber, p.column], [line + 1, o - model[line] + 1]);
			return [o, l, c];
		});
	const slices = [];
	for (let i = 0; i + 1 < positions.length; i += 2) {
		const [a, al, ac] = positions[i];
		const [b, bl, bc] = positions[Math.min(positions.length - 1, i + 3)];
		const range = { startLineNumber: al, startColumn: ac, endLineNumber: bl, endColumn: bc };
		slices.push([a, b, pick(`text in ${a}..${b}`, pt.getValueInRange(range), text.slice(a, b))]);
	}
	if (bugs.length) {
		disagreements.push({ where, bugs });
	}
	return { text, line_count: lineCount, lines, line_starts: starts, positions, slices, ...(bugs.length ? { vscode_bugs: bugs } : {}) };
}

function apply(pt, op) {
	if (op.insert) {
		pt.insert(op.insert[0], op.insert[1]);
	} else {
		pt.delete(op.delete[0], op.delete[1]);
	}
}

// 1. VS Code's own tests, turned into data.
const testFile = 'src/vs/editor/test/common/model/pieceTreeTextBuffer/pieceTreeTextBuffer.test.ts';
const { cases: extracted, skipped } = extractCases(readFileSync(join(vscode, testFile), 'utf8'), 'pieceTreeTextBuffer.test.ts');
const cases = [];
for (const c of extracted) {
	const pt = build(c.chunks, c.normalize_eol).getPieceTree();
	const checks = [{ after: 0, ...state(pt, [], c.name) }];
	c.ops.forEach((op, i) => {
		apply(pt, op);
		checks.push({ after: i + 1, ...state(pt, [], `${c.name}, after ${i + 1} edits`) });
	});
	cases.push({ ...c, checks });
}

// 2. Random edits, seeded so the file only changes when VS Code's answers do.
function rng(seed) {
	let a = seed >>> 0;
	return () => {
		a = (a + 0x6d2b79f5) >>> 0;
		let t = a;
		t = Math.imul(t ^ (t >>> 15), t | 1);
		t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
		return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
	};
}
const alphabets = [
	['a', 'b', '\r', '\n', '\r\n'], // line endings of every kind, split and joined
	['a', 'b', 'c', 'x', ' ', '\t', '\r', '\n'],
	['a', 'é', '中', '😀', '\r', '\n'], // 1, 2, 3 and 4 UTF-8 bytes; the emoji is 2 UTF-16 units
];
for (let seed = 1; seed <= 36; seed++) {
	const r = rng(seed);
	const int = (n) => Math.floor(r() * n);
	const alphabet = alphabets[seed % alphabets.length];
	const str = (max) => Array.from({ length: 1 + int(max) }, () => alphabet[int(alphabet.length)]).join('');
	const chunks = Array.from({ length: int(4) }, () => str(12));
	if (seed % 5 === 0) {
		chunks.push('x\r', '\ny'); // \r\n across two chunks
	}
	const normalize = seed % 4 === 0;
	// A chunk that is a lone \r trips VS Code's builder (it drops or doubles the kept-back \r): note it, and
	// give the chunk a letter so the case tests edits rather than that bug.
	if (build(chunks, false).getPieceTree().getLinesRawContent() !== chunks.join('')) {
		disagreements.push({ where: `random seed ${seed}, building ${JSON.stringify(chunks)}`, bugs: [{ what: 'text', vscode: build(chunks, false).getPieceTree().getLinesRawContent(), expected: chunks.join('') }] });
		chunks.forEach((c, i) => { if (c === '\r') { chunks[i] = '\ra'; } });
	}
	const pt = build(chunks, normalize).getPieceTree();
	let text = pt.getLinesRawContent();
	const at = (i) => (isLowSurrogate(text, i) ? i - 1 : i);
	const ops = [];
	const checks = [{ after: 0, ...state(pt, [], `random seed ${seed}`) }];
	for (let i = 0; i < 120; i++) {
		let op;
		if (text.length === 0 || r() < 0.6) {
			op = { insert: [at(int(text.length + 1)), str(8)] };
		} else {
			const start = at(int(text.length));
			const end = at(Math.min(text.length, start + int(10)));
			op = { delete: [start, end - start] };
		}
		apply(pt, op);
		ops.push(op);
		text = pt.getLinesRawContent();
		if ((i + 1) % 20 === 0) {
			checks.push({ after: i + 1, ...state(pt, [int(text.length + 1)], `random seed ${seed}, after ${i + 1} edits`) });
		}
	}
	cases.push({ name: `random seed ${seed}`, chunks, normalize_eol: normalize, ops, checks });
}

// 3. Building a buffer: BOM, line endings, normalization.
const builderInputs = [
	[''], ['abc'], ['ab', 'c'], ['﻿abc'], ['﻿', 'abc'], ['a', '﻿b'],
	['a\nb\nc'], ['a\r\nb\r\nc'], ['a\rb\rc'], ['a\r\nb\nc'], ['a\r\nb\r\nc\n'], ['a\r', '\nb'], ['a\r', 'b'],
	['\n'], ['\r\n'], ['a\r'], ['\r', '\n'], ['x y'], ['😀\r', '\n😀'],
	// Not ['\r'] alone: VS Code doubles it into "\r\r" (its builder adds the held-back \r twice).
];
const builder = [];
for (const chunks of builderInputs) {
	for (const normalize of [true, false]) {
		const tb = build(chunks, normalize);
		const pt = tb.getPieceTree();
		builder.push({ chunks, normalize_eol: normalize, bom: tb.getBOM() !== '', eol: tb.getEOL(), text: pt.getLinesRawContent(), line_count: pt.getLineCount() });
	}
}

const lines = [
	'{',
	`"vscode_commit": ${JSON.stringify(commit)},`,
	`"generated_by": "tools/vscode-oracle/generate.mjs",`,
	`"skipped_tests": ${JSON.stringify(skipped)},`,
	`"vscode_bugs": ${JSON.stringify(disagreements)},`,
	'"builder": [',
	builder.map((b) => JSON.stringify(b)).join(',\n'),
	'],',
	'"cases": [',
	cases.map((c) => JSON.stringify(c)).join(',\n'),
	']',
	'}',
];
mkdirSync(dirname(out), { recursive: true });
writeFileSync(out, lines.join('\n') + '\n');
console.log(`${extracted.length} tests from VS Code (${skipped.length} skipped), ${cases.length - extracted.length} random, ${builder.length} builder cases → ${out}`);
for (const d of disagreements) {
	console.log(`VS Code disagrees with its own text: ${d.where}: ${d.bugs.map((b) => `${b.what} ${JSON.stringify(b.vscode)}, should be ${JSON.stringify(b.expected)}`).join('; ')}`);
}

await generateTextModel({ vscode, commit, dir, out: join(dirname(out), 'text_model.json') });
await generateDecorations({ vscode, commit, dir, out: join(dirname(out), 'decorations.json') });
await generateDiff({ vscode, commit, dir, out: join(dirname(out), 'diff.json') });
await generateSearch({ vscode, commit, dir, out: join(dirname(out), 'search.json') });
await generateCursor({ vscode, commit, dir, out: join(dirname(out), 'cursor.json') });
