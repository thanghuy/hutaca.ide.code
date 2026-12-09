#!/usr/bin/env node
// Reads the output of the security-audit skill (findings.json, coverage-ledger.json,
// run-metadata.json) and decides whether the CI job passes.
//
//   node scripts/security-audit-gate.cjs <output-dir> [--fail-on critical|high|medium|low|informational|none]
//
// Prints counts only (never titles, files or payloads): on a public repository the
// job log and the step summary are public, and a confirmed finding is an undisclosed
// vulnerability. The details stay in the report files.
//
// Exit codes: 0 pass, 1 a confirmed finding at or above --fail-on, 2 the audit
// produced no usable output.

"use strict";

const fs = require("fs");
const path = require("path");

const SEVERITIES = ["informational", "low", "medium", "high", "critical"];

function parseArgs(argv) {
  const args = { dir: null, failOn: "high" };
  for (let i = 0; i < argv.length; i++) {
    if (argv[i] === "--fail-on") args.failOn = argv[++i];
    else if (!args.dir) args.dir = argv[i];
    else throw new Error(`unexpected argument ${argv[i]}`);
  }
  if (!args.dir) throw new Error("usage: security-audit-gate.cjs <output-dir> [--fail-on <severity|none>]");
  if (args.failOn !== "none" && !SEVERITIES.includes(args.failOn)) {
    throw new Error(`--fail-on must be one of ${SEVERITIES.join(", ")}, none`);
  }
  return args;
}

function readJson(file) {
  if (!fs.existsSync(file)) return undefined;
  return JSON.parse(fs.readFileSync(file, "utf8"));
}

function countBy(items, key) {
  const counts = new Map();
  for (const item of items) counts.set(key(item), (counts.get(key(item)) || 0) + 1);
  return counts;
}

function main() {
  const args = parseArgs(process.argv.slice(2));
  const summary = [];
  const out = (line = "") => summary.push(line);

  let findings, ledger, metadata;
  try {
    findings = readJson(path.join(args.dir, "findings.json"));
    ledger = readJson(path.join(args.dir, "coverage-ledger.json"));
    metadata = readJson(path.join(args.dir, "run-metadata.json")) || {};
  } catch (err) {
    console.log(`::error::Security audit output is not valid JSON: ${err.message}`);
    return 2;
  }
  if (!Array.isArray(findings)) {
    console.log("::error::The security audit produced no findings.json: the run did not finish. See the log of the audit step.");
    return 2;
  }

  const confirmed = findings.filter((f) => f.verdict === "confirmed");
  const bySeverity = countBy(confirmed, (f) => f.severity && f.severity.overall_severity);
  const byVerdict = countBy(findings, (f) => f.verdict);

  out("## Security audit");
  out();
  out(`Profile: \`${metadata.profile || "?"}\` · run status: \`${metadata.run_status || "?"}\`` +
    (metadata.incomplete_reason ? ` (${metadata.incomplete_reason})` : "") +
    (Array.isArray(metadata.scope_paths) && metadata.scope_paths.length ? ` · scoped to ${metadata.scope_paths.length} path(s)` : ""));
  out();
  out("| Confirmed critical | Confirmed high | Confirmed medium | Confirmed low | Confirmed informational | Needs validation | Rejected |");
  out("|---|---|---|---|---|---|---|");
  out(`| ${["critical", "high", "medium", "low", "informational"].map((s) => bySeverity.get(s) || 0).join(" | ")} | ` +
    `${byVerdict.get("needs_validation") || 0} | ${byVerdict.get("rejected") || 0} |`);

  if (Array.isArray(ledger)) {
    const byStatus = countBy(ledger, (u) => u.status);
    out();
    out(`Coverage units: ${ledger.length} (` +
      [...byStatus.entries()].sort().map(([s, n]) => `${s} ${n}`).join(", ") + ")");
  }

  let code = 0;
  if (args.failOn !== "none") {
    const threshold = SEVERITIES.indexOf(args.failOn);
    const failing = confirmed.filter((f) => SEVERITIES.indexOf(f.severity && f.severity.overall_severity) >= threshold);
    if (failing.length) {
      console.log(`::error::${failing.length} confirmed finding(s) at severity ${args.failOn} or above. Details are in the audit report, not in this log.`);
      code = 1;
    }
  }
  if (metadata.run_status && metadata.run_status !== "complete") {
    console.log(`::warning::The security audit ended as "${metadata.run_status}"${metadata.incomplete_reason ? `: ${metadata.incomplete_reason}` : ""}. Its coverage is partial.`);
  }

  out();
  out(code ? `**Failed**: confirmed finding(s) at \`${args.failOn}\` or above.` : `**Passed** (fails on \`${args.failOn}\`).`);
  out();
  out("Details are in the report files (artifact `security-audit-report`), never in this summary.");

  const text = summary.join("\n") + "\n";
  process.stdout.write(text);
  if (process.env.GITHUB_STEP_SUMMARY) fs.appendFileSync(process.env.GITHUB_STEP_SUMMARY, text);
  return code;
}

try {
  process.exit(main());
} catch (err) {
  console.error(err.message);
  process.exit(2);
}
