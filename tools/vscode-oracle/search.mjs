// Produces crates/text/tests/fixtures/search.json: finds on VS Code's own TextModel (findMatches,
// findNextMatch, findPreviousMatch) and what they answer. Called by generate.mjs; `node search.mjs --vscode
// <checkout>` regenerates only this fixture.
//
// Each scenario is a random text (LF or CRLF) and seeded random queries: plain strings (taken from the text,
// changed in case, or made up), regular expressions from a list (groups, anchors, lookarounds, \b, \n, empty
// matches, \p{L}, invalid ones), match case, whole words (VS Code's default separators), capture, a search
// range, a result limit, and a start position for next and previous (sometimes where the string was taken from:
// the model finds plain text from there as if a line started there, which matters for whole words).
//
// Positions are VS Code's: lines and columns from 1, columns in UTF-16 code units, on character boundaries.

import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { bundle, rng, boundaries } from './text-model.mjs';

const here = dirname(fileURLToPath(import.meta.url));

const PIECES = ['foo', 'Foo', 'bar', 'fooBar', 'x', 'X1', ' ', ' ', '\t', '.', ',', '(', ')', '-', 'é', 'É', '中', '😀', '42', '\n', '\n'];
const REGEXES = [
	'a+', 'o*', '^', '$', '^$', '^\\s*$', 'foo|bar', '(f)(o+)', '(x)?(\\d)', '\\bfoo\\b', '\\w+', '\\s+', '\\S+$', '\\n', 'o\\nf',
	'\\n\\n', '[^o]', '.', '\\d+', 'é', '😀', '.😀', '(?<=f)o', 'o(?!o)', '\\W', '\\W+', '^\\w', '\\.', '[a-f]+', '\\p{L}+',
	'\\u{1F600}', 'X\\d', '[xX]', '(?<n>o)\\k<n>', 'o{2}', '\\r', '[', '(', '\\', 'a{', '^.*$', '$\\n^', '(?:)', '\\bx',
];
const SEPARATORS = '`~!@#$%^&*()-=+[{]}\\|;:\'",.<>/?';

export async function generateSearch({ vscode, commit, dir, out }) {
	const vs = await bundle(dir, 'search', `
		export { createTextModel } from './src/vs/editor/test/common/testTextModel.ts';
	`, vscode, []);

	const r = rng(6);
	const int = (n) => Math.floor(r() * n);
	const pick = (a) => a[int(a.length)];
	const scenarios = [];
	let queries = 0;
	let found = 0;

	for (let s = 0; s < 200; s++) {
		let text = Array.from({ length: int(60) }, () => pick(PIECES)).join('');
		if (s % 4 === 3) {
			text = text.replace(/\n/g, '\r\n');
		}
		const m = vs.createTextModel(text);
		const b = boundaries(text);
		const pos = () => m.getPositionAt(pick(b));
		let taken = null; // where the last string taken from the text starts
		const searchString = () => {
			const roll = r();
			taken = null;
			if (roll < 0.35 && text.length > 0) {
				const start = pick(b);
				taken = start;
				const end = Math.min(text.length, start + 1 + int(4));
				const t = text.slice(start, b.find((x) => x >= end));
				return r() < 0.2 ? t.toUpperCase() : t;
			}
			return roll < 0.6 ? pick(PIECES) + (r() < 0.5 ? pick(PIECES) : '') : pick(['foo', 'o', 'FOO', 'oo', 'x', '', 'é', 'É', '😀', '\t', ' ']);
		};
		const steps = [];
		for (let q = 0; q < 30; q++) {
			const isRegex = r() < 0.5;
			const search = isRegex ? pick(REGEXES) : searchString();
			const matchCase = r() < 0.5;
			const words = r() < 0.3 ? SEPARATORS : null;
			const capture = r() < 0.4;
			const kind = pick(['all', 'all', 'next', 'previous']);
			const fm = (f) => f && [f.range.startLineNumber, f.range.startColumn, f.range.endLineNumber, f.range.endColumn, f.matches];
			const step = { kind, search, regex: isRegex, match_case: matchCase, words: words !== null, capture };
			if (kind === 'all') {
				let range = null;
				if (r() < 0.4) {
					const [x, y] = [pick(b), pick(b)].sort((p, q) => p - q);
					const [a, c] = [m.getPositionAt(x), m.getPositionAt(y)];
					range = [a.lineNumber, a.column, c.lineNumber, c.column];
				}
				const limit = r() < 0.2 ? 1 + int(3) : 999;
				const result = m.findMatches(search, range ? { startLineNumber: range[0], startColumn: range[1], endLineNumber: range[2], endColumn: range[3] } : false,
					isRegex, matchCase, words, capture, limit);
				Object.assign(step, { range, limit, result: result.map(fm) });
				found += result.length;
			} else {
				// Sometimes right where the string was taken from, often inside a word.
				const p = taken !== null && r() < 0.5 ? m.getPositionAt(taken) : pos();
				const f = kind === 'next'
					? m.findNextMatch(search, p, isRegex, matchCase, words, capture)
					: m.findPreviousMatch(search, p, isRegex, matchCase, words, capture);
				Object.assign(step, { at: [p.lineNumber, p.column], result: fm(f) });
				found += f ? 1 : 0;
			}
			steps.push(step);
			queries++;
		}
		scenarios.push({ text, steps });
		m.dispose();
	}

	const json = [
		'{',
		`"vscode_commit": ${JSON.stringify(commit)},`,
		`"generated_by": "tools/vscode-oracle/search.mjs",`,
		'"scenarios": [',
		scenarios.map((c) => JSON.stringify(c)).join(',\n'),
		']',
		'}',
	];
	mkdirSync(dirname(out), { recursive: true });
	writeFileSync(out, json.join('\n') + '\n');
	console.log(`${scenarios.length} search scenarios, ${queries} queries, ${found} matches → ${out}`);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
	const { execFileSync } = await import('node:child_process');
	const { mkdtempSync } = await import('node:fs');
	const { tmpdir } = await import('node:os');
	const i = process.argv.indexOf('--vscode');
	const vscode = i >= 0 ? process.argv[i + 1] : process.env.VSCODE_SRC;
	if (!vscode) {
		console.error('usage: node search.mjs --vscode <path to a VS Code checkout>');
		process.exit(2);
	}
	const commit = execFileSync('git', ['-C', vscode, 'rev-parse', 'HEAD'], { encoding: 'utf8' }).trim();
	const dir = mkdtempSync(join(tmpdir(), 'vscode-oracle-'));
	await generateSearch({ vscode, commit, dir, out: join(here, '../../crates/text/tests/fixtures/search.json') });
}
