// Turns VS Code's piece tree tests into data: for every test that builds a buffer from literal chunks and then
// only inserts and deletes literal text, the chunks, the EOL option and the list of edits. The expected results
// are not read from the test's asserts: generate.mjs replays the edits on VS Code's own implementation.

const STR = String.raw`'(?:[^'\\]|\\.)*'|"(?:[^"\\]|\\.)*"`;

/** The value of a single- or double-quoted JavaScript string literal. */
export function unquote(lit) {
	const body = lit.slice(1, -1);
	return body.replace(/\\(u\{[0-9a-fA-F]+\}|u[0-9a-fA-F]{4}|x[0-9a-fA-F]{2}|.)/g, (_, e) => {
		switch (e[0]) {
			case 'n': return '\n';
			case 'r': return '\r';
			case 't': return '\t';
			case '0': return '\0';
			case 'u': return String.fromCodePoint(parseInt(e[1] === '{' ? e.slice(2, -1) : e.slice(1), 16));
			case 'x': return String.fromCharCode(parseInt(e.slice(1), 16));
			default: return e;
		}
	});
}

/** The body of each `test('name', ...)` with the name of the suite around it. */
function* testBlocks(source) {
	const opener = /\b(suite|test)\(\s*('(?:[^'\\]|\\.)*')/g;
	const suites = [];
	let m;
	while ((m = opener.exec(source))) {
		const open = source.indexOf('{', m.index);
		let depth = 0;
		let end = open;
		for (; end < source.length; end++) {
			const c = source[end];
			if (c === '{') {
				depth++;
			} else if (c === '}' && --depth === 0) {
				break;
			}
		}
		while (suites.length && suites[suites.length - 1].end < m.index) {
			suites.pop();
		}
		const name = unquote(m[2]);
		if (m[1] === 'suite') {
			suites.push({ name, end });
		} else {
			yield { suite: suites.map((s) => s.name).join(' › '), name, body: source.slice(open, end + 1) };
			opener.lastIndex = end;
		}
	}
}

export function extractCases(source, file) {
	const cases = [];
	const skipped = [];
	for (const t of testBlocks(source)) {
		const where = `${file} › ${t.suite} › ${t.name}`;
		const builds = [...t.body.matchAll(new RegExp(String.raw`createTextBuffer\(\s*\[((?:\s*(?:${STR}|[A-Za-z_]\w*)\s*,?)*)\]\s*(?:,\s*(true|false))?\s*\)`, 'g'))];
		// `let str = '';` then `createTextBuffer([str])`: the literal the name starts as.
		const value = (item) => {
			if (/^['"]/.test(item)) {
				return unquote(item);
			}
			const decl = t.body.match(new RegExp(String.raw`(?:let|const)\s+${item}\s*=\s*(${STR})\s*;`));
			return decl ? unquote(decl[1]) : undefined;
		};
		const calls = (t.body.match(/\.(insert|delete)\(/g) || []).length;
		const ops = [...t.body.matchAll(new RegExp(String.raw`\.(insert|delete)\(\s*(\d+)\s*,\s*(${STR}|\d+)\s*\)`, 'g'))].map((o) =>
			o[1] === 'insert' ? { insert: [Number(o[2]), unquote(o[3])] } : { delete: [Number(o[2]), Number(o[3])] });
		const reason =
			builds.length !== 1 ? `${builds.length} buffers` :
				/\bfor\s*\(|Math\.random|random(Str|Int)\(/.test(t.body) ? 'random or looping' :
					ops.length !== calls ? 'edits that are not literals' :
						null;
		if (reason) {
			skipped.push({ where, reason });
			continue;
		}
		const chunks = [...builds[0][1].matchAll(new RegExp(String.raw`${STR}|[A-Za-z_]\w*`, 'g'))].map((c) => value(c[0]));
		if (chunks.includes(undefined)) {
			skipped.push({ where, reason: 'chunks that are not literals' });
			continue;
		}
		cases.push({ name: where, chunks, normalize_eol: builds[0][2] !== 'false', ops });
	}
	return { cases, skipped };
}
