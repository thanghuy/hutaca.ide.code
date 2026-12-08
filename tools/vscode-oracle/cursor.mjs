// Produces crates/text/tests/fixtures/cursor.json: cursors, selections and editing commands, with what VS Code's
// own editor answers. Called by generate.mjs.
//
// VS Code's editor needs a DOM, so its code is bundled for the browser and run in headless Chromium (Playwright):
// a real TextModel, ViewModel and TestCodeEditor, the ones VS Code's cursor tests use. Each scenario is a text,
// the editor's options and a list of commands; after every command the text (when it changed) and the
// selections are recorded.
//
// Positions in the file are VS Code's: line and column from 1, columns in UTF-16 code units. A selection is
// [anchor line, anchor column, position line, position column], the primary cursor first, then the others in the
// order they were added.

import * as esbuild from 'esbuild';
import { createRequire } from 'node:module';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));

/** The page's side: builds an editor and runs commands on it. Bundled with VS Code's sources. */
const ENTRY = `
import { DisposableStore } from './src/vs/base/common/lifecycle.ts';
import { createCodeEditorServices, instantiateTestCodeEditor } from './src/vs/editor/test/browser/testCodeEditor.ts';
import { instantiateTextModel } from './src/vs/editor/test/common/testTextModel.ts';
import { CoreEditingCommands, CoreNavigationCommands } from './src/vs/editor/browser/coreCommands.ts';
import { CursorMoveCommands } from './src/vs/editor/common/cursor/cursorMoveCommands.ts';
import { CursorChangeReason } from './src/vs/editor/common/cursorEvents.ts';
import { Position } from './src/vs/editor/common/core/position.ts';
import { Selection } from './src/vs/editor/common/core/selection.ts';
import * as words from './src/vs/editor/contrib/wordOperations/browser/wordOperations.ts';

const wordCommands = {
	CursorWordLeft: new words.CursorWordLeft(), CursorWordLeftSelect: new words.CursorWordLeftSelect(),
	CursorWordStartLeft: new words.CursorWordStartLeft(), CursorWordStartLeftSelect: new words.CursorWordStartLeftSelect(),
	CursorWordEndLeft: new words.CursorWordEndLeft(), CursorWordEndLeftSelect: new words.CursorWordEndLeftSelect(),
	CursorWordRight: new words.CursorWordRight(), CursorWordRightSelect: new words.CursorWordRightSelect(),
	CursorWordStartRight: new words.CursorWordStartRight(), CursorWordStartRightSelect: new words.CursorWordStartRightSelect(),
	CursorWordEndRight: new words.CursorWordEndRight(), CursorWordEndRightSelect: new words.CursorWordEndRightSelect(),
	DeleteWordLeft: new words.DeleteWordLeft(), DeleteWordRight: new words.DeleteWordRight(),
	DeleteWordStartLeft: new words.DeleteWordStartLeft(), DeleteWordEndLeft: new words.DeleteWordEndLeft(),
	DeleteWordStartRight: new words.DeleteWordStartRight(), DeleteWordEndRight: new words.DeleteWordEndRight(),
};

function selections(editor) {
	return editor.getSelections().map((s) => [s.selectionStartLineNumber, s.selectionStartColumn, s.positionLineNumber, s.positionColumn]);
}

function run(editor, viewModel, inst, step) {
	const [cmd, ...args] = step;
	const setStates = (states) => {
		viewModel.model.pushStackElement();
		viewModel.setCursorStates('keyboard', CursorChangeReason.Explicit, states);
	};
	if (cmd in wordCommands) {
		inst.invokeFunction((accessor) => wordCommands[cmd].runEditorCommand(accessor, editor, null));
	} else if (cmd === 'MoveTo' || cmd === 'MoveToSelect' || cmd === 'CreateCursor') {
		CoreNavigationCommands[cmd].runCoreEditorCommand(viewModel, { source: 'keyboard', position: new Position(args[0], args[1]) });
	} else if (cmd === 'SetSelections') {
		editor.setSelections(args[0].map((s) => new Selection(s[0], s[1], s[2], s[3])));
	} else if (cmd === 'SelectAll') {
		CoreNavigationCommands.SelectAll.runCoreEditorCommand(viewModel, null);
	} else if (cmd === 'InsertCursorAbove') {
		setStates(CursorMoveCommands.addCursorUp(viewModel, viewModel.getCursorStates(), true));
	} else if (cmd === 'InsertCursorBelow') {
		setStates(CursorMoveCommands.addCursorDown(viewModel, viewModel.getCursorStates(), true));
	} else if (cmd === 'ExpandLineSelection') {
		setStates(CursorMoveCommands.expandLineSelection(viewModel, viewModel.getCursorStates()));
	} else if (cmd === 'Type') {
		viewModel.type(args[0], 'keyboard');
	} else if (cmd === 'Paste') {
		viewModel.paste(args[0], args[1], args[2] ?? null, 'keyboard');
	} else if (cmd === 'Cut') {
		viewModel.cut('keyboard');
	} else if (cmd in CoreEditingCommands) {
		editor.runCommand(CoreEditingCommands[cmd], null);
	} else if (cmd in CoreNavigationCommands) {
		CoreNavigationCommands[cmd].runCoreEditorCommand(viewModel, { source: 'keyboard' });
	} else {
		throw new Error('unknown command ' + cmd);
	}
}

window.runScenario = (scenario) => {
	const disposables = new DisposableStore();
	try {
		const inst = createCodeEditorServices(disposables);
		const model = disposables.add(instantiateTextModel(inst, scenario.text, null, scenario.model));
		const editor = disposables.add(instantiateTestCodeEditor(inst, model, scenario.editor));
		const viewModel = editor.getViewModel();
		viewModel.setHasFocus(true);
		let text = model.getValue();
		const states = [];
		for (const step of scenario.steps) {
			// As in a real editor once background tokenization is done: some checks wait for accurate tokens.
			model.tokenization.forceTokenization(model.getLineCount());
			run(editor, viewModel, inst, step);
			const state = { sel: selections(editor) };
			if (model.getValue() !== text) {
				text = state.text = model.getValue();
			}
			states.push(state);
		}
		return { states };
	} catch (e) {
		return { error: String(e && e.stack || e) };
	} finally {
		disposables.dispose();
	}
};
`;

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

/** Starts Chromium with VS Code's editor loaded; `run(scenario)` returns the states after each step. */
export async function openEditor(vscode, dir) {
	const outfile = join(dir, 'cursor-page.js');
	await esbuild.build({
		stdin: { contents: ENTRY, resolveDir: vscode, loader: 'ts' },
		bundle: true,
		format: 'esm',
		platform: 'browser',
		outfile,
		logLevel: 'error',
		// Node's assert and util, which some test helpers import, from npm.
		nodePaths: [join(here, 'node_modules')],
		define: { 'process.env.NODE_DEBUG': 'false', 'process.env.VSCODE_DEV': 'undefined' },
		tsconfigRaw: { compilerOptions: { experimentalDecorators: true } },
		plugins: [noSinon],
		loader: { '.css': 'empty', '.ttf': 'empty', '.svg': 'empty', '.png': 'empty' },
	});
	const { chromium } = createRequire(import.meta.url)('playwright');
	const browser = await chromium.launch();
	const page = await browser.newPage();
	const errors = [];
	page.on('pageerror', (e) => errors.push(e.message));
	await page.setContent('<!DOCTYPE html><html><body></body></html>');
	await page.evaluate(() => {
		window.process = { env: {}, platform: 'linux', cwd: () => '/', nextTick: (f) => setTimeout(f) };
	});
	await page.addScriptTag({ content: readFileSync(outfile, 'utf8'), type: 'module' });
	await page.waitForFunction(() => typeof window.runScenario === 'function', null, { timeout: 30000 }).catch(() => {
		throw new Error(`VS Code's editor did not load: ${errors.join('; ')}`);
	});
	return {
		run: async (scenario) => {
			const r = await page.evaluate((s) => window.runScenario(s), scenario);
			if (r.error) {
				throw new Error(`${scenario.name}: ${r.error}`);
			}
			return r.states;
		},
		close: () => browser.close(),
	};
}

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

const pick = (r, list) => list[Math.floor(r() * list.length)];

// Words with characters of every width: CJK (two columns), combining accents, emoji sequences and flags
// (graphemes of several code points), letters of 2 and 3 UTF-8 bytes, and characters that separate words.
const WORDS = ['foo', 'bar_baz', 'x1', 'Ünï', 'aé', 'éte', '日本語', 'ab😀cd', '👨‍👩‍👧', '🇻🇳', 'Ω', 'camelCase', 'i', '$x', '42'];
const GAPS = [' ', ' ', '  ', '\t', '.', '(', ')', '-', '=', ', ', ';', '"', "'", ' // ', '->'];
const INDENTS = ['', '', '  ', '    ', '\t', '\t\t', ' \t', '        '];

function randomText(r) {
	const lines = [];
	const n = 1 + Math.floor(r() * 6);
	for (let i = 0; i < n; i++) {
		if (r() < 0.15) {
			lines.push(r() < 0.5 ? '' : pick(r, INDENTS));
			continue;
		}
		let line = pick(r, INDENTS);
		const k = 1 + Math.floor(r() * 6);
		for (let j = 0; j < k; j++) {
			line += pick(r, WORDS);
			if (j + 1 < k || r() < 0.3) {
				line += pick(r, GAPS);
			}
		}
		lines.push(line);
	}
	return lines.join(r() < 0.2 ? '\r\n' : '\n');
}

/** A column of `line` (from 1) that is not inside a surrogate pair. */
function randomColumn(r, line) {
	for (;;) {
		const c = 1 + Math.floor(r() * (line.length + 1));
		const prev = line.charCodeAt(c - 2);
		if (c === 1 || !(prev >= 0xd800 && prev <= 0xdbff)) {
			return c;
		}
	}
}

/** 1 to 4 selections anywhere, some reversed, some overlapping. */
function randomSelections(r, lines) {
	const at = () => {
		const l = 1 + Math.floor(r() * lines.length);
		return [l, randomColumn(r, lines[l - 1])];
	};
	const out = [];
	for (let k = 1 + Math.floor(r() * 4); k > 0; k--) {
		const a = at();
		out.push(r() < 0.3 ? [...a, ...a] : [...a, ...at()]);
	}
	return out;
}

const MOVES = [
	'CursorLeft', 'CursorRight', 'CursorUp', 'CursorDown', 'CursorHome', 'CursorEnd', 'CursorTop', 'CursorBottom',
	'CursorWordLeft', 'CursorWordStartLeft', 'CursorWordEndLeft', 'CursorWordRight', 'CursorWordStartRight', 'CursorWordEndRight',
];

function randomMove(r, lines) {
	const x = r();
	if (x < 0.62) {
		const m = pick(r, MOVES);
		return [r() < 0.35 ? `${m}Select` : m];
	}
	if (x < 0.7) {
		const l = 1 + Math.floor(r() * lines.length);
		return [r() < 0.3 ? 'MoveToSelect' : 'MoveTo', l, randomColumn(r, lines[l - 1])];
	}
	if (x < 0.77) {
		const l = 1 + Math.floor(r() * lines.length);
		return ['CreateCursor', l, randomColumn(r, lines[l - 1])];
	}
	if (x < 0.83) {
		return ['SetSelections', randomSelections(r, lines)];
	}
	return [pick(r, ['InsertCursorAbove', 'InsertCursorBelow', 'InsertCursorBelow', 'SelectAll', 'ExpandLineSelection', 'CancelSelection', 'RemoveSecondaryCursors'])];
}

function randomOptions(r) {
	const tabSize = pick(r, [4, 4, 2, 8, 3]);
	return { model: { tabSize, indentSize: tabSize, insertSpaces: r() < 0.6 }, editor: {} };
}

// Lines of code, for Enter after brackets and closing brackets that re-indent.
const CODE = ['if (x) {', 'foo(a, [b]);', '}', '\t}', '    return {', '  ]', 'call(', ')', '{', 'x = "s";', "c = 'q'", '\\', ''];

function randomEditText(r) {
	if (r() < 0.6) {
		return randomText(r);
	}
	const lines = [];
	for (let n = 1 + Math.floor(r() * 6); n > 0; n--) {
		lines.push(pick(r, INDENTS) + pick(r, CODE));
	}
	return lines.join(r() < 0.2 ? '\r\n' : '\n');
}

/** Editing options: mostly VS Code's defaults, sometimes another value of one or two of them. */
function randomEditOptions(r) {
	const o = randomOptions(r);
	const choices = {
		autoClosingBrackets: ['always', 'beforeWhitespace', 'never'],
		autoClosingQuotes: ['always', 'beforeWhitespace', 'never'],
		autoClosingDelete: ['always', 'never'],
		autoClosingOvertype: ['always', 'never'],
		autoSurround: ['quotes', 'brackets', 'never'],
		autoIndent: ['none', 'keep', 'brackets', 'advanced'],
		useTabStops: [false],
		emptySelectionClipboard: [false],
		multiCursorPaste: ['full'],
	};
	for (let k = r() < 0.6 ? 0 : 1 + Math.floor(r() * 2); k > 0; k--) {
		const name = pick(r, Object.keys(choices));
		o.editor[name] = pick(r, choices[name]);
	}
	if (r() < 0.1) {
		o.model.trimAutoWhitespace = false;
	}
	return o;
}

const TYPED = ['a', 'x', 'Z', ' ', ' ', ' ', '\n', '\n', '\n', '(', ')', '[', ']', '{', '}', '"', "'", '`', '<', '>', '\t', '\\',
	'é', '日', '😀', '.', ';', 'foo', 'a b', '()', '  '];
const PASTED = ['x', 'foo bar', 'line\n', 'a\nb', 'a\nb\nc\n', '\t(x)', 'é\r\n', '', '{\n  y\n}', '  '];

function randomEdit(r) {
	const x = r();
	if (x < 0.42) {
		return ['Type', pick(r, TYPED)];
	}
	if (x < 0.5) {
		return ['DeleteLeft'];
	}
	if (x < 0.55) {
		return ['DeleteRight'];
	}
	if (x < 0.61) {
		return [pick(r, ['Tab', 'Tab', 'Outdent'])];
	}
	if (x < 0.67) {
		return [pick(r, ['DeleteWordLeft', 'DeleteWordRight', 'DeleteWordStartLeft', 'DeleteWordEndLeft', 'DeleteWordStartRight', 'DeleteWordEndRight'])];
	}
	if (x < 0.75) {
		const multi = r() < 0.25 ? Array.from({ length: 1 + Math.floor(r() * 3) }, () => pick(r, PASTED)) : undefined;
		return ['Paste', pick(r, PASTED), r() < 0.3, ...(multi ? [multi] : [])];
	}
	if (x < 0.8) {
		return ['Cut'];
	}
	if (x < 0.9) {
		return ['Undo'];
	}
	return ['Redo'];
}

/** Checks VS Code's selections against its own text: inside the text, never inside a surrogate pair. */
function checkSelections(text, sel) {
	const lines = text.split(/\r\n|\r|\n/);
	const bad = (l, c) => {
		const line = lines[l - 1];
		if (line === undefined || c < 1 || c > line.length + 1) {
			return true;
		}
		const prev = line.charCodeAt(c - 2);
		return c > 1 && prev >= 0xd800 && prev <= 0xdbff;
	};
	return sel.filter((s) => bad(s[0], s[1]) || bad(s[2], s[3]));
}

/**
 * Writes VS Code's grapheme break table (\`getGraphemeBreakRawData\` in strings.ts) as Rust: sorted, disjoint
 * code point ranges and their break type. Hutaca splits text into characters exactly as VS Code does.
 */
function writeGraphemeTable(vscode, commit, out) {
	const src = readFileSync(join(vscode, 'src/vs/base/common/strings.ts'), 'utf8');
	const raw = JSON.parse(src.match(/function getGraphemeBreakRawData\(\): number\[\] \{[^']*'(\[[^']*\])'/)[1]);
	const ranges = [];
	for (let i = 3; i < raw.length; i += 3) {
		ranges.push([raw[i], raw[i + 1], raw[i + 2]]);
	}
	ranges.sort((a, b) => a[0] - b[0]);
	for (let i = 1; i < ranges.length; i++) {
		if (ranges[i][0] <= ranges[i - 1][1]) {
			throw new Error(`grapheme ranges overlap at ${ranges[i][0]}`);
		}
	}
	const rows = [];
	for (let i = 0; i < ranges.length; i += 6) {
		rows.push('    ' + ranges.slice(i, i + 6).map(([a, b, t]) => `(0x${a.toString(16)}, 0x${b.toString(16)}, ${t})`).join(', ') + ',');
	}
	const rust = [
		'// Generated by tools/vscode-oracle/cursor.mjs from VS Code\'s src/vs/base/common/strings.ts',
		`// (getGraphemeBreakRawData) at ${commit}. Do not edit.`,
		'',
		'/// Code point ranges (first, last, grapheme break type), sorted and disjoint. Code points not in a range are',
		'/// `Other`. The types are numbered as VS Code\'s `GraphemeBreakType`.',
		'#[rustfmt::skip]',
		`pub(super) static GRAPHEME_BREAK: [(u32, u32, u8); ${ranges.length}] = [`,
		...rows,
		'];',
		'',
	];
	writeFileSync(out, rust.join('\n'));
}

export async function generateCursor({ vscode, commit, dir, out }) {
	writeGraphemeTable(vscode, commit, join(here, '../../crates/text/src/cursor/grapheme_table.rs'));
	const editor = await openEditor(vscode, dir);
	const bugs = [];
	const scenarios = [];
	try {
		const r = rng(3);
		for (let i = 0; i < 160; i++) {
			const text = randomText(r);
			const { model, editor: editorOptions } = randomOptions(r);
			let lines = text.split(/\r\n|\r|\n/);
			const steps = [];
			for (let j = 0; j < 40; j++) {
				steps.push(randomMove(r, lines));
			}
			const scenario = { name: `moves ${i + 1}`, text, model, editor: editorOptions, steps };
			const states = await editor.run(scenario);
			let current = text;
			states.forEach((s, j) => {
				current = s.text ?? current;
				lines = current.split(/\r\n|\r|\n/);
				const wrong = checkSelections(current, s.sel);
				if (wrong.length) {
					bugs.push({ where: `${scenario.name}, step ${j + 1}`, what: 'selection outside the text', vscode: wrong });
				}
			});
			scenarios.push({ ...scenario, states });
		}
		const e = rng(5);
		for (let i = 0; i < 300; i++) {
			const text = randomEditText(e);
			const { model, editor: editorOptions } = randomEditOptions(e);
			let lines = text.split(/\r\n|\r|\n/);
			const steps = [];
			const closers = { '(': ')', '[': ']', '{': '}', '"': '"', "'": "'", '`': '`' };
			for (let j = 0; j < 40; j++) {
				const last = steps[steps.length - 1];
				if (last && last[0] === 'Type' && last[1] in closers && e() < 0.6) {
					// Right after an opening character: its closing one (typed over), Enter between them, a letter
					// inside, or Backspace (which deletes both).
					steps.push(pick(e, [['Type', closers[last[1]]], ['Type', closers[last[1]]], ['Type', '\n'], ['Type', 'x'], ['DeleteLeft']]));
					continue;
				}
				// Moves are drawn on the text as it was: positions past its end are moved into the text.
				steps.push(e() < 0.35 ? randomMove(e, lines) : randomEdit(e));
			}
			const scenario = { name: `edits ${i + 1}`, text, model, editor: editorOptions, steps };
			const states = await editor.run(scenario);
			let current = text;
			states.forEach((s, j) => {
				current = s.text ?? current;
				const wrong = checkSelections(current, s.sel);
				if (wrong.length) {
					bugs.push({ where: `${scenario.name}, step ${j + 1}`, what: 'selection outside the text', vscode: wrong });
				}
			});
			scenarios.push({ ...scenario, states });
		}
	} finally {
		await editor.close();
	}

	const lines = [
		'{',
		`"vscode_commit": ${JSON.stringify(commit)},`,
		`"generated_by": "tools/vscode-oracle/cursor.mjs",`,
		`"vscode_bugs": ${JSON.stringify(bugs)},`,
		'"scenarios": [',
		scenarios.map((s) => JSON.stringify(s)).join(',\n'),
		']',
		'}',
	];
	mkdirSync(dirname(out), { recursive: true });
	writeFileSync(out, lines.join('\n') + '\n');
	console.log(`${scenarios.length} cursor scenarios, ${scenarios.reduce((n, s) => n + s.steps.length, 0)} steps → ${out}`);
	for (const b of bugs) {
		console.log(`VS Code disagrees with its own text: ${b.where}: ${b.what} ${JSON.stringify(b.vscode)}`);
	}
}

// `node cursor.mjs --vscode <checkout>` regenerates only this fixture.
if (process.argv[1] === fileURLToPath(import.meta.url)) {
	const { execFileSync } = await import('node:child_process');
	const { mkdtempSync } = await import('node:fs');
	const { tmpdir } = await import('node:os');
	const i = process.argv.indexOf('--vscode');
	const vscode = i >= 0 ? process.argv[i + 1] : process.env.VSCODE_SRC;
	if (!vscode) {
		console.error('usage: node cursor.mjs --vscode <path to a VS Code checkout>');
		process.exit(2);
	}
	const commit = execFileSync('git', ['-C', vscode, 'rev-parse', 'HEAD'], { encoding: 'utf8' }).trim();
	const dir = mkdtempSync(join(tmpdir(), 'vscode-oracle-'));
	await generateCursor({ vscode, commit, dir, out: join(here, '../../crates/text/tests/fixtures/cursor.json') });
}
