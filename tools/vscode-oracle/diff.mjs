// Produces crates/text/tests/fixtures/diff.json: random pairs of texts and the diff VS Code's
// DefaultLinesDiffComputer gives for them. Called by generate.mjs; `node diff.mjs --vscode <checkout>`
// regenerates only this fixture.
//
// Each case starts from random lines and makes the second text from them with seeded random changes: lines
// deleted, inserted, changed by characters, re-indented, and blocks moved (so moves are found). Options vary:
// ignoreTrimWhitespace, extendToSubwords; computeMoves is always on, with no time limit. A few cases are big
// enough for the Myers algorithm (1700 lines and more) and for character slices of 500 and more.
//
// `rebuilds` says whether VS Code's inner changes, made on the first text, give the second: in a few cases they
// do not (its word and short-match heuristics join changes over text that differs), and the port does the same.
//
// Ranges are VS Code's: lines and columns from 1, columns in UTF-16 code units. The texts keep to the BMP, so
// no change can split a surrogate pair (the Rust side answers in byte columns).

import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { bundle, rng } from './text-model.mjs';

const here = dirname(fileURLToPath(import.meta.url));

const WORDS = ['foo', 'bar', 'fooBar', 'x', 'y1', 'return', 'if', '(', ')', '{', '}', ';', ',', '=', '+', ' ', ' ', '\t', 'é', '中', '42', 'const', 'value', 'getValue'];

export async function generateDiff({ vscode, commit, dir, out }) {
	const vs = await bundle(dir, 'diff', `
		export { DefaultLinesDiffComputer } from './src/vs/editor/common/diff/defaultLinesDiffComputer/defaultLinesDiffComputer.ts';
	`, vscode, []);
	const computer = new vs.DefaultLinesDiffComputer();

	const r = rng(5);
	const int = (n) => Math.floor(r() * n);
	const pick = (a) => a[int(a.length)];
	const line = () => {
		const indent = pick(['', '', '  ', '    ', '\t', '\t\t']);
		const n = int(9);
		let s = indent;
		for (let i = 0; i < n; i++) {
			s += pick(WORDS);
		}
		return r() < 0.1 ? s + pick([' ', '\t']) : s;
	};
	const block = (n) => Array.from({ length: n }, line);
	const mutateLine = (s) => {
		const ops = 1 + int(3);
		for (let i = 0; i < ops; i++) {
			const at = int(s.length + 1);
			const roll = r();
			if (roll < 0.4) {
				s = s.slice(0, at) + pick(WORDS) + s.slice(at);
			} else if (roll < 0.8) {
				s = s.slice(0, at) + s.slice(at + 1 + int(4));
			} else {
				s = s.slice(0, at) + pick(WORDS) + s.slice(at + 1 + int(3));
			}
		}
		return s;
	};

	const cases = [];
	const run = (a, b, options) => {
		const d = computer.computeDiff(a, b, { maxComputationTimeMs: 0, computeMoves: true, ...options });
		const range = (x) => [x.startLineNumber, x.startColumn, x.endLineNumber, x.endColumn];
		const changes = (list) => list.map((c) => ({
			original: [c.original.startLineNumber, c.original.endLineNumberExclusive],
			modified: [c.modified.startLineNumber, c.modified.endLineNumberExclusive],
			inner: c.innerChanges.map((i) => [...range(i.originalRange), ...range(i.modifiedRange)]),
		}));
		// Whether the inner changes, made on the first text, give the second: VS Code's do not always.
		const offsets = (lines) => lines.reduce((v, l) => (v.push(v[v.length - 1] + l.length + 1), v), [0]);
		const [oa, ob, ta, tb] = [offsets(a), offsets(b), a.join('\n'), b.join('\n')];
		let rebuilt = '';
		let last = 0;
		for (const i of d.changes.flatMap((c) => c.innerChanges)) {
			const at = (o, line, column) => o[line - 1] + column - 1;
			rebuilt += ta.slice(last, at(oa, i.originalRange.startLineNumber, i.originalRange.startColumn));
			rebuilt += tb.slice(at(ob, i.modifiedRange.startLineNumber, i.modifiedRange.startColumn), at(ob, i.modifiedRange.endLineNumber, i.modifiedRange.endColumn));
			last = at(oa, i.originalRange.endLineNumber, i.originalRange.endColumn);
		}
		rebuilt += ta.slice(last);
		cases.push({
			original: a,
			modified: b,
			options: { ignore_trim_whitespace: options.ignoreTrimWhitespace, extend_to_subwords: options.extendToSubwords },
			rebuilds: rebuilt === tb,
			changes: changes(d.changes),
			moves: d.moves.map((m) => ({
				original: [m.lineRangeMapping.original.startLineNumber, m.lineRangeMapping.original.endLineNumberExclusive],
				modified: [m.lineRangeMapping.modified.startLineNumber, m.lineRangeMapping.modified.endLineNumberExclusive],
				changes: changes(m.changes),
			})),
		});
	};

	const scenario = (lines, edits, longLines) => {
		let a = block(lines);
		if (longLines) {
			a = a.map((l) => (r() < 0.3 ? l.repeat(6 + int(10)) : l));
		}
		const b = [...a];
		for (let e = 0; e < edits; e++) {
			const roll = r();
			const at = int(b.length + 1);
			if (roll < 0.2) {
				b.splice(at, 1 + int(4), ...(r() < 0.5 ? [] : block(int(3))));
			} else if (roll < 0.35) {
				b.splice(at, 0, ...block(1 + int(4)));
			} else if (roll < 0.65 && b.length > 0) {
				const i = Math.min(at, b.length - 1);
				b[i] = mutateLine(b[i]);
			} else if (roll < 0.75 && b.length > 0) {
				const i = Math.min(at, b.length - 1);
				b[i] = r() < 0.5 ? '  ' + b[i] : b[i].replace(/^\s+/, '');
			} else if (b.length > 6) {
				// Move a block, maybe changing a line of it.
				const n = 3 + int(5);
				const from = int(Math.max(1, b.length - n));
				const moved = b.splice(from, n);
				if (r() < 0.4) {
					const k = int(moved.length);
					moved[k] = mutateLine(moved[k]);
				}
				b.splice(int(b.length + 1), 0, ...moved);
			}
		}
		if (b.length === 0) {
			b.push('');
		}
		const options = { ignoreTrimWhitespace: r() < 0.3, extendToSubwords: r() < 0.3 };
		run(a, b, options);
	};

	// Edge cases first.
	for (const [a, b] of [[[''], ['']], [[''], ['a']], [['a'], ['']], [['a'], ['a']], [['a', ''], ['a']], [['  a'], ['a  ']], [['a', 'b'], ['b', 'a']]]) {
		run(a, b, { ignoreTrimWhitespace: false, extendToSubwords: false });
		run(a, b, { ignoreTrimWhitespace: true, extendToSubwords: true });
	}
	for (let s = 0; s < 500; s++) {
		scenario(1 + int(40), 1 + int(8), s % 7 === 6);
	}
	for (let s = 0; s < 4; s++) {
		scenario(900 + int(300), 40, false);
	}

	const json = [
		'{',
		`"vscode_commit": ${JSON.stringify(commit)},`,
		`"generated_by": "tools/vscode-oracle/diff.mjs",`,
		'"cases": [',
		cases.map((c) => JSON.stringify(c)).join(',\n'),
		']',
		'}',
	];
	mkdirSync(dirname(out), { recursive: true });
	writeFileSync(out, json.join('\n') + '\n');
	const moves = cases.reduce((n, c) => n + c.moves.length, 0);
	const wrong = cases.filter((c) => !c.rebuilds && !c.options.ignore_trim_whitespace).length;
	console.log(`${cases.length} diff cases, ${cases.reduce((n, c) => n + c.changes.length, 0)} changes, ${moves} moves, ` +
		`${wrong} where VS Code's changes do not rebuild the text → ${out}`);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
	const { execFileSync } = await import('node:child_process');
	const { mkdtempSync } = await import('node:fs');
	const { tmpdir } = await import('node:os');
	const i = process.argv.indexOf('--vscode');
	const vscode = i >= 0 ? process.argv[i + 1] : process.env.VSCODE_SRC;
	if (!vscode) {
		console.error('usage: node diff.mjs --vscode <path to a VS Code checkout>');
		process.exit(2);
	}
	const commit = execFileSync('git', ['-C', vscode, 'rev-parse', 'HEAD'], { encoding: 'utf8' }).trim();
	const dir = mkdtempSync(join(tmpdir(), 'vscode-oracle-'));
	await generateDiff({ vscode, commit, dir, out: join(here, '../../crates/text/tests/fixtures/diff.json') });
}
