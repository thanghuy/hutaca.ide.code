// Produces crates/text/tests/fixtures/text_model.json: groups of edits, the compression of undo steps, and undo /
// redo sequences, with what VS Code's own TextModel answers. Called by generate.mjs.
//
// 1. VS Code's tests are run, not parsed: editableTextModel*.test.ts and textChange.test.ts are bundled with
//    their helpers swapped for recorders, so every testApplyEditsWithSyncedModels(...) and every
//    compressConsecutiveTextChanges(...) call is captured with its inputs.
// 2. The captured inputs and seeded random ones are replayed on VS Code's TextModel.
// 3. Every answer is also worked out on a plain string. Where VS Code's differs, the fixture keeps the string's
//    and `vscode_bugs` says what VS Code answered.
//
// Offsets in the file are VS Code's: UTF-16 code units, from 0.

import * as esbuild from 'esbuild';
import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { pathToFileURL } from 'node:url';

const LF = 0;
const CRLF = 1;

/** esbuild plugin: the test helpers VS Code's tests import, replaced by recorders. */
function recorders(vscode) {
	const textChange = join(vscode, 'src/vs/editor/common/core/textChange.ts');
	const modules = {
		utils: `
			export function testApplyEditsWithSyncedModels(original, edits, expected, inputEditsAreInvalid = false) {
				globalThis.__oracle.synced.push({
					name: globalThis.__oracle.current,
					original, expected, invalid: inputEditsAreInvalid,
					edits: edits.map((e) => ({ range: { ...e.range }, text: e.text })),
				});
			}
			export function assertSyncedModels() {
				globalThis.__oracle.skipped.add(globalThis.__oracle.current);
			}`,
		textChange: `
			import { TextChange, compressConsecutiveTextChanges as real } from ${JSON.stringify(textChange)};
			export { TextChange };
			const t = (c) => [c.oldPosition, c.oldText, c.newPosition, c.newText];
			export function compressConsecutiveTextChanges(prev, curr) {
				const result = real(prev, curr);
				globalThis.__oracle.compress.push({ name: globalThis.__oracle.current, prev: prev.map(t), curr: curr.map(t), result: result.map(t) });
				return result;
			}`,
	};
	return {
		name: 'recorders',
		setup(b) {
			b.onResolve({ filter: /editableTextModelTestUtils\.js$/ }, () => ({ path: 'utils', namespace: 'recorder' }));
			b.onResolve({ filter: /core\/textChange\.js$/ }, (a) =>
				a.importer.endsWith('textChange.test.ts') ? { path: 'textChange', namespace: 'recorder' } : undefined);
			b.onLoad({ filter: /.*/, namespace: 'recorder' }, (a) => ({ contents: modules[a.path], loader: 'js', resolveDir: vscode }));
		},
	};
}

/** esbuild plugin: VS Code's test services import sinon, which nothing here calls. */
const noSinon = {
	name: 'no-sinon',
	setup(b) {
		b.onResolve({ filter: /^sinon$/ }, () => ({ path: 'sinon', namespace: 'stub' }));
		b.onLoad({ filter: /.*/, namespace: 'stub' }, () => ({
			contents: 'const no = () => { throw new Error("sinon"); }; export const stub = no, spy = no, createStubInstance = no; export const restore = () => { }, mock = no; export default { stub, spy, createStubInstance, restore, mock };',
			loader: 'js',
		}));
	},
};

export async function bundle(dir, name, contents, vscode, plugins) {
	const outfile = join(dir, `${name}.mjs`);
	await esbuild.build({
		stdin: { contents, resolveDir: vscode, loader: 'ts' },
		bundle: true,
		format: 'esm',
		platform: 'node',
		outfile,
		logLevel: 'warning',
		tsconfigRaw: { compilerOptions: { experimentalDecorators: true } },
		plugins: [noSinon, ...plugins],
	});
	return import(pathToFileURL(outfile).href);
}

/** Runs mocha-style test files with `suite` / `test` as globals, recording what the recorders capture. */
async function runTests(dir, vscode, files) {
	const oracle = { current: '', synced: [], compress: [], skipped: new Set(), failed: [] };
	globalThis.__oracle = oracle;
	const suites = [];
	globalThis.suite = (name, fn) => {
		suites.push(name);
		fn();
		suites.pop();
	};
	globalThis.test = (name, fn) => {
		oracle.current = [...suites, name].join(' › ');
		try {
			fn();
		} catch (e) {
			// A test built on assertSyncedModels gets nothing from the recorder, so it may fail: it is skipped.
			if (!oracle.skipped.has(oracle.current)) {
				oracle.failed.push(`${oracle.current}: ${e.message}`);
			}
		}
	};
	for (const hook of ['setup', 'teardown', 'suiteSetup', 'suiteTeardown']) {
		globalThis[hook] = () => { };
	}
	const imports = files.map((f) => `import ${JSON.stringify('./' + f)};`).join('\n');
	await bundle(dir, 'tests', imports, vscode, [recorders(vscode)]);
	return oracle;
}

export function rng(seed) {
	let a = seed >>> 0;
	return () => {
		a = (a + 0x6d2b79f5) >>> 0;
		let t = a;
		t = Math.imul(t ^ (t >>> 15), t | 1);
		t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
		return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
	};
}

// ---- The plain-string answers -------------------------------------------------------------------------------

const eolStr = (eol) => (eol === CRLF ? '\r\n' : '\n');

/** Inserted text as VS Code's buffer stores it: line breaks made the buffer's, unless it uses only those. */
function normalizeInserted(text, eol) {
	const kinds = new Set((text.match(/\r\n|\r|\n/g) ?? []).map((m) => (m === '\r' ? 'cr' : m)));
	if (kinds.size === 0 || (kinds.size === 1 && kinds.has(eolStr(eol)))) {
		return text;
	}
	return text.replace(/\r\n|\r|\n/g, eolStr(eol));
}

/** `offset` is where a line's content ends (VS Code: the column is the line's max column). */
function atLineEnd(text, offset) {
	return offset === text.length || text[offset] === '\r' || (text[offset] === '\n' && text[offset - 1] !== '\r');
}

/**
 * A group of edits [start, end, text] on `text`, as VS Code's applyEdits should do it: the text after, and the
 * TextChange of each edit in the order of VS Code's inverse edits. Or { error } for overlapping ranges.
 */
function refApply(text, eol, edits) {
	const ops = edits.map(([start, end, t], index) => {
		if (eol === CRLF && t.endsWith('\r') && atLineEnd(text, end)) {
			t = t.slice(0, -1);
		}
		return { start, end, text: normalizeInserted(t, eol), index };
	});
	ops.sort((a, b) => a.end - b.end || a.start - b.start || a.index - b.index);
	let touching = false;
	for (let i = 0; i + 1 < ops.length; i++) {
		if (ops[i + 1].start < ops[i].end) {
			return { error: 'overlap' };
		}
		touching ||= ops[i + 1].start === ops[i].end;
	}
	let delta = 0;
	let changes = ops.map((op) => {
		const old = text.slice(op.start, op.end);
		const change = { index: op.index, c: [op.start, old, op.start + delta, op.text] };
		delta += op.text.length - old.length;
		return change;
	});
	if (!touching) {
		changes.sort((a, b) => a.index - b.index);
	}
	changes = changes.map((c) => c.c);
	let result = text;
	for (let i = ops.length - 1; i >= 0; i--) {
		result = result.slice(0, ops[i].start) + ops[i].text + result.slice(ops[i].end);
	}
	return { result, changes };
}

// ---- Random input -------------------------------------------------------------------------------------------

const alphabets = [
	['a', 'b', '\r', '\n', '\r\n'],
	['x', 'y', ' ', '\t', '\n', '\r\n'],
	['a', 'é', '中', '😀', '\r', '\n'], // 1 to 4 UTF-8 bytes; the emoji is 2 UTF-16 units
];

/** Offsets VS Code's positions can express: not inside a surrogate pair, not between \r and \n. */
export function boundaries(text) {
	const out = [];
	for (let i = 0; i <= text.length; i++) {
		const low = text.charCodeAt(i) >= 0xdc00 && text.charCodeAt(i) <= 0xdfff;
		if (!(low && i > 0) && !(text[i - 1] === '\r' && text[i] === '\n')) {
			out.push(i);
		}
	}
	return out;
}

/** Up to `max` edits that do not overlap (some touch, some insert at one place), shuffled; maybe one overlap. */
function randomEdits(r, text, str, max, allowOverlap) {
	const int = (n) => Math.floor(r() * n);
	const b = boundaries(text);
	const picks = Array.from({ length: 2 * (1 + int(max)) }, () => b[int(b.length)]).sort((x, y) => x - y);
	const edits = [];
	for (let i = 0; i + 1 < picks.length; i += 2) {
		const [start, end] = r() < 0.3 ? [picks[i], picks[i]] : [picks[i], picks[i + 1]];
		const t = r() < 0.25 ? '' : str(5) + (r() < 0.15 ? '\r' : '');
		edits.push([start, end, start === end && t === '' ? 'z' : t]);
		if (r() < 0.1) {
			edits.push([end, end, str(2)]); // touching, or a second insert at one place
		}
	}
	if (allowOverlap && edits.length && r() < 0.15) {
		const [s, e] = edits[int(edits.length)];
		const inner = b.filter((o) => o > s && o < e);
		if (inner.length) {
			edits.push([inner[0], e, 'overlap']);
		}
	}
	for (let i = edits.length - 1; i > 0; i--) {
		const j = int(i + 1);
		[edits[i], edits[j]] = [edits[j], edits[i]];
	}
	return edits;
}

// ---- The fixture --------------------------------------------------------------------------------------------

export async function generateTextModel({ vscode, commit, dir, out }) {
	const vs = await bundle(dir, 'textModel', `
		export { createTextModel } from './src/vs/editor/test/common/testTextModel.ts';
		export { Range } from './src/vs/editor/common/core/range.ts';
		export { TextChange, compressConsecutiveTextChanges } from './src/vs/editor/common/core/textChange.ts';
	`, vscode, []);
	const tests = await runTests(dir, vscode, [
		'src/vs/editor/test/common/model/editableTextModel.test.ts',
		'src/vs/editor/test/common/model/editableTextModelAuto.test.ts',
		'src/vs/editor/test/common/model/textChange.test.ts',
	]);
	if (tests.failed.length) {
		throw new Error(`VS Code's tests failed under the recorders:\n${tests.failed.join('\n')}`);
	}
	const bugs = [];
	const bug = (where, what, vscodeAnswer, expected) => bugs.push({ where, what, vscode: vscodeAnswer, expected });

	const model = (text, eol) => {
		const m = vs.createTextModel(text);
		if (eol !== undefined) {
			m.setEOL(eol);
		}
		return m;
	};
	const range = (m, start, end) => vs.Range.fromPositions(m.getPositionAt(start), m.getPositionAt(end));
	const tc = (c) => [c.oldPosition, c.oldText, c.newPosition, c.newText];

	/** One group of edits on VS Code and on the string. */
	function applyCase(name, m, edits, expectedByTest) {
		const text = m.getValue();
		const eol = m.getEOL() === '\n' ? LF : CRLF;
		const ref = refApply(text, eol, edits);
		const entry = { name, text, eol: eolStr(eol), edits };
		let inverse;
		try {
			inverse = m.applyEdits(edits.map(([s, e, t]) => ({ range: range(m, s, e), text: t })), true);
		} catch (e) {
			if (!ref.error) {
				throw new Error(`${name}: VS Code refused edits the string model takes: ${e.message}`);
			}
			return { ...entry, error: ref.error };
		}
		if (ref.error) {
			throw new Error(`${name}: VS Code took overlapping edits`);
		}
		if (expectedByTest !== undefined && ref.result !== expectedByTest) {
			throw new Error(`${name}: the string model gives ${JSON.stringify(ref.result)}, VS Code's test expects ${JSON.stringify(expectedByTest)}`);
		}
		if (m.getValue() !== ref.result) {
			bug(name, 'text after the edits', m.getValue(), ref.result);
		}
		// VS Code folds 1000 edits or more into one: same text, other changes.
		const changes = edits.length < 1000 ? inverse.map((op) => tc(op.textChange)) : null;
		if (changes && JSON.stringify(changes) !== JSON.stringify(ref.changes)) {
			bug(name, 'changes', changes, ref.changes);
		}
		m.applyEdits(inverse, true);
		if (m.getValue() !== text) {
			bug(name, 'text after applying the inverse edits', m.getValue(), text);
		}
		return { ...entry, result: ref.result, changes: ref.changes };
	}

	// 1. Groups of edits: VS Code's tests, then random ones.
	const apply = [];
	for (const t of tests.synced) {
		const m = model(t.original.join('\n'), LF);
		// Ranges as VS Code validates them (a column inside a surrogate pair moves), then as offsets.
		const edits = t.edits.map((e) => {
			const r = m.validateRange(new vs.Range(e.range.startLineNumber, e.range.startColumn, e.range.endLineNumber, e.range.endColumn));
			return [m.getOffsetAt(r.getStartPosition()), m.getOffsetAt(r.getEndPosition()), e.text ?? ''];
		});
		apply.push(applyCase(t.name, m, edits, t.expected.join('\n')));
	}
	const fromTests = apply.length;
	for (let seed = 1; seed <= 80; seed++) {
		const r = rng(1000 + seed);
		const int = (n) => Math.floor(r() * n);
		const alphabet = alphabets[seed % alphabets.length];
		const str = (max) => Array.from({ length: 1 + int(max) }, () => alphabet[int(alphabet.length)]).join('');
		const m = model(str(30), seed % 2 ? CRLF : LF);
		apply.push(applyCase(`random seed ${seed}`, m, randomEdits(r, m.getValue(), str, 6, true)));
	}

	// 2. Compressing two groups of changes into one undo step: VS Code's tests (ASCII only, so UTF-16 offsets
	//    are bytes and no text is needed to turn them into bytes), then random ones with their texts.
	const compress = [];
	for (const c of tests.compress) {
		const all = JSON.stringify([c.prev, c.curr, c.result]);
		if (!/^[\x20-\x7e]*$/.test(all)) {
			throw new Error(`${c.name}: not ASCII`);
		}
		compress.push({ name: c.name, texts: null, prev: c.prev, curr: c.curr, result: c.result });
	}
	const groupChanges = (text, edits) => {
		// edits as [offset in text, length, new text], sorted, not overlapping: the TextChange of each.
		let delta = 0;
		let after = text;
		const changes = edits.map(([offset, length, t]) => {
			const at = offset + delta;
			const c = new vs.TextChange(offset, after.substr(at, length), at, t);
			after = after.slice(0, at) + t + after.slice(at + length);
			delta += t.length - length;
			return c;
		});
		return { changes, after };
	};
	const randomGroup = (r, text, str) => {
		const int = (n) => Math.floor(r() * n);
		const b = boundaries(text);
		const edits = [];
		let max = b.length - 1;
		for (let n = 1 + int(4); n > 0 && max >= 0; n--) {
			const i = int(max + 1);
			const j = i + int(max - i + 1);
			edits.push([b[i], b[j] - b[i], r() < 0.2 ? '' : str(4)]);
			max = i - 1;
		}
		return edits.reverse();
	};
	for (let seed = 1; seed <= 120; seed++) {
		const r = rng(2000 + seed);
		const int = (n) => Math.floor(r() * n);
		const alphabet = alphabets[seed % alphabets.length];
		const str = (max) => Array.from({ length: int(max + 1) }, () => alphabet[int(alphabet.length)]).join('');
		const initial = str(14);
		const g1 = groupChanges(initial, randomGroup(r, initial, str));
		const g2 = groupChanges(g1.after, randomGroup(r, g1.after, str));
		const result = vs.compressConsecutiveTextChanges(g1.changes, g2.changes);
		// The compressed changes must take the first text to the last, and back.
		const redo = result.reduceRight((s, c) => s.slice(0, c.oldPosition) + c.newText + s.slice(c.oldPosition + c.oldText.length), initial);
		const undo = result.reduceRight((s, c) => s.slice(0, c.newPosition) + c.oldText + s.slice(c.newPosition + c.newText.length), g2.after);
		if (redo !== g2.after || undo !== initial) {
			bug(`compress seed ${seed}`, 'compressed changes', [redo, undo], [g2.after, initial]);
			continue;
		}
		compress.push({ name: `random seed ${seed}`, texts: [initial, g1.after, g2.after], prev: g1.changes.map(tc), curr: g2.changes.map(tc), result: result.map(tc) });
	}

	// 3. Undo and redo: random sequences of edit groups, undo stops, undo, redo, reopening and EOL changes. The
	//    string model keeps each undo step's text before and after, so every undo and redo is checked.
	const stacks = [];
	for (let seed = 1; seed <= 40; seed++) {
		const r = rng(3000 + seed);
		const int = (n) => Math.floor(r() * n);
		const alphabet = alphabets[seed % alphabets.length];
		const str = (max) => Array.from({ length: 1 + int(max) }, () => alphabet[int(alphabet.length)]).join('');
		const m = model(str(24));
		const name = `undo seed ${seed}`;
		const past = [];
		const future = [];
		const last = () => (future.length === 0 ? past[past.length - 1] : undefined);
		const state = () => ({
			text: m.getValue(),
			eol: m.getEOL(),
			version: m.getVersionId(),
			alt: m.getAlternativeVersionId(),
			can_undo: m.canUndo(),
			can_redo: m.canRedo(),
		});
		const steps = [];
		const initial = state();
		for (let i = 0; i < 60; i++) {
			const before = m.getValue();
			const roll = r();
			let step;
			let expected;
			if (roll < 0.45) {
				const edits = randomEdits(r, before, str, 3, false);
				m.pushEditOperations(null, edits.map(([s, e, t]) => ({ range: range(m, s, e), text: t })), () => null);
				step = { op: 'push', edits };
				expected = m.getValue(); // checked by the apply cases; here it feeds the undo steps
				if (last()?.open) {
					last().after = expected;
				} else {
					future.length = 0;
					past.push({ before, after: expected, open: true });
				}
			} else if (roll < 0.6) {
				m.pushStackElement();
				step = { op: 'stop' };
				if (last()) {
					last().open = false;
				}
			} else if (roll < 0.62) {
				m.popStackElement();
				step = { op: 'reopen' };
				if (last()) {
					last().open = true;
				}
			} else if (roll < 0.82) {
				await m.undo();
				step = { op: 'undo' };
				const e = past.pop();
				if (e) {
					e.open = false;
					future.push(e);
					expected = e.before;
				}
			} else if (roll < 0.95) {
				await m.redo();
				step = { op: 'redo' };
				const e = future.pop();
				if (e) {
					past.push(e);
					expected = e.after;
				}
			} else {
				const eol = int(2);
				const changes = m.getEOL() !== eolStr(eol);
				m.pushStackElement();
				m.pushEOL(eol);
				m.pushStackElement();
				step = { op: 'eol', eol: eolStr(eol) };
				if (last()) {
					last().open = false;
				}
				if (changes) {
					future.length = 0;
					past.push({ before, after: m.getValue(), open: false });
				}
			}
			if (expected !== undefined && m.getValue() !== expected) {
				bug(`${name}, step ${i + 1} (${step.op})`, 'text', m.getValue(), expected);
				break; // VS Code's history no longer matches the string model's
			}
			steps.push({ ...step, ...state() });
		}
		stacks.push({ name, ...initial, steps });
	}

	const skipped = [...tests.skipped];
	const json = [
		'{',
		`"vscode_commit": ${JSON.stringify(commit)},`,
		`"generated_by": "tools/vscode-oracle/text-model.mjs",`,
		`"skipped_tests": ${JSON.stringify(skipped)},`,
		`"vscode_bugs": ${JSON.stringify(bugs)},`,
		'"apply": [',
		apply.map((c) => JSON.stringify(c)).join(',\n'),
		'],',
		'"compress": [',
		compress.map((c) => JSON.stringify(c)).join(',\n'),
		'],',
		'"stacks": [',
		stacks.map((c) => JSON.stringify(c)).join(',\n'),
		']',
		'}',
	];
	mkdirSync(dirname(out), { recursive: true });
	writeFileSync(out, json.join('\n') + '\n');
	console.log(`text model: ${fromTests} edit groups from VS Code's tests, ${apply.length - fromTests} random; ` +
		`${tests.compress.length} compressions from its tests, ${compress.length - tests.compress.length} random; ` +
		`${stacks.length} undo sequences (${stacks.reduce((n, s) => n + s.steps.length, 0)} steps); ${skipped.length} tests skipped → ${out}`);
	for (const b of bugs) {
		console.log(`VS Code disagrees with the string model: ${b.where}: ${b.what} ${JSON.stringify(b.vscode)}, should be ${JSON.stringify(b.expected)}`);
	}
}
