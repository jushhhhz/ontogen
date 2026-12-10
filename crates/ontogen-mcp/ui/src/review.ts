import {
  App,
  applyDocumentTheme,
  applyHostStyleVariables,
} from '@modelcontextprotocol/ext-apps';

const root = document.getElementById('app')!;
const app = new App({ name: 'Ontogen Review', version: '0.4.0' }, {});

let currentData: any = null;

function esc(s: unknown): string {
  return String(s ?? '')
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;');
}

function renderDiff(diff: string): string {
  if (!diff) return '<div class="muted">No diff available.</div>';
  return diff
    .split('\n')
    .map((line) => {
      const cls = line.startsWith('+') && !line.startsWith('+++')
        ? 'diff-add'
        : line.startsWith('-') && !line.startsWith('---')
        ? 'diff-del'
        : line.startsWith('@@')
        ? 'diff-hunk'
        : 'diff-ctx';
      return `<div class="${cls}">${esc(line)}</div>`;
    })
    .join('');
}

function render(data: any, statusMsg = '', statusOk = true) {
  currentData = data;
  if (!data) {
    root.innerHTML = '<div class="card">Loading Ontogen review...</div>';
    return;
  }

  const blocked = data.approval_blocked_reason;
  const evals: any[] = Array.isArray(data.evaluations) ? data.evaluations : [];
  const qualEval = evals.find((e) => e.qualified === true);
  const metrics = data.metrics || {};
  const checks: any[] = Array.isArray(data.checks) ? data.checks : [];

  const evalRows = evals
    .map(
      (e) => `<tr>
        <td><code>${esc(e.id)}</code></td>
        <td>+${esc(e.improvements ?? 0)}</td>
        <td>${esc(e.candidate_failures ?? 0)}</td>
        <td><span class="badge ${e.qualified ? 'ok' : 'bad'}">${e.qualified ? 'Qualified' : 'Blocked'}</span></td>
      </tr>`
    )
    .join('');

  const checkRows = checks
    .map((c) => `<li><code>${esc(c.id)}</code> — ${esc(c.description || '')}</li>`)
    .join('');

  root.innerHTML = `
    <div class="card">
      <div class="row">
        <div>
          <span class="title">${esc(data.id)}</span>
          <span class="badge">${esc(data.workflow || 'code-verification')}</span>
        </div>
        <span class="badge ${blocked ? 'bad' : 'ok'}">${blocked ? esc(blocked) : 'Ready to Approve'}</span>
      </div>

      <div class="meta">
        <span>Items: <b>${esc(metrics.checklist_items ?? 0)}/15</b></span>
        <span>Char Delta: <b>${(metrics.char_delta ?? 0) >= 0 ? '+' : ''}${esc(metrics.char_delta ?? 0)}</b></span>
        ${metrics.bloat_warning ? '<span class="badge bad">Bloat Warning</span>' : ''}
      </div>

      <div class="section">
        <div class="label">Unified Diff (${esc(data.baseline || 'baseline-v1')} → ${esc(data.id)})</div>
        <pre class="diff">${renderDiff(data.diff || '')}</pre>
      </div>

      ${checks.length ? `<div class="section"><div class="label">Mechanical Checks (${checks.length})</div><ul>${checkRows}</ul></div>` : ''}

      <div class="section">
        <div class="label">Paired Evaluations (${evals.length})</div>
        ${evals.length ? `<table><thead><tr><th>ID</th><th>Improvements</th><th>Failures</th><th>Gate</th></tr></thead><tbody>${evalRows}</tbody></table>` : '<div class="muted">No evaluations recorded yet.</div>'}
      </div>

      <div class="actions">
        <button id="btn-approve" class="btn primary" ${!qualEval || blocked ? 'disabled' : ''}>Approve &amp; Export</button>
        <button id="btn-rollback" class="btn" ${!data.active_revision || data.active_revision === 'baseline-v1' ? 'disabled' : ''}>Rollback to baseline-v1</button>
      </div>
      ${statusMsg ? `<div class="status ${statusOk ? 'ok' : 'bad'}">${esc(statusMsg)}</div>` : ''}
    </div>
  `;

  document.getElementById('btn-approve')?.addEventListener('click', async () => {
    if (!qualEval) return;
    try {
      const res: any = await app.callServerTool({
        name: 'ontogen_app_approve',
        arguments: {
          workspace: data.workspace,
          candidate: data.id,
          evaluation: qualEval.id,
          export: true,
        },
      });
      const txt = res?.content?.[0]?.text || 'Approved.';
      render(currentData, txt, !res?.isError);
    } catch (err: any) {
      render(currentData, String(err?.message || err), false);
    }
  });

  document.getElementById('btn-rollback')?.addEventListener('click', async () => {
    try {
      const res: any = await app.callServerTool({
        name: 'ontogen_app_rollback',
        arguments: {
          workspace: data.workspace,
          workflow: data.workflow || 'code-verification',
          revision: data.active_revision,
          to: 'baseline-v1',
          reason: 'Rolled back from Ontogen Review UI',
          export: true,
        },
      });
      const txt = res?.content?.[0]?.text || 'Rolled back.';
      render(currentData, txt, !res?.isError);
    } catch (err: any) {
      render(currentData, String(err?.message || err), false);
    }
  });
}

app.ontoolinput = () => render(null);
app.ontoolresult = (result: any) => {
  render(result?.structuredContent || null);
};
app.onhostcontextchanged = (ctx: any) => {
  if (ctx?.theme) applyDocumentTheme(ctx.theme);
  if (ctx?.styles?.variables) applyHostStyleVariables(ctx.styles.variables);
};

(async () => {
  await app.connect();
  const ctx = app.getHostContext();
  if (ctx?.theme) applyDocumentTheme(ctx.theme);
  if (ctx?.styles?.variables) applyHostStyleVariables(ctx.styles.variables);
})();
