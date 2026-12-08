// Produces crates/text/tests/fixtures/decorations.json: decorations on VS Code's own TextModel, moved by groups
// of edits, undo, redo and changes of line ending, with what the model answers after every step. Called by
// generate.mjs; `node decorations.mjs --vscode <checkout>` regenerates only this fixture.
//
// Each scenario starts from a text and runs seeded random steps: deltaDecorations (owners, ids taken over,
// every stickiness, collapseOnReplaceEdit), changeDecoration, removeAllDecorationsWithOwnerId, pushEditOperations
// (some with forceMoveMarkers), undo stops, undo, redo, pushEOL. After each step the fixture keeps every
// decoration (id, start, end) and the answers to a range query and a line query.
//
// Offsets are VS Code's: UTF-16 code units, from 0. Lines from 1. Ids are the model's own counter: the Rust
// model must hand out the same ones.

import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { bundle, rng, boundaries } from './text-model.mjs';

const here = dirname(fileURLToPath(import.meta.url));

const ALPHABETS = [
	['a', 'b', ' ', '\n'],
	['x', 'y', '\t', '\n', '\r\n'],
	['a', 'é', '中', '😀', '\n', ' '], // 1 to 4 UTF-8 bytes; the emoji is 2 UTF-16 units
];

export async function generateDecorations({ vscode, commit, dir, out }) {
	const vs = await bundle(dir, 'decorations', `
		export { createTextModel } from './src/vs/editor/test/common/testTextModel.ts';
		export { Range } from './src/vs/editor/common/core/range.ts';
	`, vscode, []);

	const scenarios = [];
	let totalRealigned = 0;
	let cut = 0;
	const r = rng(4);
	const int = (n) => Math.floor(r() * n);
	const pick = (a) => a[int(a.length)];

	for (let s = 0; s < 280; s++) {
		const alphabet = ALPHABETS[s % ALPHABETS.length];
		const str = (n) => Array.from({ length: int(n + 1) }, () => pick(alphabet)).join('');
		const crlf = s % 5 === 4;
		let initial = str(40).replace(/\r\n/g, '\n');
		if (crlf) {
			initial = initial.replace(/\n/g, '\r\n');
		}
		const m = vs.createTextModel(initial);
		const internal = (id) => Number(id.split(';')[1]);
		const range = (a, b) => vs.Range.fromPositions(m.getPositionAt(a), m.getPositionAt(b));
		const randomRange = () => {
			const b = boundaries(m.getValue());
			const x = pick(b);
			const y = r() < 0.3 ? x : pick(b);
			return [Math.min(x, y), Math.max(x, y)];
		};
		const randomOptions = () => ({ stickiness: int(4), collapse: r() < 0.2 });
		const ids = new Map(); // internal id → VS Code id
		const owners = new Map(); // internal id → owner
		const steps = [];
		let lastText = m.getValue();
		const changes = [];
		m.onDidChangeContent((e) => changes.push(...e.changes));
		const markers = () => {
			m.getAllDecorations();
			return [...ids.values()].flatMap((id) => [m._decorations[id].cachedAbsoluteStart, m._decorations[id].cachedAbsoluteEnd]);
		};

		for (let i = 0; i < 50; i++) {
			const before = markers();
			changes.length = 0;
			const roll = r();
			let step;
			if (roll < 0.25 || ids.size === 0) {
				const owner = int(3);
				const old = [...ids.keys()].filter((id) => owners.get(id) === owner && r() < 0.4);
				if (r() < 0.2) {
					old.push(999999); // gone: skipped
				}
				const add = Array.from({ length: int(4) }, () => ({ range: randomRange(), ...randomOptions() }));
				const result = m.deltaDecorations(
					old.map((id) => ids.get(id) ?? "gone"),
					add.map((d) => ({
						range: range(...d.range),
						options: { description: 'oracle', stickiness: d.stickiness, collapseOnReplaceEdit: d.collapse },
					})),
					owner,
				);
				for (const id of old) {
					ids.delete(id);
					owners.delete(id);
				}
				for (const id of result) {
					ids.set(internal(id), id);
					owners.set(internal(id), owner);
				}
				step = { op: 'delta', owner, old, add, result: result.map(internal) };
			} else if (roll < 0.32) {
				const id = pick([...ids.keys()]);
				const target = randomRange();
				m.changeDecorations((a) => a.changeDecoration(ids.get(id), range(...target)));
				step = { op: 'move', id, range: target };
			} else if (roll < 0.35) {
				const owner = 1 + int(2);
				m.removeAllDecorationsWithOwnerId(owner);
				for (const [id, o] of owners) {
					if (o === owner) {
						ids.delete(id);
						owners.delete(id);
					}
				}
				step = { op: 'remove_owner', owner };
			} else if (roll < 0.72) {
				const text = m.getValue();
				const b = boundaries(text);
				const cuts = Array.from({ length: 2 * (1 + int(3)) }, () => pick(b)).sort((x, y) => x - y);
				const edits = [];
				for (let k = 0; k + 1 < cuts.length; k += 2) {
					const [start, end] = r() < 0.35 ? [cuts[k], cuts[k]] : [cuts[k], cuts[k + 1]];
					// A replacement could leave a decoration end between the halves of a surrogate pair, which UTF-8
					// cannot point at (see the README): only insertions get characters outside the BMP.
					const t = r() < 0.25 ? '' : str(4);
					edits.push({ range: [start, end], text: start === end ? t : t.replace(/😀/g, '中'), force: r() < 0.15 });
				}
				const stop = r() < 0.2;
				if (stop) {
					m.pushStackElement();
				}
				m.pushEditOperations(null, edits.map((e) => ({ range: range(...e.range), text: e.text, forceMoveMarkers: e.force })), () => null);
				step = { op: 'edit', stop, edits };
			} else if (roll < 0.8) {
				m.pushStackElement();
				step = { op: 'stop' };
			} else if (roll < 0.9) {
				await m.undo();
				step = { op: 'undo' };
			} else if (roll < 0.97) {
				await m.redo();
				step = { op: 'redo' };
			} else {
				const eol = int(2);
				m.pushStackElement();
				m.pushEOL(eol);
				m.pushStackElement();
				step = { op: 'eol', eol: eol === 1 ? '\r\n' : '\n' };
			}

			// A replacement whose new text holds a surrogate pair can leave a decoration end between its halves
			// (VS Code keeps an offset inside the replaced text as the same UTF-16 offset into the new text). UTF-8
			// cannot point there: the Rust model rounds down, as VS Code's own validatePosition does, but VS Code
			// goes on from the split offset. Such a step (an undo can bring one back) ends the scenario.
			const near = (c, o) => o >= c.rangeOffset && o <= c.rangeOffset + c.rangeLength;
			const split = changes.some((c) => c.rangeLength > 0 && /[\ud800-\udfff]/.test(c.text) && before.some((o) =>
				near(c, o) || changes.some((d) => d.rangeOffset === c.rangeOffset + c.rangeLength && near(d, o))));
			if (split) {
				cut++;
				break;
			}

			// After a change of line ending VS Code keeps a decoration's old line and column (`_onAfterEOLChange`):
			// one that ended between the \r and \n of a line break shows at the end of that line, while its offset
			// now points past the \n, where the next edit moves it from. The Rust model puts it where VS Code shows
			// it; move VS Code's there too, so that both go on from the same place.
			const current = m.getValue();
			const inCrlf = (o) => o > 0 && current[o - 1] === '\r' && current[o] === '\n';
			let realigned = 0;
			m.getAllDecorations();
			for (const [key, id] of ids) {
				const node = m._decorations[id];
				const r = m.getDecorationRange(id);
				const [a, b] = [m.getOffsetAt(r.getStartPosition()), m.getOffsetAt(r.getEndPosition())];
				const raw = [node.cachedAbsoluteStart, node.cachedAbsoluteEnd];
				if ((raw[0] !== a && !inCrlf(raw[0])) || (raw[1] !== b && !inCrlf(raw[1]))) {
					m.changeDecorations((acc) => acc.changeDecoration(id, range(a, b)));
					realigned++;
				}
			}
			totalRealigned += realigned;

			const decorations = m.getAllDecorations()
				.filter((d) => ids.has(internal(d.id)))
				.map((d) => [internal(d.id), m.getOffsetAt(d.range.getStartPosition()), m.getOffsetAt(d.range.getEndPosition())])
				.sort((a, b) => a[1] - b[1] || a[2] - b[2] || a[0] - b[0]);
			const query = randomRange();
			const queryOwner = int(3);
			const inRange = m.getDecorationsInRange(range(...query), queryOwner)
				.filter((d) => ids.has(internal(d.id))).map((d) => internal(d.id)).sort((a, b) => a - b);
			const lines = [1 + int(m.getLineCount()), 1 + int(m.getLineCount())].sort((a, b) => a - b);
			const inLines = m.getLinesDecorations(lines[0], lines[1], queryOwner)
				.filter((d) => ids.has(internal(d.id))).map((d) => internal(d.id)).sort((a, b) => a - b);
			const text = m.getValue();
			steps.push({
				...step,
				...(text !== lastText ? { text } : {}),
				...(realigned ? { realigned } : {}),
				decorations,
				query: { range: query, lines, owner: queryOwner, in_range: inRange, in_lines: inLines },
			});
			lastText = text;
		}
		scenarios.push({ text: initial, steps });
		m.dispose();
	}

	const json = [
		'{',
		`"vscode_commit": ${JSON.stringify(commit)},`,
		`"generated_by": "tools/vscode-oracle/decorations.mjs",`,
		'"scenarios": [',
		scenarios.map((c) => JSON.stringify(c)).join(',\n'),
		']',
		'}',
	];
	mkdirSync(dirname(out), { recursive: true });
	writeFileSync(out, json.join('\n') + '\n');
	console.log(`${scenarios.length} decoration scenarios, ${scenarios.reduce((n, s) => n + s.steps.length, 0)} steps, ` +
		`${totalRealigned} decorations realigned after a change of line ending, ` +
		`${cut} scenarios cut before a step that could split a surrogate pair → ${out}`);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
	const { execFileSync } = await import('node:child_process');
	const { mkdtempSync } = await import('node:fs');
	const { tmpdir } = await import('node:os');
	const i = process.argv.indexOf('--vscode');
	const vscode = i >= 0 ? process.argv[i + 1] : process.env.VSCODE_SRC;
	if (!vscode) {
		console.error('usage: node decorations.mjs --vscode <path to a VS Code checkout>');
		process.exit(2);
	}
	const commit = execFileSync('git', ['-C', vscode, 'rev-parse', 'HEAD'], { encoding: 'utf8' }).trim();
	const dir = mkdtempSync(join(tmpdir(), 'vscode-oracle-'));
	await generateDecorations({ vscode, commit, dir, out: join(here, '../../crates/text/tests/fixtures/decorations.json') });
}
