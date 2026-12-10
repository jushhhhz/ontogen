import * as esbuild from 'esbuild';
import fs from 'node:fs';
import path from 'node:path';

const res = await esbuild.build({
  entryPoints: ['src/review.ts'],
  bundle: true,
  format: 'iife',
  minify: true,
  write: false,
});

const js = res.outputFiles[0].text;
const html = `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width,initial-scale=1" />
<title>Ontogen Review</title>
<style>
  body { margin: 0; padding: 12px; font-family: var(--font-sans, system-ui, sans-serif); background: var(--color-background-primary, #fff); color: var(--color-text-primary, #1f1f1f); font-size: 13px; }
  .card { border: 1px solid var(--color-border-primary, #d0d7de); border-radius: 8px; padding: 12px; background: var(--color-background-secondary, #f6f8fa); }
  .row { display: flex; justify-content: space-between; align-items: center; gap: 8px; flex-wrap: wrap; }
  .title { font-weight: 700; font-size: 14px; margin-right: 6px; }
  .meta { display: flex; gap: 12px; margin: 8px 0; font-size: 12px; color: var(--color-text-secondary, #57606a); }
  .section { margin-top: 10px; }
  .label { font-weight: 600; margin-bottom: 4px; font-size: 12px; }
  .diff { margin: 0; padding: 8px; border-radius: 6px; background: var(--color-background-primary, #fff); border: 1px solid var(--color-border-primary, #d0d7de); overflow-x: auto; font-size: 12px; line-height: 1.4; }
  .diff-add { color: var(--color-text-success, #1a7f37); }
  .diff-del { color: var(--color-text-danger, #cf222e); }
  .diff-hunk { color: var(--color-text-secondary, #57606a); }
  table { width: 100%; border-collapse: collapse; font-size: 12px; }
  th, td { text-align: left; padding: 4px 6px; border-bottom: 1px solid var(--color-border-primary, #d0d7de); }
  .badge { display: inline-block; padding: 2px 6px; border-radius: 999px; font-size: 11px; border: 1px solid var(--color-border-primary, #d0d7de); }
  .badge.ok { color: var(--color-text-success, #1a7f37); border-color: var(--color-text-success, #1a7f37); }
  .badge.bad { color: var(--color-text-danger, #cf222e); border-color: var(--color-text-danger, #cf222e); }
  .actions { display: flex; gap: 8px; margin-top: 12px; }
  .btn { padding: 6px 12px; border-radius: 6px; border: 1px solid var(--color-border-primary, #d0d7de); background: var(--color-background-primary, #fff); color: var(--color-text-primary, #1f1f1f); cursor: pointer; font-weight: 600; font-size: 12px; }
  .btn.primary { background: #1f6feb; color: #fff; border-color: #1f6feb; }
  .btn:disabled { opacity: 0.45; cursor: not-allowed; }
  .status { margin-top: 8px; padding: 6px 8px; border-radius: 6px; font-size: 12px; white-space: pre-wrap; }
  .status.ok { border: 1px solid var(--color-text-success, #1a7f37); }
  .status.bad { border: 1px solid var(--color-text-danger, #cf222e); }
  .muted { color: var(--color-text-secondary, #57606a); }
</style>
</head>
<body>
<div id="app"></div>
<script>${js}</script>
</body>
</html>`;

fs.mkdirSync('dist', { recursive: true });
fs.writeFileSync(path.join('dist', 'review.html'), html, 'utf8');
console.log('Built dist/review.html:', html.length, 'bytes');
