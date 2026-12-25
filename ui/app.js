/* global window, document */
'use strict';

const invoke = window.__TAURI__ && (window.__TAURI__.core?.invoke || window.__TAURI__.invoke);
const view = document.getElementById('view');
const toastEl = document.getElementById('toast');

const app = {
  info: null,
  rubric: null,
  topics: [],
  detail: null,
  tab: 'content',
  rounds: [],
  reviewSubs: {},
  ownerResponses: {},
  decisions: [],
  lastPack: null,
  lastReport: null,
  lastBackup: null,
  lastRestore: null,
  pendingRestore: null,
  backups: [],
  audit: [],
  verify: null,
  aiStatus: null,
  aiDraft: null,
  draft: null,
  draftLoaded: false,
  newDraft: null,
  reviewer: { pack: null, packText: '', computed: null, resultPath: null, stoppedEarly: false, draft: null },
  reviewerLocalPacks: [],
};

let draftTimer = null;
let draftSaveSeq = 0;
let reviewerDraftTimer = null;
let reviewerDraftSeq = 0;

const STATE_LABELS = {
  draft: '编制中',
  gate_failed: '门槛未通过',
  gate_passed: '可自评',
  self_scored: '已自评',
  in_review: '评审中',
  review_closed: '已评审',
  decided: '已决定',
  parked: '暂缓',
  archived: '已归档',
};

const BAND_LABELS = {
  A: 'A · 可进入方案设计',
  B: 'B · 修改后复评',
  C: 'C · 暂缓',
};

const ACTION_LABELS = {
  TOPIC_CREATED: '创建候选题',
  VERSION_CREATED: '创建新版本',
  GATE_SUBMITTED: '提交门槛',
  ASSESSMENT_SUBMITTED: '提交自评',
  OWNER_RESPONSE_ADDED: '选题人回应',
  DECISION_RECORDED: '记录最终决定',
  REPORT_EXPORTED: '导出单题报告',
  BACKUP_EXPORTED: '导出整库备份',
  BACKUP_RESTORED: '从备份恢复',
  REVIEW_OPENED: '发起评审',
  PACK_EXPORTED: '导出评审包',
  REVIEWER_SUBMITTED: '评审人提交',
  REVIEW_CLOSED: '关闭评审轮次',
  AI_RUN: 'AI 辅助调用',
};

const ACTOR_LABELS = { owner: '选题人' };
const ENTITY_TYPE_LABELS = {
  topic: '候选题',
  topic_version: '版本',
  assessment: '评估',
  review_round: '评审轮次',
  reviewer_assignment: '评审人任务',
  owner_response: '选题人回应',
  decision: '最终决定',
  backup: '备份',
  ai_run: 'AI 调用',
};

function auditActor(actor) {
  if (ACTOR_LABELS[actor]) return ACTOR_LABELS[actor];
  if (String(actor).startsWith('reviewer:')) return `评审人 ${String(actor).slice('reviewer:'.length)}`;
  return actor;
}

function auditEntity(entityType) {
  return ENTITY_TYPE_LABELS[entityType] || entityType;
}

const OVERALL_LABELS = {
  continue: '建议继续',
  revise: '修改后复评',
  park: '暂缓',
  '': '未填写',
};

const DISPOSITION_LABELS = { accept: '采纳', partial: '部分采纳', reject: '不采纳' };
const DECISION_LABELS = { continue: '继续', revise: '修改后复评', park: '暂缓', archive: '归档' };

const AI_MODELS = [
  { label: 'DeepSeek · deepseek-chat', base_url: 'https://api.deepseek.com', model: 'deepseek-chat' },
  { label: 'DeepSeek · deepseek-reasoner', base_url: 'https://api.deepseek.com', model: 'deepseek-reasoner' },
  { label: '通义千问 · qwen-plus', base_url: 'https://dashscope.aliyuncs.com/compatible-mode/v1', model: 'qwen-plus' },
  { label: '通义千问 · qwen-turbo', base_url: 'https://dashscope.aliyuncs.com/compatible-mode/v1', model: 'qwen-turbo' },
  { label: 'Kimi · moonshot-v1-8k', base_url: 'https://api.moonshot.cn/v1', model: 'moonshot-v1-8k' },
  { label: 'OpenAI · gpt-4o-mini', base_url: 'https://api.openai.com/v1', model: 'gpt-4o-mini' },
  { label: 'OpenAI · gpt-4o', base_url: 'https://api.openai.com/v1', model: 'gpt-4o' },
];

function esc(value) {
  return String(value ?? '')
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;')
    .replaceAll("'", '&#39;');
}

function fmt(iso) {
  if (!iso) return '—';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  return d.toLocaleString('zh-CN', { hour12: false });
}

function oneDecimal(v) {
  if (v === null || v === undefined || Number.isNaN(Number(v))) return '—';
  return Number(v).toFixed(1);
}

function filePickRow(id, label, accept) {
  return `<div class="file-row">
    <button type="button" class="btn small" data-file-target="${id}">${label}</button>
    <span class="file-name" id="${id}-name">未选择文件</span>
    <input type="file" id="${id}" class="file-input-hidden" accept="${accept}" />
  </div>`;
}

async function saveInternalCopy(source, defaultName) {
  const dialog = window.__TAURI__ && window.__TAURI__.dialog;
  if (!dialog || !dialog.save) { toast('当前环境没有另存为对话框', 'error'); return; }
  const destination = await dialog.save({ title: '另存为', defaultPath: defaultName });
  if (!destination) return;
  await invoke('file_save_copy', { source, destination });
  toast('已另存', 'ok');
}

function errorText(err) {
  if (typeof err === 'string') {
    try { err = JSON.parse(err); } catch { return err; }
  }
  if (err && typeof err === 'object') {
    const code = err.code ? `[${err.code}] ` : '';
    const fields = Array.isArray(err.fields) && err.fields.length
      ? `（${err.fields.join('、')}）`
      : '';
    const msg = err.message || JSON.stringify(err);
    return `${code}${msg}${fields}`;
  }
  return String(err);
}

let toastTimer = null;
function toast(message, kind = 'info') {
  toastEl.textContent = message;
  toastEl.className = `toast show ${kind === 'error' ? 'error' : kind === 'ok' ? 'ok' : ''}`;
  if (toastTimer) clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { toastEl.className = 'toast'; }, 4500);
}

function setTopbar(eyebrow, title, showNew = true) {
  document.getElementById('eyebrow').textContent = eyebrow;
  document.getElementById('viewTitle').textContent = title;
  document.getElementById('newBtn').style.display = showNew ? '' : 'none';
}

function setNav(name) {
  document.querySelectorAll('.nav-btn').forEach((b) => {
    b.classList.toggle('active', b.dataset.nav === name);
  });
}

let windowModeName = null;

function afterLayout() {
  return new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
}

function setWindowMode(mode) {
  if (windowModeName === mode) return;
  windowModeName = mode;
  invoke('window_mode', { mode })
    .then(afterLayout)
    .then(() => invoke('window_recenter'))
    .catch((err) => {
      windowModeName = null;
      toast(errorText(err), 'error');
    });
}

function setMode(mode) {
  document.body.dataset.mode = mode;
  if (mode === 'start') setWindowMode('identity');
  else if (mode === 'reviewer') setWindowMode(app.reviewer && app.reviewer.pack ? 'main' : 'chooser');
  else setWindowMode('main');
}

function startView() {
  return `
    <section class="start-screen" data-tauri-drag-region="deep">
      <h1 class="start-title">选择身份</h1>
      <div class="role-choice-row">
        <button class="btn role-choice" data-action="choose-owner">我是选题人</button>
        <button class="btn role-choice" data-action="choose-reviewer">我是评审人</button>
      </div>
    </section>`;
}

function showStart() {
  setMode('start');
  app.detail = null;
  app.topics = [];
  app.tab = 'content';
  app.rounds = [];
  app.reviewSubs = {};
  app.ownerResponses = {};
  app.decisions = [];
  app.audit = [];
  app.verify = null;
  app.aiStatus = null;
  app.aiDraft = null;
  app.draft = null;
  app.draftLoaded = false;
  app.newDraft = null;
  if (draftTimer) { clearTimeout(draftTimer); draftTimer = null; }
  draftSaveSeq++;
  if (reviewerDraftTimer) { clearTimeout(reviewerDraftTimer); reviewerDraftTimer = null; }
  reviewerDraftSeq++;
  app.lastPack = null;
  app.lastReport = null;
  app.lastBackup = null;
  app.lastRestore = null;
  app.pendingRestore = null;
  app.backups = [];
  app.reviewer = { pack: null, packText: '', computed: null, resultPath: null, stoppedEarly: false, draft: null };
  if (toastTimer) clearTimeout(toastTimer);
  toastEl.className = 'toast';
  setTopbar('', '', false);
  setNav('');
  view.innerHTML = startView();
  window.scrollTo(0, 0);
}

function defaultContent() {
  return {
    title: '',
    question: '',
    phenomenon: '',
    pico: { population: '', intervention: '', comparison: '', outcome: '', time: '' },
    evidence_notes: '',
    outcome_def: '',
    sample_basis: '',
    ethics_path: '',
    journal_target: '',
    notes: '',
  };
}

function contentFields(c) {
  const p = c.pico || {};
  return `
    <div class="card">
      <div class="form-grid">
        <div class="field span-2">
          <label>短标题 <span class="hint">必填 · 40 字以内</span></label>
          <input type="text" name="title" maxlength="40" value="${esc(c.title)}" placeholder="例：风险分层结构化交接方案" required />
        </div>
        <div class="field span-2">
          <label>一句话研究问题 <span class="hint">对象 + 干预/因素 + 主要结局</span></label>
          <textarea name="question" placeholder="例：在……患者中，……方案能否改善……？">${esc(c.question)}</textarea>
        </div>
        <div class="field span-2">
          <label>临床现象 / 问题来源</label>
          <textarea name="phenomenon">${esc(c.phenomenon)}</textarea>
        </div>
        <div class="field">
          <label>P · 研究对象</label>
          <input type="text" name="pico_population" value="${esc(p.population)}" />
        </div>
        <div class="field">
          <label>I · 干预或研究因素</label>
          <input type="text" name="pico_intervention" value="${esc(p.intervention)}" />
        </div>
        <div class="field">
          <label>C · 比较对象</label>
          <input type="text" name="pico_comparison" value="${esc(p.comparison)}" />
        </div>
        <div class="field">
          <label>O · 结局指标</label>
          <input type="text" name="pico_outcome" value="${esc(p.outcome)}" />
        </div>
        <div class="field">
          <label>T · 时间 / 场景</label>
          <input type="text" name="pico_time" value="${esc(p.time)}" />
        </div>
        <div class="field">
          <label>目标期刊</label>
          <input type="text" name="journal_target" value="${esc(c.journal_target)}" />
        </div>
        <div class="field span-2">
          <label>证据与文献对比 <span class="hint">3 篇最相近文献、指南/系统评价、差异</span></label>
          <textarea name="evidence_notes">${esc(c.evidence_notes)}</textarea>
        </div>
        <div class="field">
          <label>主要结局定义</label>
          <textarea name="outcome_def">${esc(c.outcome_def)}</textarea>
        </div>
        <div class="field">
          <label>样本量依据 / 数据来源</label>
          <textarea name="sample_basis">${esc(c.sample_basis)}</textarea>
        </div>
        <div class="field">
          <label>伦理审查路径</label>
          <textarea name="ethics_path">${esc(c.ethics_path)}</textarea>
        </div>
        <div class="field">
          <label>备注</label>
          <textarea name="notes">${esc(c.notes)}</textarea>
        </div>
      </div>
    </div>`;
}

function readContentForm(form) {
  const val = (name) => {
    const el = form.elements.namedItem(name);
    return el ? String(el.value || '').trim() : '';
  };
  return {
    title: val('title'),
    question: val('question'),
    phenomenon: val('phenomenon'),
    pico: {
      population: val('pico_population'),
      intervention: val('pico_intervention'),
      comparison: val('pico_comparison'),
      outcome: val('pico_outcome'),
      time: val('pico_time'),
    },
    evidence_notes: val('evidence_notes'),
    outcome_def: val('outcome_def'),
    sample_basis: val('sample_basis'),
    ethics_path: val('ethics_path'),
    journal_target: val('journal_target'),
    notes: val('notes'),
  };
}

function draftClearTimer() {
  if (draftTimer) {
    clearTimeout(draftTimer);
    draftTimer = null;
  }
}

function contentIsBlankForDraft(c) {
  const p = c.pico || {};
  return ['title', 'question', 'phenomenon', 'evidence_notes', 'outcome_def', 'sample_basis', 'ethics_path', 'journal_target', 'notes']
    .every((k) => !String(c[k] || '').trim())
    && ['population', 'intervention', 'comparison', 'outcome', 'time'].every((k) => !String(p[k] || '').trim());
}

function draftBanner(d, current) {
  const draft = app.draft;
  if (!draft) return '';
  const stale = draft.base_version_id !== current.id;
  if (stale && !app.draftLoaded) {
    const old = d.versions.find((v) => v.id === draft.base_version_id);
    return `<div class="notice draft-banner"><strong>有一份暂存草稿，基于旧版本${old ? ' v' + old.version_no : ''}</strong>；当前已是 v${current.version_no}，没有自动载入。<div class="inline-actions"><button type="button" class="btn small" data-action="load-stale-draft">载入草稿</button><button type="button" class="btn small" data-action="discard-draft">丢弃</button></div></div>`;
  }
  return `<div class="notice ok draft-banner">当前显示的是暂存草稿（上次暂存 ${esc(fmt(draft.updated_at))}），还没有保存为正式版本。${stale ? '它基于旧版本，请核对后再保存。' : ''}<div class="inline-actions"><button type="button" class="btn small" data-action="discard-draft">丢弃草稿</button></div></div>`;
}

async function saveDraftNow(manual = false) {
  draftClearTimer();
  const form = document.getElementById('content-form');
  if (!form) return false;
  const isNew = form.dataset.mode === 'new';
  if (!isNew && app.draft && !app.draftLoaded) {
    if (manual) toast('请先处理这份旧版草稿', 'error');
    return false;
  }
  const content = readContentForm(form);
  if (isNew && contentIsBlankForDraft(content) && !app.newDraft) {
    if (manual) toast('还没有内容可暂存', 'info');
    return false;
  }
  if (!isNew && !app.draft) {
    const cur = currentVersion(app.detail);
    if (cur && contentMatchesCurrent(content, cur.content)) {
      if (manual) toast('内容没有变化', 'info');
      return false;
    }
  }
  const key = isNew ? '__new__' : app.detail.topic.id;
  const baseVersion = isNew ? null : app.detail.topic.current_version_id;
  const seq = ++draftSaveSeq;
  try {
    const rec = await invoke('draft_save', { draft_key: key, base_version_id: baseVersion, content });
    if (seq !== draftSaveSeq || document.getElementById('content-form') !== form) return true;
    if (isNew) app.newDraft = rec;
    else {
      app.draft = rec;
      app.draftLoaded = true;
    }
    const indicator = document.getElementById('draft-status');
    if (indicator) indicator.textContent = `已暂存 ${fmt(rec.updated_at)}`;
    if (manual) toast('已暂存', 'ok');
    return true;
  } catch (err) {
    if (seq === draftSaveSeq) {
      const indicator = document.getElementById('draft-status');
      if (indicator) indicator.textContent = '暂存失败';
      if (manual) toast(errorText(err), 'error');
    }
    return false;
  }
}

function contentMatchesCurrent(content, stored) {
  const p = content.pico || {};
  const sp = (stored && stored.pico) || {};
  const keys = ['title', 'question', 'phenomenon', 'evidence_notes', 'outcome_def', 'sample_basis', 'ethics_path', 'journal_target', 'notes'];
  const pkeys = ['population', 'intervention', 'comparison', 'outcome', 'time'];
  const same = (a, b) => String(a || '').trim() === String(b || '').trim();
  return keys.every((k) => same(content[k], stored && stored[k]))
    && pkeys.every((k) => same(p[k], sp[k]));
}

function scheduleDraftSave() {
  if (!document.getElementById('content-form')) return;
  draftClearTimer();
  draftTimer = setTimeout(() => {
    draftTimer = null;
    saveDraftNow(false);
  }, 700);
}

function currentVersion(d) {
  if (!d || !d.versions || d.versions.length === 0) return null;
  return d.versions.find((v) => v.id === d.topic.current_version_id) || d.versions[0];
}

function latestSelf(d, versionId) {
  const list = (d.assessments || []).filter(
    (a) => a.kind === 'self' && a.topic_version_id === versionId
  );
  list.sort((a, b) => String(a.created_at).localeCompare(String(b.created_at)));
  return list.length ? list[list.length - 1] : null;
}

function statePill(state) {
  return `<span class="pill ${esc(state)}">${esc(STATE_LABELS[state] || state)}</span>`;
}

async function showList() {
  setMode('owner');
  if (draftTimer) { clearTimeout(draftTimer); draftTimer = null; }
  draftSaveSeq++;
  app.draft = null;
  app.draftLoaded = false;
  try {
    app.topics = await invoke('topic_list');
  } catch (err) {
    toast(errorText(err), 'error');
    return;
  }
  try {
    app.newDraft = await invoke('draft_get', { draft_key: '__new__' });
  } catch {
    app.newDraft = null;
  }
  app.detail = null;
  app.rounds = [];
  app.reviewSubs = {};
  app.ownerResponses = {};
  app.decisions = [];
  app.lastPack = null;
  app.lastReport = null;
  setTopbar('个人选题评审工作台', '候选题', true);
  setNav('topics');
  const newDraftNotice = app.newDraft ? `<div class="notice draft-banner"><strong>有未完成的新建候选题草稿</strong> · 上次暂存 ${esc(fmt(app.newDraft.updated_at))}<div class="inline-actions"><button class="btn small" data-action="resume-new-draft">继续填写</button><button class="btn small" data-action="discard-new-draft">丢弃</button></div></div>` : '';

  if (app.topics.length === 0) {
    view.innerHTML = `${newDraftNotice}
      <div class="empty">
        <h2>还没有候选题</h2>
        <p class="muted">从一条临床现象开始，先写下来，再逐项论证。</p>
        <button class="btn primary" data-action="new-topic">＋ 新建第一个候选题</button>
      </div>`;
    return;
  }

  const rows = app.topics.map((t) => `
    <tr class="topic-row" data-action="open-topic" data-id="${esc(t.id)}">
      <td class="code">${esc(t.code)}</td>
      <td><strong>${esc(t.title || '（无标题）')}</strong></td>
      <td>${statePill(t.state)}</td>
      <td class="muted small">${esc(fmt(t.updated_at))}</td>
    </tr>`).join('');

  view.innerHTML = `${newDraftNotice}
    <div class="card">
      <div class="card-head">
        <div>
          <h2>候选题库</h2>
        </div>
        <span class="pill">${app.topics.length} 个候选题</span>
      </div>
      <div class="table-wrap">
        <table>
          <thead><tr><th>编号</th><th>候选题</th><th>状态</th><th>最近更新</th></tr></thead>
          <tbody>${rows}</tbody>
        </table>
      </div>
    </div>
    <div class="footer-note corner-note">仅供内部测试</div>`;
}

async function showNew() {
  setMode('owner');
  if (draftTimer) { clearTimeout(draftTimer); draftTimer = null; }
  draftSaveSeq++;
  app.detail = null;
  app.rounds = [];
  app.reviewSubs = {};
  app.ownerResponses = {};
  app.decisions = [];
  app.lastPack = null;
  app.lastReport = null;
  app.tab = 'content';
  app.draft = null;
  app.draftLoaded = false;
  try {
    app.newDraft = await invoke('draft_get', { draft_key: '__new__' });
  } catch {
    app.newDraft = null;
  }
  const draftContent = app.newDraft ? app.newDraft.content : null;
  setTopbar('新建候选题', '填写论证材料', false);
  setNav('topics');
  view.innerHTML = `
    ${app.newDraft ? `<div class="notice ok draft-banner">已恢复新建草稿（上次暂存 ${esc(fmt(app.newDraft.updated_at))}）。<div class="inline-actions"><button class="btn small" type="button" data-action="discard-new-draft">丢弃草稿</button></div></div>` : ''}
    <form id="content-form" data-mode="new">
      ${contentFields(draftContent || defaultContent())}
      <div class="card footer-card">
        <div class="inline-actions">
          <button class="btn primary" type="submit">保存候选题</button>
          <button class="btn" type="button" data-action="draft-save-now">暂存</button>
          <span id="draft-status" class="draft-status">${app.newDraft ? `已暂存 ${esc(fmt(app.newDraft.updated_at))}` : ''}</span>
          <button class="btn" type="button" data-action="back-list">取消</button>
        </div>
      </div>
    </form>`;
  window.scrollTo(0, 0);
}

function contentTab(d, current) {
  const usingDraft = !!(app.draft && app.draftLoaded);
  const c = usingDraft ? (app.draft.content || {}) : (current.content || {});
  const tags = d.versions.map((v) => `
    <div class="small">
      <span class="code">v${v.version_no}</span>
      <span class="muted">${esc(fmt(v.created_at))}</span>
      ${v.change_note ? ` · ${esc(v.change_note)}` : ''}
      <span class="muted"> · ${esc(String(v.content_sha256).slice(0, 10))}…</span>
    </div>`).join('');
  return `
    ${draftBanner(d, current)}
    <div class="inline-actions">
      <button class="btn small" type="button" data-action="ai-pico-draft">AI 生成 PICO 草稿</button>
      <button class="btn small" type="button" data-action="open-ai">AI 设置</button>
      <button class="btn small" type="button" data-action="draft-save-now">暂存</button>
      <span id="draft-status" class="draft-status">${usingDraft ? `已暂存 ${esc(fmt(app.draft.updated_at))}` : ''}</span>
    </div>
    <div id="ai-draft-slot">${aiDraftCard(current.id)}</div>
    <form id="content-form" data-mode="edit">
      ${contentFields(c)}
      <div class="card footer-card">
        <div class="field">
          <label>版本说明 <span class="hint">保存时生成新版本，不覆盖旧记录</span></label>
          <input type="text" name="version_note" value="修改论证" />
        </div>
        <div class="inline-actions">
          <button class="btn primary" type="submit">保存为新版本</button>
          <span class="form-note">${d.topic.state === 'self_scored' || d.topic.state === 'in_review' ? '当前已有评分：保存新版本后，需要重新过门槛和自评。' : '保存后当前状态会回到“编制中”。'}</span>
        </div>
      </div>
    </form>
    <div class="card flat">
      <h3>版本记录</h3>
      ${tags || '<div class="muted small">暂无版本</div>'}
    </div>`;
}

function gateTab(d, current) {
  const rec = latestSelf(d, current.id);
  const gate = (rec && rec.gate) || {};
  const locked = rec && rec.status === 'submitted';
  const rows = app.rubric.content.gates.map((g) => {
    const cur = gate[g.code] || { value: '', note: '' };
    const options = [
      ['', '请选择'],
      ['pass', '通过'],
      ['fail', '未通过'],
    ];
    if (g.na_allowed) options.push(['na', '不适用']);
    const opts = options.map(([v, label]) =>
      `<option value="${v}" ${cur.value === v ? 'selected' : ''}>${label}</option>`).join('');
    return `
      <div class="gate-row ${cur.value === 'fail' ? 'fail' : cur.value === 'pass' ? 'pass' : ''}" data-gate="${esc(g.code)}">
        <div class="gate-title"><span class="code">${esc(g.code)}</span> ${esc(g.text)}</div>
        <div class="gate-desc">${esc(g.description || '')}</div>
        <div class="gate-controls">
          <select name="gate_${esc(g.code)}" ${locked ? 'disabled' : ''}>${opts}</select>
          <input type="text" name="gn_${esc(g.code)}" value="${esc(cur.note || '')}" placeholder="证据或理由；未通过时必须写" ${locked ? 'disabled' : ''} />
        </div>
      </div>`;
  }).join('');

  const wasFailed = rec && rec.gate_passed === false;
  return `
    <div class="card">
      <h2>门槛自检</h2>
      <p class="muted small">全部通过才能自评；标“不适用”要写理由。</p>
      <form id="gate-form">
        ${rows}
        <div class="inline-actions">
          ${locked ? '<span class="notice">自评已提交，门槛已锁定；要改请新建版本。</span>'
            : '<button class="btn primary" type="submit">保存门槛结果</button>'}
        </div>
      </form>
      ${wasFailed ? '<div class="form-error">门槛尚未通过。请按上面“未通过”项的说明补证据后重新提交。</div>' : ''}
    </div>`;
}

function anchorsHtml(anchors) {
  if (!Array.isArray(anchors) || anchors.length !== 5) return '';
  return `<div class="anchors">${anchors.map((text, i) =>
    `<div class="level">${i}</div><div>${esc(text)}</div>`).join('')}</div>`;
}

function selfTab(d, current) {
  const rec = latestSelf(d, current.id);
  if (!rec) {
    return `<div class="card"><h2>自评</h2><p class="muted">还没有可用的评分。请先完成“门槛”页。</p>
      <button class="btn" data-action="tab" data-tab="gate">去门槛</button></div>`;
  }
  if (rec.status === 'submitted') {
    return `<div class="card"><h2>自评已提交</h2><p class="muted">本版本自评已锁定。结果见“结果”页；如需修改，请保存新版本后重新评估。</p>
      <button class="btn primary" data-action="tab" data-tab="result">查看结果</button></div>`;
  }
  if (rec.gate_passed !== true) {
    return `<div class="card"><h2>自评</h2><div class="form-error">门槛尚未全部通过。先补全门槛证据，再回来评分。</div>
      <button class="btn" data-action="tab" data-tab="gate">去门槛</button></div>`;
  }

  const scores = rec.scores || {};
  const dims = app.rubric.content.dimensions;
  const blocks = dims.map((dim) => {
    const items = app.rubric.content.items.filter((i) => i.dim === dim.code);
    const itemHtml = items.map((item) => {
      const cur = scores[item.code] || {};
      const curScore = cur.score === null || cur.score === undefined ? '' : String(cur.score);
      const curNa = !!cur.na;
      const opts = ['<option value="">—</option>']
        .concat([0, 1, 2, 3, 4].map((n) =>
          `<option value="${n}" ${curScore === String(n) ? 'selected' : ''}>${n}</option>`))
        .join('');
      return `
        <div class="score-item" data-item="${esc(item.code)}">
          <div class="item-title">
            <div class="item-name"><span class="code">${esc(item.code)}</span>　${esc(item.name)}</div>
            <div class="score-controls">
              <select name="score_${esc(item.code)}" data-score ${curNa ? 'disabled' : ''}>${opts}</select>
              <label><input type="checkbox" name="na_${esc(item.code)}" data-na-toggle ${curNa ? 'checked' : ''} ${item.na_allowed ? '' : 'disabled'} /> 不适用</label>
            </div>
          </div>
          <details><summary>查看 0–4 级锚点</summary>${anchorsHtml(item.anchors)}</details>
          <textarea name="ev_${esc(item.code)}" placeholder="证据说明：3–4 分或“不适用”必填">${esc(cur.evidence || '')}</textarea>
        </div>`;
    }).join('');
    return `
      <div class="dim-block">
        <div class="dim-head">
          <h3><span class="code">${esc(dim.code)}</span> ${esc(dim.name)}</h3>
          <span class="muted small">权重 ${(dim.weight_bp / 100).toFixed(0)}%</span>
        </div>
        ${itemHtml}
      </div>`;
  }).join('');

  return `
    <div class="card">
      <h2>自评 · 17 项</h2>
      
      <form id="assessment-form" data-assessment-id="${esc(rec.id)}">
        ${blocks}
        <div class="inline-actions">
          <button class="btn primary" type="submit">提交自评</button>
        </div>
      </form>
    </div>`;
}

function computedOf(rec) {
  if (!rec || !rec.computed) return null;
  return rec.computed.computed || rec.computed;
}

function weakDims(comp) {
  return (comp.dimensions || [])
    .filter((d) => d.mean_04 !== null && d.mean_04 !== undefined)
    .slice()
    .sort((a, b) => a.mean_04 - b.mean_04)
    .slice(0, 2);
}

function resultTab(d, current) {
  const rec = latestSelf(d, current.id);
  if (!rec || rec.status !== 'submitted') {
    return `<div class="card"><h2>结果</h2><p class="muted">还没有已提交的自评，暂时没有结果。</p>
      <button class="btn" data-action="tab" data-tab="self">去自评</button></div>`;
  }
  const comp = computedOf(rec);
  if (!comp) return `<div class="card"><h2>结果</h2><p class="muted">没有找到计算结果。</p></div>`;
  const band = comp.band || '未分档';
  const dims = comp.dimensions || [];
  const bars = dims.map((dm) => {
    const pct = dm.mean_100 === null || dm.mean_100 === undefined ? 0 : Math.max(0, Math.min(100, dm.mean_100));
    const weak = (weakDims(comp).some((w) => w.code === dm.code));
    return `
      <div class="dim-bar-row">
        <div>${esc(dm.code)} ${esc(dm.name)}</div>
        <div class="bar-track"><div class="bar-fill ${weak ? 'weak' : ''}" style="width:${pct}%"></div></div>
        <div class="code">${oneDecimal(dm.mean_04)}</div>
      </div>`;
  }).join('');
  const weakText = weakDims(comp).map((w) => `${esc(w.code)} ${esc(w.name)}（${oneDecimal(w.mean_04)}/4）`).join('、') || '—';
  return `
    <div class="card">
      <div class="card-head">
        <div><h2>筛查结果</h2><div class="muted small">自评提交于 ${esc(fmt(rec.submitted_at))}</div></div>
        <button class="btn small" data-action="tab" data-tab="self">回看自评</button>
      </div>
      <div class="result-top">
        <div class="total-badge">
          <div class="total-num">${oneDecimal(comp.total_100)}</div>
          <div class="muted small">满分 100（决策指数）</div>
          <div class="band">${esc(BAND_LABELS[band] || band)}</div>
        </div>
        <div>
          ${bars}
          <div class="dim-mini"><span>最弱：${weakText}</span><span>最低维度：${oneDecimal(comp.min_dim)} / 4</span></div>
        </div>
      </div>
      ${(comp.warnings || []).length ? `<div class="form-error">${esc((comp.warnings || []).join('；'))}</div>` : ''}
      <div class="notice">内部筛查参考，不是已验证量表；不预测成功。</div>
    </div>`;
}

function dimValue(comp, code) {
  if (!comp) return null;
  const dim = (comp.dimensions || []).find((d) => d.code === code);
  return dim ? dim.mean_04 : null;
}

function commentText(raw) {
  try {
    const parsed = JSON.parse(raw);
    if (parsed && typeof parsed === 'object') return parsed.text || '';
    return String(parsed || '');
  } catch {
    return raw || '';
  }
}

function reviewCompareHtml(subs, selfComp, dims) {
  const scored = subs.filter((s) => !s.stopped_early);
  const stopped = subs.filter((s) => s.stopped_early);
  let html = '';
  if (scored.length > 0) {
    const comps = scored.map((s) => computedOf(s));
    const body = dims.map((dim) => {
      const vals = [selfComp ? dimValue(selfComp, dim.code) : null];
      comps.forEach((c) => vals.push(dimValue(c, dim.code)));
      const nums = vals.filter((v) => v !== null && v !== undefined).map(Number);
      const range = nums.length > 1 ? Math.max(...nums) - Math.min(...nums) : 0;
      return `<tr>
        <td>${esc(dim.name)}</td>
        ${vals.map((v) => `<td>${v === null || v === undefined ? '—' : oneDecimal(v)}</td>`).join('')}
        <td>${range >= 1 ? '⚠ 差异' : ''}</td>
      </tr>`;
    }).join('');
    const subHeads = scored.map((s) => `<th>${esc(s.reviewer_code)}</th>`).join('');
    const subNotes = scored.map((s) => {
      const c = computedOf(s);
      return `<div class="notice">
        <strong>${esc(s.reviewer_code)}</strong>：总分 ${oneDecimal(c?.total_100)}，等级 ${esc(c?.band || '—')}，${esc(OVERALL_LABELS[s.overall_recommendation] || s.overall_recommendation || '未填写')}。
        ${s.comments ? `<div>${esc(commentText(s.comments))}</div>` : ''}
      </div>`;
    }).join('');
    html += `
      <h3>评分对比</h3>
      <div class="table-wrap"><table>
        <thead><tr><th>维度</th><th>自评</th>${subHeads}<th>差异</th></tr></thead>
        <tbody>${body}</tbody>
      </table></div>
      ${subNotes}`;
  }
  if (stopped.length > 0) {
    html += '<h3>门槛异议</h3>' + stopped.map((s) => {
      const text = s.gate_disagreement || '评审人认为门槛未通过。';
      const overall = OVERALL_LABELS[s.overall_recommendation] || s.overall_recommendation || '';
      return `<div class="notice">
        <strong>${esc(s.reviewer_code)}</strong>：提前停止评分（门槛异议）${overall ? `，${esc(overall)}` : ''}。
        <div>${esc(text)}</div>
        ${s.comments ? `<div>${esc(commentText(s.comments))}</div>` : ''}
      </div>`;
    }).join('');
  }
  return html || '<p class="muted small">本轮没有可查看的评审结果。</p>';
}

function ownerResponseBlock(round, subs) {
  if (!subs.length) return '';
  const responses = app.ownerResponses[round.id] || [];
  const blocks = subs.map((s) => {
    const items = responses.filter((r) => r.submission_id === s.submission_id).map((r) => `
      <div class="notice">
        <strong>${esc(DISPOSITION_LABELS[r.disposition] || r.disposition)}</strong>${r.issue_code ? ` · <span class="code">${esc(r.issue_code)}</span>` : ''}：${esc(r.response)}
        <div class="muted small">${esc(fmt(r.created_at))}</div>
      </div>`).join('');
    return `
      <div class="card flat">
        <h3>回应 ${esc(s.reviewer_code)}</h3>
        ${items || '<p class="muted small">还没有回应。</p>'}
        <form class="owner-response-form" data-round-id="${esc(round.id)}" data-submission-id="${esc(s.submission_id)}">
          <div class="form-grid">
            <div class="field">
              <label>对应条目 / 问题（可选）</label>
              <input type="text" name="issue_code" placeholder="例：D1.1、G3 或 整体" />
            </div>
            <div class="field">
              <label>态度</label>
              <select name="disposition">
                <option value="accept">采纳</option>
                <option value="partial">部分采纳</option>
                <option value="reject">不采纳</option>
              </select>
            </div>
            <div class="field span-2">
              <label>回应理由</label>
              <textarea name="response" required placeholder="会怎么处理、为什么不采纳，写一句"></textarea>
            </div>
          </div>
          <button class="btn small" type="submit">保存回应</button>
        </form>
      </div>`;
  }).join('');
  return `<h3>逐条回应</h3>${blocks}`;
}

function decisionBlock(current, rounds) {
  const closed = rounds.find((r) => r.status === 'closed');
  if (!closed) return '';
  const decisions = (app.decisions || []).filter((x) => x.topic_version_id === current.id);
  const last = decisions[0];
  const lastRound = last ? rounds.find((r) => r.id === last.round_id) : null;
  const history = decisions.length > 1
    ? `<details><summary>历史决定 ${decisions.length} 条</summary>${decisions.slice(1).map((d) => `
        <div class="small">${esc(fmt(d.created_at))} · ${esc(DECISION_LABELS[d.decision] || d.decision)} · ${esc(d.rationale)}</div>`).join('')}</details>`
    : '';
  return `
    <div class="card">
      <h2>最终决定</h2>
      ${last ? `<div class="notice">最近记录：<strong>${esc(DECISION_LABELS[last.decision] || last.decision)}</strong>${lastRound ? ` · 第 ${lastRound.round_no} 轮评审` : ''}<div>${esc(last.rationale)}</div><div class="muted small">${esc(fmt(last.created_at))}</div></div>`
        : '<p class="muted small">还没有最终决定。</p>'}
      <form id="decision-form" data-round-id="${esc(closed.id)}">
        <div class="form-grid">
          <div class="field">
            <label>后续决定</label>
            <select name="decision" required>
              <option value="">请选择</option>
              <option value="continue">继续</option>
              <option value="revise">修改后复评</option>
              <option value="park">暂缓</option>
              <option value="archive">归档</option>
            </select>
          </div>
          <div class="field span-2">
            <label>理由</label>
            <textarea name="rationale" required placeholder="为什么做这个决定"></textarea>
          </div>
        </div>
        <button class="btn primary" type="submit">记录最终决定</button>
        <p class="form-note">旧记录会保留。</p>
      </form>
      ${history}
    </div>`;
}

function reviewTab(d, current) {
  const self = latestSelf(d, current.id);
  const selfOk = self && self.status === 'submitted';
  const selfComp = selfOk ? computedOf(self) : null;
  const rounds = (app.rounds || []).filter((r) => r.topic_version_id === current.id);
  const dims = app.rubric.content.dimensions;

  let createBlock = '';
  if (selfOk && !rounds.some((r) => r.status === 'open')) {
    createBlock = `
      <form id="review-create-form" class="card">
        <h2>发起评审</h2>
        <p class="muted small">每个评审人一个代码，最多 3 个，用逗号分隔。</p>
        <div class="field">
          <label>评审人代码</label>
          <input type="text" name="reviewer_codes" value="R1" placeholder="例：R1,R2" />
        </div>
        <div class="inline-actions">
          <button class="btn primary" type="submit">创建评审轮次</button>
        </div>
      </form>`;
  } else if (!selfOk) {
    createBlock = '<div class="notice">先完成本版本自评并提交，才能发起评审。</div>';
  }

  let roundBlocks = '';
  rounds.forEach((round) => {
    const subs = app.reviewSubs[round.id] || [];
    const assignments = round.assignments || [];
    const stateLabel = round.status === 'open' ? '进行中' : round.status === 'closed' ? '已关闭' : '已取消';
    const rows = assignments.map((a) => {
      const submitted = a.status === 'submitted';
      const action = round.status === 'open' && !submitted
        ? `<button class="btn small" data-action="export-pack" data-round="${esc(round.id)}" data-code="${esc(a.reviewer_code)}">导出评审包</button>`
        : '';
      return `<tr>
        <td class="code">${esc(a.reviewer_code)}</td>
        <td>${submitted ? '已提交' : a.status === 'revoked' ? '已撤销' : '待提交'}</td>
        <td>${action}</td>
      </tr>`;
    }).join('');

    let compare = '';
    if (round.status === 'open') {
      const count = assignments.filter((a) => a.status === 'submitted').length;
      compare = count > 0
        ? `<div class="notice">已收到 ${count} 份评审提交。关闭本轮后才显示对比和意见。</div>`
        : '<p class="muted small">还没有提交。</p>';
    } else if (round.status === 'closed') {
      compare = reviewCompareHtml(app.reviewSubs[round.id] || [], selfComp, dims);
    } else {
      compare = '<p class="muted small">本轮已取消。</p>';
    }

    roundBlocks += `
      <div class="card">
        <div class="card-head">
          <div><h2>第 ${round.round_no} 轮评审</h2>
            <div class="muted small">${esc(stateLabel)} · ${esc(fmt(round.created_at))}${round.close_reason ? ` · ${esc(round.close_reason)}` : ''}</div>
          </div>
          ${round.status === 'open' ? `<button class="btn small" data-action="close-round" data-round="${esc(round.id)}">关闭本轮</button>` : ''}
        </div>
        <div class="table-wrap"><table>
          <thead><tr><th>评审人</th><th>状态</th><th>操作</th></tr></thead>
          <tbody>${rows}</tbody>
        </table></div>
        ${compare}
        ${round.status === 'closed' ? ownerResponseBlock(round, subs) : ''}
      </div>`;
  });

  const importBlock = rounds.some((r) => r.status === 'open') ? `
    <div class="card">
      <h3>导入评审结果</h3>
      <p class="muted small">同一评审人不能重复导入。</p>
      ${filePickRow('review-result-file', '选择评审结果文件', '.json,application/json')}
    </div>` : '';

  return `
    ${createBlock}
    ${app.lastPack ? `<div class="notice">评审包已生成：${esc(baseName(app.lastPack))} <button class="btn small" data-action="save-last-pack">另存给评审人…</button></div>` : ''}
    ${roundBlocks}
    ${decisionBlock(current, rounds)}
    ${importBlock}`;
}

function auditView() {
  const verify = app.verify;
  const verifyHtml = verify ? `
    <div class="verify-box ${verify.ok ? '' : 'bad'}">
      <strong>${verify.ok ? '审计链校验通过' : '审计链校验失败'}</strong>
      <span class="muted small"> · ${esc(verify.count)} 条事件 · ${esc(verify.message)}${verify.first_bad_seq ? ` · 首个异常 seq=${verify.first_bad_seq}` : ''}</span>
    </div>` : '';
  const rows = app.audit.map((e) => {
    let pretty = e.payload_json;
    try { pretty = JSON.stringify(JSON.parse(e.payload_json), null, 2); } catch { /* keep raw */ }
    const shortId = e.entity_id ? String(e.entity_id).slice(0, 8) + (String(e.entity_id).length > 8 ? '…' : '') : '';
    return `
      <tr>
        <td class="code audit-seq">${esc(e.seq)}</td>
        <td class="small audit-time">${esc(fmt(e.occurred_at))}</td>
        <td class="small audit-actor">${esc(auditActor(e.actor))}</td>
        <td><strong>${esc(ACTION_LABELS[e.action] || e.action)}</strong><div class="muted small">${esc(auditEntity(e.entity_type))} <span class="mono" title="${esc(e.entity_id || '')}">${esc(shortId)}</span></div></td>
        <td class="code small audit-hash">${esc(String(e.event_hash).slice(0, 12))}…</td>
        <td><details class="audit-payload"><summary>查看载荷</summary><pre>${esc(pretty)}</pre></details></td>
      </tr>`;
  }).join('');
  return `
    <div class="card">
      <div class="card-head">
        <div><h2>事件记录</h2><div class="muted small">共 ${app.audit.length} 条</div></div>
        <button class="btn primary" data-action="verify-audit">校验审计链</button>
      </div>
      ${verifyHtml}
      <div class="table-wrap"><table class="audit-table">
        <thead><tr><th>序号</th><th>时间</th><th>操作者</th><th>动作 / 对象</th><th>事件哈希</th><th>载荷</th></tr></thead>
        <tbody>${rows || '<tr><td colspan="6" class="muted">暂无事件</td></tr>'}</tbody>
      </table></div>
    </div>`;
}

function baseName(path) {
  return String(path || '').split(/[\\/]/).pop() || '';
}

function fmtBytes(n) {
  if (n >= 1048576) return `${(n / 1048576).toFixed(1)} MB`;
  if (n >= 1024) return `${(n / 1024).toFixed(0)} KB`;
  return `${n} B`;
}

const BACKUP_NOTE_LABELS = { daily: '每日自动', manual: '手动', pre_restore: '恢复前快照', file: '备份文件' };

function backupView() {
  const backups = app.backups || [];
  const rows = backups.map((b) => `<tr>
      <td class="small">${esc(fmt(b.created_at))}</td>
      <td>${esc(BACKUP_NOTE_LABELS[b.note] || b.note)}</td>
      <td class="mono small">${esc(b.file_name)}</td>
      <td class="small">${fmtBytes(b.size_bytes)}</td>
      <td>${b.exists
        ? `<button class="btn small" data-action="backup-restore-saved" data-file-name="${esc(b.file_name)}" data-name="${esc(b.file_name)}" data-size="${esc(b.size_bytes)}">恢复</button>`
        : '<span class="fail">文件缺失</span>'}</td>
    </tr>`).join('');
  return `
    ${app.pendingRestore ? `<div class="notice"><strong>已选择：${esc(app.pendingRestore.name)}</strong>（${fmtBytes(app.pendingRestore.size || 0)}）<br />恢复会覆盖当前数据库，并先自动另存当前库。<div class="inline-actions"><button class="btn primary" data-action="backup-restore-confirm">确认恢复</button><button class="btn" data-action="backup-restore-cancel">取消</button></div></div>` : ''}
    ${app.lastRestore ? `<div class="notice ok"><strong>已从备份恢复</strong>：${esc(baseName(app.lastRestore.restored_from))}<div class="muted small">恢复前快照 ${esc(baseName(app.lastRestore.pre_restore_backup))} · ${esc(app.lastRestore.event_count)} 条事件 · 审计链${app.lastRestore.audit_ok ? '通过' : '失败'}</div></div>` : ''}
    <div class="card">
      <div class="card-head">
        <h2>整库备份</h2>
        <button class="btn primary" data-action="backup-export">立即备份</button>
      </div>
      ${app.lastBackup ? `<div class="notice ok">已生成：${esc(baseName(app.lastBackup.path))} · ${esc(app.lastBackup.manifest.event_count)} 条事件</div>` : ''}
      <div class="table-wrap"><table>
        <thead><tr><th>时间</th><th>类型</th><th>文件</th><th>大小</th><th>操作</th></tr></thead>
        <tbody>${rows || '<tr><td colspan="5" class="muted small">还没有备份。</td></tr>'}</tbody>
      </table></div>
    </div>
    <div class="card">
      <h2>从备份文件恢复</h2>
      <p class="muted small">恢复前校验备份并另存当前库；失败会回滚。</p>
      <div class="field">
        <label>备份文件</label>
        ${filePickRow('backup-file', '选择备份文件', '.sqlite,.sqlite3')}
      </div>
    </div>`;
}

async function showBackup() {
  setMode('owner');
  app.detail = null;
  setTopbar('数据安全', '备份与恢复', false);
  setNav('backup');
  try {
    app.backups = await invoke('backup_list');
  } catch (err) {
    app.backups = [];
    toast(errorText(err), 'error');
  }
  view.innerHTML = backupView();
  window.scrollTo(0, 0);
}

function aiDraftCard(versionId) {
  const draft = app.aiDraft;
  if (!draft || draft.topic_version_id !== versionId) return '';
  const p = draft.draft || {};
  const row = (label, value) => `<div class="field"><label>${label}</label><div class="prewrap">${esc(value || '—')}</div></div>`;
  return `
    <div class="card" style="border-left:4px solid var(--gold)">
      <h2>AI PICO 草稿</h2>
      <p class="muted small">AI 草稿，未核实。确认后再点“填入 PICO”。</p>
      <div class="form-grid">
        ${row('P · 研究对象', p.population)}
        ${row('I · 干预或研究因素', p.intervention)}
        ${row('C · 比较对象', p.comparison)}
        ${row('O · 结局指标', p.outcome)}
        ${row('T · 时间 / 场景', p.time)}
      </div>
      <div class="inline-actions">
        <button class="btn primary" type="button" data-action="apply-ai-pico">填入 PICO</button>
        <button class="btn" type="button" data-action="discard-ai-pico">丢弃</button>
      </div>
    </div>`;
}

function aiView() {
  const st = app.aiStatus || { base_url: '', model: '', enabled: false, has_key: false, unlocked: false };
  let selected = AI_MODELS.findIndex((m) => m.base_url === st.base_url && m.model === st.model);
  if (selected < 0) selected = 0;
  const options = AI_MODELS.map((m, i) => `<option value="${i}" ${i === selected ? 'selected' : ''}>${esc(m.label)}</option>`).join('');
  return `
    <div class="card">
      <h2>模型与 API Key</h2>
      <form id="ai-config-form">
        <div class="form-grid">
          <div class="field">
            <label>模型</label>
            <select name="model_key">${options}</select>
          </div>
          <div class="field">
            <label>API Key</label>
            <input type="password" name="api_key" autocomplete="off" placeholder="${st.has_key ? '已保存，留空不更换' : '输入 API Key'}" ${st.has_key ? '' : 'required'} />
          </div>
        </div>
        <div class="inline-actions">
          <button class="btn primary" type="submit">保存</button>
          <button class="btn" type="button" data-action="ai-test" ${st.has_key && st.unlocked ? '' : 'disabled'}>测试连接</button>
          ${st.has_key ? '<button class="btn" type="button" data-action="ai-delete-key">清除 API Key</button>' : ''}
        </div>
        <p class="form-note">${st.has_key ? (st.unlocked ? 'API Key 已保存。' : 'API Key 已保存，但本机自动解锁失败，请重新输入。') : 'API Key 只加密保存在本机。'}</p>
      </form>
    </div>`;
}

async function showAi() {
  setMode('owner');
  app.detail = null;
  setTopbar('AI 辅助', 'AI 设置', false);
  setNav('ai');
  try {
    app.aiStatus = await invoke('ai_status');
  } catch (err) {
    app.aiStatus = null;
    toast(errorText(err), 'error');
  }
  view.innerHTML = aiView();
  window.scrollTo(0, 0);
}

function renderDetail() {
  const d = app.detail;
  if (!d) return;
  setMode('owner');
  const cur = currentVersion(d);
  const draftTitle = app.draft && app.draftLoaded ? (app.draft.content?.title || '') : '';
  const title = draftTitle || (cur && cur.content && cur.content.title) || '未命名候选题';
  setTopbar('个人选题评审工作台', d.topic.code, true);
  setNav('topics');

  const tabs = [
    ['content', '论证材料'],
    ['gate', '门槛'],
    ['self', '自评'],
    ['result', '结果'],
    ['review', '评审'],
  ].map(([id, label]) =>
    `<button class="tab-btn ${app.tab === id ? 'active' : ''}" data-action="tab" data-tab="${id}">${label}</button>`).join('');

  let body = '';
  if (app.tab === 'content') body = contentTab(d, cur);
  else if (app.tab === 'gate') body = gateTab(d, cur);
  else if (app.tab === 'self') body = selfTab(d, cur);
  else if (app.tab === 'review') body = reviewTab(d, cur);
  else body = resultTab(d, cur);

  view.innerHTML = `
    <button class="back-link" data-action="back-list">← 返回候选题列表</button>
    <div class="detail-top">
      <div><h2>${esc(title)}</h2></div>
      <div class="detail-actions">
        ${statePill(d.topic.state)}
        <button class="btn small ai-pico-quick" data-action="ai-pico-draft">AI 生成 PICO 草稿</button>
        <button class="btn small" data-action="export-report">导出报告</button>
      </div>
    </div>
    ${app.lastReport ? `<div class="notice">报告已生成：${esc(baseName(app.lastReport))} <button class="btn small" data-action="view-report">查看报告</button> <button class="btn small" data-action="save-last-report">另存为…</button></div>` : ''}
    <div class="tabs">${tabs}</div>
    ${body}`;
}

async function loadRounds(topicId) {
  app.rounds = await invoke('review_round_list', { topic_id: topicId });
  app.reviewSubs = {};
  app.ownerResponses = {};
  for (const r of app.rounds) {
    if (r.status === 'closed') {
      app.reviewSubs[r.id] = await invoke('review_submission_list', { round_id: r.id });
      app.ownerResponses[r.id] = await invoke('owner_response_list', { round_id: r.id });
    } else {
      app.reviewSubs[r.id] = [];
      app.ownerResponses[r.id] = [];
    }
  }
  app.decisions = await invoke('decision_list', { topic_id: topicId });
}

async function openTopic(id, tab) {
  try {
    if (draftTimer) { clearTimeout(draftTimer); draftTimer = null; }
    draftSaveSeq++;
    app.detail = await invoke('topic_detail', { topic_id: id });
    app.lastReport = null;
    app.aiDraft = null;
    await loadRounds(id);
    try {
      app.draft = await invoke('draft_get', { draft_key: id });
    } catch {
      app.draft = null;
    }
    app.draftLoaded = !!(app.draft && app.draft.base_version_id === app.detail.topic.current_version_id);
    if (!tab) {
      const st = app.detail.topic.state;
      if (st === 'gate_passed') tab = 'self';
      else if (st === 'self_scored') tab = 'result';
      else if (['in_review', 'review_closed', 'decided', 'parked', 'archived'].includes(st)) tab = 'review';
      else tab = 'gate';
    }
    if (app.draft) tab = 'content';
    app.tab = tab;
    renderDetail();
    window.scrollTo(0, 0);
  } catch (err) {
    toast(errorText(err), 'error');
  }
}

async function showAudit() {
  setMode('owner');
  try {
    app.audit = await invoke('audit_list', { limit: 200 });
    app.verify = null;
    app.detail = null;
    setTopbar('过程留痕', '审计日志', false);
    setNav('audit');
    view.innerHTML = auditView();
  } catch (err) {
    toast(errorText(err), 'error');
  }
}

function reviewerEmptyView() {
  const local = app.reviewerLocalPacks || [];
  const rows = local.map((p) => `
    <div class="local-pack-row">
      <div class="local-pack-main">
        <div class="local-pack-title">${esc(p.label)}</div>
        <div class="mono small muted">${esc(p.file_name)}</div>
      </div>
      <button class="btn small" data-action="open-local-reviewpack" data-file-name="${esc(p.file_name)}">打开</button>
    </div>`).join('');
  return `
    <div class="reviewer-chooser-top">
      <button class="btn small" data-action="switch-role">← 切换身份</button>
    </div>
    <div class="card chooser-card">
      ${local.length ? `
        <div class="chooser-head">
          <h2>本机评审包</h2>
          <span class="pill">${local.length} 个</span>
        </div>
        ${rows}
        <hr />
      ` : ''}
      <div class="field chooser-file">
        <label>从文件选择评审包</label>
        ${filePickRow('reviewpack-file', '选择评审包', '.json,application/json')}
      </div>
      <p class="form-note">评审包不含选题人自评。</p>
    </div>`;
}

function reviewerText(label, value) {
  if (!value) return '';
  return `<div class="review-field"><div class="mini-label">${esc(label)}</div><div class="prewrap">${esc(value)}</div></div>`;
}

function reviewerCandidate(payload) {
  const c = payload.candidate || {};
  const p = c.pico || {};
  const pico = [
    ['P · 研究对象', p.population],
    ['I · 干预或研究因素', p.intervention],
    ['C · 比较对象', p.comparison],
    ['O · 结局指标', p.outcome],
    ['T · 时间 / 场景', p.time],
  ].map(([label, value]) =>
    value ? `<div class="field"><label>${esc(label)}</label><div class="prewrap">${esc(value)}</div></div>` : ''
  ).join('');
  return `
    <div class="card">
      <div class="card-head">
        <div>
          <div class="eyebrow">${esc(payload.topic_code || '')} · 第 ${esc(payload.version_no ?? '')} 版</div>
          <h2>${esc(c.title || '（未命名候选题）')}</h2>
        </div>
        <span class="pill">评审人 ${esc(payload.reviewer_code || '')}</span>
      </div>
      ${reviewerText('一句话研究问题', c.question)}
      ${reviewerText('临床现象 / 问题来源', c.phenomenon)}
      <div class="form-grid">${pico}</div>
      ${reviewerText('证据与文献对比', c.evidence_notes)}
      ${reviewerText('主要结局定义', c.outcome_def)}
      ${reviewerText('样本量依据 / 数据来源', c.sample_basis)}
      ${reviewerText('伦理审查路径', c.ethics_path)}
      ${reviewerText('目标期刊', c.journal_target)}
      ${reviewerText('备注', c.notes)}
    </div>`;
}

function reviewerPackView() {
  const pack = app.reviewer.pack;
  const payload = pack.payload;
  const rubric = payload.rubric || {};
  if (app.reviewer.resultPath) {
    const comp = app.reviewer.computed;
    return `
      <div class="inline-actions"><button class="btn small" data-action="switch-role">← 切换身份</button></div>
      <div class="card">
        <h2>评审结果文件已生成</h2>
        <div class="notice ok">
          ${app.reviewer.stoppedEarly
            ? `评审人 ${esc(payload.reviewer_code)} 已提交门槛异议，未进行 17 项评分。`
            : `评审人 ${esc(payload.reviewer_code)}，总分 ${oneDecimal(comp?.total_100)}，${esc(BAND_LABELS[comp?.band] || comp?.band || '未分档')}。`}
        </div>
        <p>评审结果文件：<span class="mono">${esc(baseName(app.reviewer.resultPath))}</span></p>
        <div class="inline-actions">
          <button class="btn" data-action="save-review-result">另存给选题人…</button>
          <button class="btn" data-action="reviewer-reset">再打开一个评审包</button>
        </div>
      </div>`;
  }

  const gateRows = (rubric.gates || []).map((g) => {
    const options = [
      ['', '请选择'],
      ['pass', '通过'],
      ['fail', '未通过'],
    ];
    if (g.na_allowed) options.push(['na', '不适用']);
    return `
      <div class="gate-row" data-gate="${esc(g.code)}">
        <div class="gate-title"><span class="code">${esc(g.code)}</span> ${esc(g.text)}</div>
        <div class="gate-desc">${esc(g.description || '')}</div>
        <div class="gate-controls">
          <select name="rg_${esc(g.code)}">${options.map(([v, label]) =>
            `<option value="${v}">${label}</option>`).join('')}</select>
          <input type="text" name="rgn_${esc(g.code)}" placeholder="有异议就写理由；未通过或“不适用”必填" />
        </div>
      </div>`;
  }).join('');

  const dimBlocks = (rubric.dimensions || []).map((dim) => {
    const items = (rubric.items || []).filter((i) => i.dim === dim.code);
    const itemHtml = items.map((item) => `
      <div class="score-item" data-item="${esc(item.code)}">
        <div class="item-title">
          <div class="item-name"><span class="code">${esc(item.code)}</span>　${esc(item.name)}</div>
          <div class="score-controls">
            <select name="score_${esc(item.code)}" data-score>
              <option value="">—</option>
              ${[0, 1, 2, 3, 4].map((n) => `<option value="${n}">${n}</option>`).join('')}
            </select>
            <label><input type="checkbox" name="na_${esc(item.code)}" data-na-toggle ${item.na_allowed ? '' : 'disabled'} /> 不适用</label>
          </div>
        </div>
        <details><summary>查看 0–4 级锚点</summary>${anchorsHtml(item.anchors)}</details>
        <textarea name="ev_${esc(item.code)}" placeholder="证据说明：3–4 分或“不适用”必填"></textarea>
      </div>`).join('');
    return `
      <div class="dim-block">
        <div class="dim-head"><h3><span class="code">${esc(dim.code)}</span> ${esc(dim.name)}</h3></div>
        ${itemHtml}
      </div>`;
  }).join('');

  return `
    <div class="inline-actions">
      <button class="btn small" data-action="switch-role">← 切换身份</button>
      <button class="btn small" data-action="reviewer-reset">换一个评审包</button>
      <button class="btn small" type="button" data-action="reviewer-draft-save-now">暂存</button>
      <span id="reviewer-draft-status" class="draft-status">${app.reviewer.draft ? `已暂存 ${esc(fmt(app.reviewer.draft.updated_at))}` : ''}</span>
    </div>
    <div id="reviewer-draft-slot">${reviewerDraftBanner()}</div>
    <form id="reviewer-form">
      ${reviewerCandidate(payload)}
      <div class="card">
        <h2>门槛确认</h2>
        <p class="muted small">有异议写理由；未通过或“不适用”必须写。</p>
        <div class="inline-actions">
          <label><input type="checkbox" id="early-stop-toggle" name="early_stop" /> 门槛有异议，提前停止评分</label>
        </div>
        <p class="form-note">勾选后跳过 17 项评分，只提交门槛确认和总体意见。</p>
        ${gateRows}
      </div>
      <div class="card" id="reviewer-score-card">
        <h2>17 项评分</h2>
        <p class="muted small">3–4 分必须写证据说明。</p>
        ${dimBlocks}
      </div>
      <div class="card">
        <h2>总体意见</h2>
        <div class="field">
          <label>总体建议</label>
          <select name="overall" required>
            <option value="">请选择</option>
            <option value="continue">建议继续</option>
            <option value="revise">修改后复评</option>
            <option value="park">暂缓</option>
          </select>
        </div>
        <div class="field">
          <label>自由意见</label>
          <textarea name="comments" placeholder="最值得修改的一两件事、需要选题人回应的问题"></textarea>
        </div>
        <div class="inline-actions">
          <button class="btn primary" type="submit">生成评审结果文件</button>
        </div>
      </div>
    </form>`;
}

function reviewerDraftBanner() {
  const draft = app.reviewer.draft;
  if (!draft) return '';
  return `<div class="notice ok draft-banner">当前有评审草稿（上次暂存 ${esc(fmt(draft.updated_at))}），尚未提交。<div class="inline-actions"><button type="button" class="btn small" data-action="discard-reviewer-draft">清空草稿</button></div></div>`;
}

function reviewerDraftClearTimer() {
  if (reviewerDraftTimer) {
    clearTimeout(reviewerDraftTimer);
    reviewerDraftTimer = null;
  }
}

function readReviewerForm(form) {
  const rubric = app.reviewer.pack.payload.rubric;
  const gate = {};
  for (const g of rubric.gates) {
    const sel = form.elements.namedItem(`rg_${g.code}`);
    const note = form.elements.namedItem(`rgn_${g.code}`);
    gate[g.code] = { value: sel ? sel.value : '', note: note ? note.value.trim() : '' };
  }
  const scores = {};
  for (const item of rubric.items) {
    const sel = form.elements.namedItem(`score_${item.code}`);
    const naEl = form.elements.namedItem(`na_${item.code}`);
    const evEl = form.elements.namedItem(`ev_${item.code}`);
    const na = !!(naEl && naEl.checked);
    let score = null;
    if (sel && sel.value !== '' && !na) score = Number(sel.value);
    scores[item.code] = { score, na, evidence: evEl ? evEl.value.trim() : '' };
  }
  return {
    gate,
    scores,
    stopped_early: !!(form.elements.namedItem('early_stop')?.checked),
    overall_recommendation: form.elements.namedItem('overall')?.value || '',
    comments: (form.elements.namedItem('comments')?.value || '').trim(),
  };
}

function applyReviewerDraftToForm() {
  const draft = app.reviewer.draft;
  const form = document.getElementById('reviewer-form');
  if (!draft || !form) return;
  const values = draft.values || {};
  const rubric = app.reviewer.pack.payload.rubric;
  for (const g of rubric.gates) {
    const gv = (values.gate || {})[g.code] || {};
    const sel = form.elements.namedItem(`rg_${g.code}`);
    const note = form.elements.namedItem(`rgn_${g.code}`);
    if (sel) sel.value = String(gv.value || '');
    if (note) note.value = String(gv.note || '');
  }
  for (const item of rubric.items) {
    const sv = (values.scores || {})[item.code] || {};
    const sel = form.elements.namedItem(`score_${item.code}`);
    const na = form.elements.namedItem(`na_${item.code}`);
    const ev = form.elements.namedItem(`ev_${item.code}`);
    if (na) na.checked = !!sv.na;
    if (sel) {
      sel.disabled = !!sv.na;
      sel.value = sv.score === null || sv.score === undefined ? '' : String(sv.score);
    }
    if (ev) ev.value = String(sv.evidence || '');
  }
  const early = !!values.stopped_early;
  const earlyEl = form.elements.namedItem('early_stop');
  if (earlyEl) earlyEl.checked = early;
  const scoreCard = document.getElementById('reviewer-score-card');
  if (scoreCard) scoreCard.style.display = early ? 'none' : '';
  const overall = form.elements.namedItem('overall');
  if (overall) overall.value = String(values.overall_recommendation || '');
  const comments = form.elements.namedItem('comments');
  if (comments) comments.value = String(values.comments || '');
  app.reviewer.stoppedEarly = early;
}

function reviewerDraftIsEmpty(values) {
  const gateHasData = Object.values(values.gate || {}).some((g) => g && (g.value || g.note));
  const scoreHasData = Object.values(values.scores || {}).some((s) => s && (s.score !== null || s.na || s.evidence));
  return !gateHasData && !scoreHasData && !values.stopped_early
    && !values.overall_recommendation && !values.comments;
}

function scheduleReviewerDraftSave() {
  if (!document.getElementById('reviewer-form')) return;
  reviewerDraftClearTimer();
  reviewerDraftTimer = setTimeout(() => {
    reviewerDraftTimer = null;
    saveReviewerDraftNow(false);
  }, 700);
}

async function saveReviewerDraftNow(manual = false) {
  reviewerDraftClearTimer();
  const form = document.getElementById('reviewer-form');
  if (!form || !app.reviewer.pack || app.reviewer.resultPath) return false;
  const pack = app.reviewer.pack;
  const values = readReviewerForm(form);
  if (!app.reviewer.draft && reviewerDraftIsEmpty(values)) {
    if (manual) toast('还没有可暂存的内容', 'info');
    return false;
  }
  const seq = ++reviewerDraftSeq;
  try {
    const rec = await invoke('reviewer_draft_save', {
      pack_id: pack.pack_id,
      payload_sha256: pack.payload_sha256,
      values,
    });
    if (seq !== reviewerDraftSeq || document.getElementById('reviewer-form') !== form) return true;
    app.reviewer.draft = rec;
    const slot = document.getElementById('reviewer-draft-slot');
    if (slot) slot.innerHTML = reviewerDraftBanner();
    const indicator = document.getElementById('reviewer-draft-status');
    if (indicator) indicator.textContent = `已暂存 ${fmt(rec.updated_at)}`;
    if (manual) toast('评审草稿已暂存', 'ok');
    return true;
  } catch (err) {
    if (seq === reviewerDraftSeq) {
      const indicator = document.getElementById('reviewer-draft-status');
      if (indicator) indicator.textContent = '暂存失败';
      if (manual) toast(errorText(err), 'error');
    }
    return false;
  }
}

function renderReviewer() {
  const isChooser = !app.reviewer.pack;
  document.body.classList.toggle('reviewer-chooser', isChooser);
  if (isChooser) setTopbar('评审人模式', '选择评审包', false);
  else setTopbar('受邀评审', '评审人模式', false);
  setWindowMode(isChooser ? 'chooser' : 'main');
  view.innerHTML = app.reviewer.pack ? reviewerPackView() : reviewerEmptyView();
  if (app.reviewer.pack && !app.reviewer.resultPath) applyReviewerDraftToForm();
  window.scrollTo(0, 0);
}

async function showReviewer() {
  setMode('reviewer');
  app.detail = null;
  setTopbar('评审人模式', '选择评审包', false);
  setNav('');
  try {
    app.reviewerLocalPacks = await invoke('review_pack_local_list');
  } catch (err) {
    app.reviewerLocalPacks = [];
  }
  renderReviewer();
}

async function reloadDetail(tab) {
  if (!app.detail) return;
  try {
    app.detail = await invoke('topic_detail', { topic_id: app.detail.topic.id });
    await loadRounds(app.detail.topic.id);
    if (tab) app.tab = tab;
    renderDetail();
  } catch (err) {
    toast(errorText(err), 'error');
  }
}

function markInvalidFields(fields) {
  document.querySelectorAll('.score-item.invalid, .gate-row.invalid').forEach((el) => el.classList.remove('invalid'));
  if (!Array.isArray(fields) || fields.length === 0) return;
  let first = null;
  document.querySelectorAll('.score-item').forEach((el) => {
    if (fields.includes(el.dataset.item)) {
      el.classList.add('invalid');
      if (!first) first = el;
    }
  });
  document.querySelectorAll('.gate-row').forEach((el) => {
    if (fields.includes(el.dataset.gate)) {
      el.classList.add('invalid');
      if (!first) first = el;
    }
  });
  if (first) first.scrollIntoView({ block: 'center', behavior: 'smooth' });
}

// -------- event handlers --------

view.addEventListener('click', (event) => {
  const pick = event.target.closest('[data-file-target]');
  if (pick) document.getElementById(pick.dataset.fileTarget)?.click();
});

view.addEventListener('click', async (event) => {
  const el = event.target.closest('[data-action]');
  if (!el) return;
  const action = el.dataset.action;
  try {
    if (action === 'choose-owner') await showList();
    else if (action === 'choose-reviewer') await showReviewer();
    else if (action === 'switch-role') { await saveReviewerDraftNow(); showStart(); }
    else if (action === 'view-report') {
      const html = await invoke('report_read', { path: app.lastReport });
      setTopbar('报告', '筛查报告', false);
      view.innerHTML = `<button class="back-link" data-action="close-report">← 返回评审</button><div class="card"><iframe class="report-frame" id="report-frame" title="筛查报告"></iframe></div>`;
      document.getElementById('report-frame').srcdoc = html;
      window.scrollTo(0, 0);
    } else if (action === 'close-report') {
      renderDetail();
      window.scrollTo(0, 0);
    } else if (action === 'save-last-pack') {
      await saveInternalCopy(app.lastPack, baseName(app.lastPack));
    } else if (action === 'save-review-result') {
      await saveInternalCopy(app.reviewer.resultPath, baseName(app.reviewer.resultPath));
    } else if (action === 'save-last-report') {
      await saveInternalCopy(app.lastReport, baseName(app.lastReport));
    } else if (action === 'open-ai') {
      await saveDraftNow();
      await showAi();
    } else if (action === 'ai-pico-draft') {
      if (app.tab !== 'content') {
        app.tab = 'content';
        renderDetail();
        window.scrollTo(0, 0);
      }
      toast('正在请求 AI，稍等…');
      const res = await invoke('ai_pico_draft', { topic_id: app.detail.topic.id });
      app.aiDraft = res;
      const slot = document.getElementById('ai-draft-slot');
      if (slot) slot.innerHTML = aiDraftCard(app.detail.topic.current_version_id);
      else renderDetail();
      toast('PICO 草稿已生成', 'ok');
    } else if (action === 'apply-ai-pico') {
      const p = (app.aiDraft && app.aiDraft.draft) || {};
      const form = document.getElementById('content-form');
      if (form) {
        for (const key of ['population', 'intervention', 'comparison', 'outcome', 'time']) {
          const input = form.elements.namedItem(`pico_${key}`);
          if (input) input.value = p[key] || '';
        }
      }
      app.aiDraft = null;
      const slot = document.getElementById('ai-draft-slot');
      if (slot) slot.innerHTML = '';
      scheduleDraftSave();
      toast('已填入 PICO，检查后再保存新版本', 'ok');
    } else if (action === 'discard-ai-pico') {
      app.aiDraft = null;
      const slot = document.getElementById('ai-draft-slot');
      if (slot) slot.innerHTML = '';
    } else if (action === 'ai-delete-key') {
      app.aiStatus = await invoke('ai_delete_key');
      view.innerHTML = aiView();
    } else if (action === 'ai-test') {
      await invoke('ai_test');
      toast('连接成功', 'ok');
    } else if (action === 'draft-save-now') {
      await saveDraftNow(true);
    } else if (action === 'discard-draft') {
      if (!app.detail) return;
      await invoke('draft_delete', { draft_key: app.detail.topic.id });
      draftClearTimer();
      draftSaveSeq++;
      app.draft = null;
      app.draftLoaded = false;
      renderDetail();
      window.scrollTo(0, 0);
      toast('草稿已丢弃', 'ok');
    } else if (action === 'load-stale-draft') {
      app.draftLoaded = true;
      renderDetail();
      window.scrollTo(0, 0);
    } else if (action === 'discard-new-draft') {
      await invoke('draft_delete', { draft_key: '__new__' });
      draftClearTimer();
      draftSaveSeq++;
      app.newDraft = null;
      await showList();
      toast('草稿已丢弃', 'ok');
    } else if (action === 'resume-new-draft') {
      await showNew();
    } else if (action === 'new-topic') await showNew();
    else if (action === 'back-list') { await saveDraftNow(); await showList(); }
    else if (action === 'open-topic') await openTopic(el.dataset.id);
    else if (action === 'tab') {
      if (app.tab === 'content' && el.dataset.tab !== 'content') await saveDraftNow();
      app.tab = el.dataset.tab;
      renderDetail();
      window.scrollTo(0, 0);
    } else if (action === 'verify-audit') {
      app.verify = await invoke('audit_verify');
      view.innerHTML = auditView();
    } else if (action === 'export-pack') {
      const path = await invoke('review_pack_export', {
        round_id: el.dataset.round,
        reviewer_code: el.dataset.code,
      });
      app.lastPack = path;
      renderDetail();
      toast('评审包已导出', 'ok');
    } else if (action === 'close-round') {
      await invoke('review_round_close', {
        round_id: el.dataset.round,
        reason: '选题人关闭评审',
      });
      await reloadDetail('review');
      toast('评审轮次已关闭', 'ok');
    } else if (action === 'export-report') {
      app.lastReport = await invoke('report_export', { topic_id: app.detail.topic.id });
      renderDetail();
      toast('单题报告已导出', 'ok');
    } else if (action === 'backup-export') {
      app.lastBackup = await invoke('backup_export');
      app.lastRestore = null;
      await showBackup();
      toast('备份已生成', 'ok');
    } else if (action === 'backup-restore-saved') {
      app.pendingRestore = {
        name: el.dataset.name,
        size: Number(el.dataset.size || 0),
        file_name: el.dataset.fileName,
      };
      await showBackup();
    } else if (action === 'backup-restore-confirm') {
      const pending = app.pendingRestore;
      if (!pending) return;
      app.lastRestore = pending.file_name
        ? await invoke('backup_restore_file', { file_name: pending.file_name })
        : await invoke('backup_restore_bytes', { bytes: pending.bytes, name: pending.name });
      app.pendingRestore = null;
      app.lastBackup = null;
      await showBackup();
      toast('已从备份恢复', 'ok');
    } else if (action === 'backup-restore-cancel') {
      app.pendingRestore = null;
      await showBackup();
    } else if (action === 'open-local-reviewpack') {
      const item = (app.reviewerLocalPacks || []).find((p) => p.file_name === el.dataset.fileName);
      if (item) await openReviewPackText(item.content);
    } else if (action === 'reviewer-draft-save-now') {
      await saveReviewerDraftNow(true);
    } else if (action === 'discard-reviewer-draft') {
      reviewerDraftClearTimer();
      reviewerDraftSeq++;
      if (app.reviewer.pack) {
        await invoke('reviewer_draft_delete', {
          pack_id: app.reviewer.pack.pack_id,
          payload_sha256: app.reviewer.pack.payload_sha256,
        });
      }
      app.reviewer.draft = null;
      renderReviewer();
      toast('评审草稿已清空', 'ok');
    } else if (action === 'reviewer-reset') {
      await saveReviewerDraftNow();
      reviewerDraftClearTimer();
      reviewerDraftSeq++;
      app.reviewer = { pack: null, packText: '', computed: null, resultPath: null, stoppedEarly: false, draft: null };
      renderReviewer();
    }
  } catch (err) {
    toast(errorText(err), 'error');
  }
});

view.addEventListener('input', (event) => {
  if (event.target.closest('#content-form')) scheduleDraftSave();
  if (event.target.closest('#reviewer-form')) scheduleReviewerDraftSave();
});

window.addEventListener('blur', () => {
  if (document.getElementById('content-form')) saveDraftNow(false);
  if (document.getElementById('reviewer-form')) saveReviewerDraftNow(false);
});

view.addEventListener('change', (event) => {
  if (event.target.matches('[data-na-toggle]')) {
    const item = event.target.closest('.score-item');
    if (!item) return;
    const sel = item.querySelector('select[data-score]');
    if (sel) {
      sel.disabled = event.target.checked;
      if (event.target.checked) sel.value = '';
    }
  }
});

view.addEventListener('change', (event) => {
  if (event.target.id !== 'early-stop-toggle') return;
  const form = event.target.closest('form');
  const card = form ? form.querySelector('#reviewer-score-card') : null;
  if (card) card.style.display = event.target.checked ? 'none' : '';
});

view.addEventListener('change', async (event) => {
  if (event.target.id !== 'review-result-file') return;
  const file = event.target.files && event.target.files[0];
  if (!file) return;
  const nameEl = document.getElementById('review-result-file-name');
  if (nameEl) nameEl.textContent = file.name;
  try {
    const content = await file.text();
    const res = await invoke('review_import_result', { content });
    await reloadDetail('review');
    const what = res.stopped_early ? '门槛异议已导入' : '评审结果已导入';
    toast(res.auto_closed ? `${what}；全部评审人已提交，本轮已自动关闭。` : `${what}；关闭本轮后可查看对比。`, 'ok');
  } catch (err) {
    toast(errorText(err), 'error');
  } finally {
    event.target.value = '';
  }
});

view.addEventListener('change', async (event) => {
  if (event.target.id !== 'backup-file') return;
  const file = event.target.files && event.target.files[0];
  if (!file) return;
  const nameEl = document.getElementById('backup-file-name');
  if (nameEl) nameEl.textContent = file.name;
  try {
    const buf = await file.arrayBuffer();
    app.pendingRestore = {
      name: file.name,
      size: buf.byteLength,
      bytes: Array.from(new Uint8Array(buf)),
    };
    await showBackup();
    toast('已读取备份文件，请确认是否恢复');
  } catch (err) {
    toast(errorText(err), 'error');
  } finally {
    event.target.value = '';
  }
});

async function openReviewPackText(text) {
  reviewerDraftClearTimer();
  reviewerDraftSeq++;
  const pack = JSON.parse(text);
  if (!pack || pack.schema_version !== 'reviewpack-1' || !pack.payload || !pack.payload.rubric) {
    throw new Error('评审包格式不对：评审包版本不对，或缺少评分表');
  }
  app.reviewer = { pack, packText: text, computed: null, resultPath: null, stoppedEarly: false, draft: null };
  try {
    app.reviewer.draft = await invoke('reviewer_draft_get', {
      pack_id: pack.pack_id,
      payload_sha256: pack.payload_sha256,
    });
  } catch (err) {
    toast(errorText(err), 'error');
  }
  renderReviewer();
  toast(app.reviewer.draft ? '已打开评审包并恢复草稿' : '评审包已打开', 'ok');
}

view.addEventListener('change', async (event) => {
  if (event.target.id !== 'reviewpack-file') return;
  const file = event.target.files && event.target.files[0];
  if (!file) return;
  const nameEl = document.getElementById('reviewpack-file-name');
  if (nameEl) nameEl.textContent = file.name;
  try {
    const text = await file.text();
    await openReviewPackText(text);
  } catch (err) {
    toast(errorText(err), 'error');
  } finally {
    event.target.value = '';
  }
});

view.addEventListener('change', (event) => {
  if (event.target.closest('#reviewer-form')) scheduleReviewerDraftSave();
});

view.addEventListener('submit', async (event) => {
  event.preventDefault();
  const form = event.target;
  try {
    if (form.id === 'ai-config-form') {
      const idx = Number(form.elements.namedItem('model_key')?.value || 0);
      const chosen = AI_MODELS[idx] || AI_MODELS[0];
      const apiKey = (form.elements.namedItem('api_key')?.value || '').trim();
      app.aiStatus = await invoke('ai_settings_save', {
        base_url: chosen.base_url,
        model: chosen.model,
        enabled: true,
      });
      if (apiKey) {
        app.aiStatus = await invoke('ai_key_store', { api_key: apiKey });
      }
      view.innerHTML = aiView();
      toast('AI 设置已保存', 'ok');
      return;
    }

    if (form.id === 'content-form') {
      draftClearTimer();
      if (form.dataset.mode === 'edit' && app.draft && !app.draftLoaded) {
        toast('请先处理旧版草稿：载入或丢弃', 'error');
        return;
      }
      draftSaveSeq++;
      const content = readContentForm(form);
      if (!content.title) { toast('短标题不能为空', 'error'); return; }
      if (form.dataset.mode === 'new') {
        const detail = await invoke('topic_create', { content, note: '初稿' });
        await invoke('draft_delete', { draft_key: '__new__' }).catch(() => {});
        app.newDraft = null;
        app.draft = null;
        app.draftLoaded = false;
        app.detail = detail;
        app.rounds = [];
        app.reviewSubs = {};
        app.tab = 'gate';
        renderDetail();
        toast('候选题已创建。请先完成门槛自检。', 'ok');
      } else {
        const noteEl = form.elements.namedItem('version_note');
        const note = (noteEl && String(noteEl.value || '').trim()) || '修改论证';
        const detail = await invoke('topic_version_create', {
          topic_id: app.detail.topic.id, content, note,
        });
        await invoke('draft_delete', { draft_key: app.detail.topic.id }).catch(() => {});
        app.draft = null;
        app.draftLoaded = false;
        app.detail = detail;
        app.tab = 'gate';
        renderDetail();
        toast('已保存为新版本。请重新完成门槛和自评。', 'ok');
      }
      return;
    }

    if (form.id === 'gate-form') {
      const gates = {};
      for (const g of app.rubric.content.gates) {
        const sel = form.elements.namedItem(`gate_${g.code}`);
        const note = form.elements.namedItem(`gn_${g.code}`);
        gates[g.code] = { value: sel ? sel.value : '', note: note ? note.value.trim() : '' };
      }
      const vid = app.detail.topic.current_version_id;
      const result = await invoke('gate_submit', { version_id: vid, gates });
      await reloadDetail(result.gate_passed ? 'self' : 'gate');
      toast(result.gate_passed ? '门槛全部通过，可以自评。' : '门槛尚未全部通过，请按说明补证据。',
        result.gate_passed ? 'ok' : 'info');
      return;
    }

    if (form.id === 'assessment-form') {
      const aid = form.dataset.assessmentId;
      const scores = {};
      for (const item of app.rubric.content.items) {
        const sel = form.elements.namedItem(`score_${item.code}`);
        const naEl = form.elements.namedItem(`na_${item.code}`);
        const evEl = form.elements.namedItem(`ev_${item.code}`);
        const na = !!(naEl && naEl.checked);
        let score = null;
        if (sel && sel.value !== '' && !na) score = Number(sel.value);
        scores[item.code] = { score, na, evidence: evEl ? evEl.value.trim() : '' };
      }
      try {
        await invoke('assessment_submit', { assessment_id: aid, scores });
        await reloadDetail('result');
        toast('自评已提交并锁定。', 'ok');
      } catch (err) {
        toast(errorText(err), 'error');
        markInvalidFields(err.fields);
      }
      return;
    }

    if (form.id === 'review-create-form') {
      const raw = form.elements.namedItem('reviewer_codes')?.value || '';
      const codes = raw.split(/[,，\s]+/).map((s) => s.trim()).filter(Boolean);
      await invoke('review_round_create', {
        version_id: app.detail.topic.current_version_id,
        reviewer_codes: codes,
      });
      await reloadDetail('review');
      toast('评审轮次已创建。请导出评审包发给评审人。', 'ok');
      return;
    }

    if (form.classList.contains('owner-response-form')) {
      const response = (form.elements.namedItem('response')?.value || '').trim();
      if (!response) { toast('回应理由不能为空', 'error'); return; }
      await invoke('owner_response_add', {
        round_id: form.dataset.roundId,
        submission_id: form.dataset.submissionId,
        issue_code: form.elements.namedItem('issue_code')?.value || '',
        disposition: form.elements.namedItem('disposition')?.value || '',
        response,
      });
      await reloadDetail('review');
      toast('回应已保存', 'ok');
      return;
    }

    if (form.id === 'decision-form') {
      const rationale = (form.elements.namedItem('rationale')?.value || '').trim();
      const decision = form.elements.namedItem('decision')?.value || '';
      if (!decision) { toast('请先选择后续决定', 'error'); return; }
      if (!rationale) { toast('最终决定要写理由', 'error'); return; }
      await invoke('decision_record', {
        topic_version_id: app.detail.topic.current_version_id,
        round_id: form.dataset.roundId || null,
        decision,
        rationale,
      });
      await reloadDetail('review');
      toast('最终决定已记录', 'ok');
      return;
    }

    if (form.id === 'reviewer-form') {
      reviewerDraftClearTimer();
      const pack = app.reviewer.pack;
      const rubric = pack.payload.rubric;
      const gates = {};
      for (const g of rubric.gates) {
        const sel = form.elements.namedItem(`rg_${g.code}`);
        const note = form.elements.namedItem(`rgn_${g.code}`);
        gates[g.code] = { value: sel ? sel.value : '', note: note ? note.value.trim() : '' };
      }
      const stoppedEarly = !!(form.elements.namedItem('early_stop')?.checked);
      const scores = {};
      if (!stoppedEarly) {
        for (const item of rubric.items) {
          const sel = form.elements.namedItem(`score_${item.code}`);
          const naEl = form.elements.namedItem(`na_${item.code}`);
          const evEl = form.elements.namedItem(`ev_${item.code}`);
          const na = !!(naEl && naEl.checked);
          let score = null;
          if (sel && sel.value !== '' && !na) score = Number(sel.value);
          scores[item.code] = { score, na, evidence: evEl ? evEl.value.trim() : '' };
        }
      }
      const overallEl = form.elements.namedItem('overall');
      const commentEl = form.elements.namedItem('comments');
      const overall = overallEl ? overallEl.value : '';
      if (!overall) { toast('请先选择总体建议', 'error'); return; }
      let gateDisagreement = '';
      if (stoppedEarly) {
        gateDisagreement = rubric.gates
          .filter((g) => gates[g.code].value && gates[g.code].value !== 'pass')
          .map((g) => `${g.code}（${gates[g.code].value === 'fail' ? '未通过' : '不适用'}）：${gates[g.code].note}`)
          .join('；');
      }
      const computed = await invoke('review_result_check', {
        pack_content: app.reviewer.packText,
        gate: gates,
        scores,
        stopped_early: stoppedEarly,
      });
      const result = {
        schema_version: 'reviewresult-1',
        pack_id: pack.pack_id,
        payload_sha256: pack.payload_sha256,
        reviewer_code: pack.payload.reviewer_code,
        gate: gates,
        scores,
        comments: commentEl ? commentEl.value.trim() : '',
        overall_recommendation: overall,
        gate_disagreement: gateDisagreement,
        stopped_early: stoppedEarly,
        submitted_at: new Date().toISOString(),
      };
      const path = await invoke('review_result_save', { content: JSON.stringify(result) });
      reviewerDraftClearTimer();
      reviewerDraftSeq++;
      await invoke('reviewer_draft_delete', {
        pack_id: pack.pack_id,
        payload_sha256: pack.payload_sha256,
      }).catch(() => {});
      app.reviewer.draft = null;
      app.reviewer.computed = computed;
      app.reviewer.stoppedEarly = stoppedEarly;
      app.reviewer.resultPath = path;
      renderReviewer();
      toast(stoppedEarly ? '门槛异议文件已生成' : '评审结果文件已生成', 'ok');
      return;
    }
  } catch (err) {
    toast(errorText(err), 'error');
    markInvalidFields(err.fields);
  }
});

document.getElementById('newBtn').addEventListener('click', async () => { await saveDraftNow(); await showNew(); });
document.getElementById('switchRoleBtn').addEventListener('click', async () => { await saveDraftNow(); showStart(); });
document.querySelectorAll('.nav-btn').forEach((btn) => {
  btn.addEventListener('click', async () => {
    await saveDraftNow();
    if (btn.dataset.nav !== 'backup') app.pendingRestore = null;
    if (btn.dataset.nav === 'audit') await showAudit();
    else if (btn.dataset.nav === 'ai') await showAi();
    else if (btn.dataset.nav === 'backup') showBackup();
    else await showList();
  });
});

const SPLASH_MIN_MS = 800;

function hideSplash() {
  const splash = document.getElementById('splash');
  if (!splash) return;
  splash.classList.add('splash-out');
  setTimeout(() => splash.remove(), 300);
}

async function boot() {
  const splashStart = performance.now();
  if (!invoke) {
    hideSplash();
    view.innerHTML = `<div class="empty"><h2>请通过桌面应用打开</h2>
      <p class="muted">这个界面通过 Tauri 命令访问本地 SQLite。直接用浏览器打开文件不能运行。</p></div>`;
    return;
  }
  try {
    app.info = await invoke('app_info');
    app.rubric = await invoke('rubric_default');
    const wait = Math.max(0, SPLASH_MIN_MS - (performance.now() - splashStart));
    if (wait > 0) await new Promise((resolve) => setTimeout(resolve, wait));
    try {
      await invoke('window_chrome');
      await afterLayout();
      await invoke('window_recenter');
    } catch (err) { toast(errorText(err), 'error'); }
    showStart();
    hideSplash();
  } catch (err) {
    const wait = Math.max(0, SPLASH_MIN_MS - (performance.now() - splashStart));
    if (wait > 0) await new Promise((resolve) => setTimeout(resolve, wait));
    try { await invoke('window_chrome'); await afterLayout(); await invoke('window_recenter'); } catch {}
    view.innerHTML = `<div class="card"><h2>启动失败</h2><div class="form-error">${esc(errorText(err))}</div></div>`;
    hideSplash();
  }
}

boot();
