// Assembles each artboard from the shared window shell plus one screen file.
import fs from 'node:fs';
import path from 'node:path';

const here = path.dirname(new URL(import.meta.url).pathname);
const out = path.join(here, '..', 'project');
const css = fs.readFileSync(path.join(here, 'shell.css'), 'utf8').trim();

const icon = {
  Main: 'M3 2.5h4v3H3zM9 10.5h4v3H9zM5 5.5V12h4',
  Graph: 'M2 2.5h4v3H2zM10 6.5h4v3h-4zM3 11h4v3H3zM6 4.5l4 2.5M10 9l-3 2.5',
  Inbox: 'M2 9l2-6h8l2 6v4H2zM2 9h4l1 2h2l1-2h4',
  Timeline: 'M3 4h10M3 8h10M3 12h6',
  Memory: 'M4 2h8v12H4zM6.5 5.5h3M6.5 8h3',
  Workflow: 'M2 3.5h4v3H2zM10 3.5h4v3h-4zM6 5h4M12 6.5V10H5v2.5',
  Roles: 'M8 8a2.5 2.5 0 100-5 2.5 2.5 0 000 5zM3 14c.5-3 2.5-4 5-4s4.5 1 5 4',
  Registry: 'M6 2v3M10 2v3M4 5h8v3a4 4 0 01-8 0zM8 12v2',
  Settings: 'M2 5h7M12 5h2M2 11h2M7 11h7M10.5 3.5v3M5.5 9.5v3',
};
const groups = [
  ['Run', [['Main', 'Agents'], ['Graph', 'Graph'], ['Inbox', 'Inbox'], ['Timeline', 'Timeline']]],
  ['Knowledge', [['Memory', 'Memory'], ['Workflow', 'Workflows']]],
  ['Configure', [['Roles', 'Roles'], ['Registry', 'Registry'], ['Settings', 'Settings']]],
];
const meta = {
  Main: ['Agents', 'Agents, main window', 'Run 12 · feature-build · 10 agents'],
  Graph: ['Graph', 'Agent graph', 'Who spawned whom, and who is talking'],
  Inbox: ['Inbox', 'Inbox, approvals and questions', 'Approvals, questions and held spawns'],
  Timeline: ['Timeline', 'Message timeline', 'Every message in run 12'],
  Memory: ['Memory', 'Memory, tasks and artifacts', 'Notes, tasks and artifacts in .metal/'],
  Workflow: ['Workflows', 'Workflow editor and run tracker', 'feature-build · run 12'],
  Roles: ['Roles', 'Role catalogue and editor', '9 roles · global library with project overrides'],
  Registry: ['Registry', 'MCP servers, plugins and skills', 'MCP servers, plugins and skills'],
  Settings: ['Settings', 'Settings, limits and accounts', 'Limits, accounts and notifications'],
};

function sidebar(active, inbox) {
  let s = '';
  groups.forEach(([name, items], gi) => {
    s += `<span class="h" style="padding: ${gi ? 14 : 2}px 8px 4px">${name}</span>\n`;
    for (const [file, label] of items) {
      const badge = file === 'Inbox' ? `<span class="badge">${inbox}</span>` : '';
      s += `<a class="nav${file === active ? ' on' : ''}" href="${file}.dc.html"><svg viewBox="0 0 16 16" aria-hidden="true"><path d="${icon[file]}"/></svg>${label}${badge}</a>\n`;
    }
  });
  return s;
}

function graph() {
  const grey = '#8a8a90';
  const orange = '#d9822b';
  let id = 0;
  const box = (x, y, w, h) => `width="${w}" height="${h}" viewBox="0 0 ${w} ${h}" preserveAspectRatio="none" style="position: absolute; left: ${x}px; top: ${y}px; width: ${w}px; height: ${h}px; overflow: visible; fill: none;`;
  const line = (x, y, w, h, d) => `<svg aria-hidden="true" ${box(x, y, w, h)} stroke: ${grey}; stroke-width: 2; stroke-linecap: round"><path d="${d}"></path></svg>\n`;
  const arrow = (x, y, w, h, d, label, color, dash) => {
    id += 1;
    return `<svg role="img" aria-label="${label}" ${box(x, y, w, h)} stroke: ${color}; stroke-width: 2;${dash ? ' stroke-dasharray: 6 6;' : ''} stroke-linecap: round; stroke-linejoin: round"><defs><marker id="dc-arrow-head-filled-${id}" orient="auto" markerWidth="5" markerHeight="5" refX="2" refY="2" overflow="visible"><path d="M0 0 L4 2 L0 4 Z" fill="${color}" stroke="none" style="stroke: none; fill: ${color}; fill: context-stroke"/></marker></defs><path d="${d}" marker-end="url(#dc-arrow-head-filled-${id})"></path></svg>\n`;
  };
  const down = (cx, y, label) => arrow(cx - 4, y, 8, 47, 'M 4 0 L 4 43', label, grey, false);
  const look = {
    run: 'border: 1.5px solid var(--link)',
    warn: 'border: 1.5px solid var(--warn); background: var(--warnbg)',
    held: 'border: 1.5px dashed var(--warn)',
    idle: 'border: 1.5px solid var(--line); color: var(--mut)',
    wait: 'border: 1.5px dashed var(--line); color: var(--mut)',
  };
  const card = (x, y, name, sub, kind) => `<div style="position: absolute; left: ${x}px; top: ${y}px; width: 152px; height: 56px; box-sizing: border-box; padding: 6px; display: flex; align-items: center; justify-content: center; text-align: center; background: var(--card); border-radius: 10px; box-shadow: 0 1px 2px rgba(0,0,0,.06); ${look[kind]}"><span><b>${name}</b><br>${sub}</span></div>\n`;
  let s = '';
  s += line(616, 80, 8, 48, 'M 4 0 L 4 48');
  s += line(620, 124, 520, 8, 'M 0 4 L 520 4');
  s += down(620, 128, 'Master spawned Leader 1');
  s += down(932, 128, 'Master spawned WebSearch 1');
  s += down(1140, 128, 'Master spawned WebChrome 1, held');
  s += line(616, 232, 8, 48, 'M 4 0 L 4 48');
  s += line(100, 276, 1040, 8, 'M 0 4 L 1040 4');
  s += down(100, 280, 'Leader 1 spawned Explorer 1');
  s += down(308, 280, 'Leader 1 spawned Planner 1');
  s += down(516, 280, 'Leader 1 spawned Developer 1');
  s += down(724, 280, 'Leader 1 spawned Developer 2');
  s += down(932, 280, 'Leader 1 queued Tester 1');
  s += down(1140, 280, 'Leader 1 will spawn Reviewer 1');
  s += arrow(592, 343, 55, 8, 'M 0 4 L 51 4', 'Developer 1 asked Developer 2 about the store error type', orange, true);
  s += arrow(593, 361, 55, 8, 'M 55 4 L 4 4', 'Developer 2 replied to Developer 1', orange, true);
  s += card(544, 24, 'Master', 'running', 'run');
  s += card(544, 176, 'Leader #1', 'running · Build', 'run');
  s += card(856, 176, 'WebSearch #1', 'running · Personal', 'run');
  s += card(1064, 176, 'WebChrome #1', 'held · needs login', 'held');
  s += card(24, 328, 'Explorer #1', 'done', 'idle');
  s += card(232, 328, 'Planner #1', 'done', 'idle');
  s += card(440, 328, 'Developer #1', 'running · worktree', 'run');
  s += card(648, 328, 'Developer #2', 'needs approval', 'warn');
  s += card(856, 328, 'Tester #1', 'queued · 3 of 3', 'wait');
  s += card(1064, 328, 'Reviewer #1', 'not started', 'wait');
  s += '<div style="position: absolute; left: 580px; top: 396px; width: 80px; text-align: center; font-size: 13px; line-height: 16px; color: var(--warn)">ask · reply</div>\n';
  return s;
}

function page(name) {
  const src = fs.readFileSync(path.join(here, 'screens', name + '.html'), 'utf8');
  const part = (tag) => {
    const m = src.match(new RegExp('<!--' + tag + '-->([\\s\\S]*?)(?=<!--[A-Z]+-->|$)'));
    return m ? m[1].trim() : '';
  };
  const [title, doc, sub] = meta[name];
  const inbox = name === 'Inbox' ? '{{count}}' : '4';
  const content = part('CONTENT').replace('%%GRAPH%%', graph());
  return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>${doc}</title>
<script src="./support.js"></script>
</head>
<body>
<x-dc>
<helmet>
<style>
${css}
</style>
</helmet>
<div class="app {{theme}}">
<header class="tb">
<span aria-hidden="true" style="display: flex; gap: 8px; margin-right: 8px"><span class="dot" style="width: 12px; height: 12px; background: #ff5f57"></span><span class="dot" style="width: 12px; height: 12px; background: #febc2e"></span><span class="dot" style="width: 12px; height: 12px; background: #28c840"></span></span>
<button class="btn" aria-label="Switch project">acme-api <span class="mut" aria-hidden="true">▾</span></button>
<span class="tag">Work</span>
<div style="margin-left: 10px; line-height: 1.25"><h1>${title}</h1><div class="mut sm">${sub}</div></div>
<span style="flex: 1"></span>
${part('TOOLBAR')}
<label style="display: flex"><span class="sr">Search</span><input class="inp" style="width: 170px; border-radius: 8px" placeholder="Search"></label>
</header>
<div style="flex: 1; display: flex; flex-wrap: wrap">
<nav class="side" aria-label="Sections" style="flex: 1 1 204px; padding: 10px 8px; border-right: 1px solid var(--line); display: flex; flex-direction: column; gap: 2px">
${sidebar(name, inbox)}<span style="flex: 1; min-height: 14px"></span>
<span class="h" style="padding: 2px 8px 4px">Projects</span>
<a class="nav on" href="Main.dc.html"><span class="dot" aria-hidden="true" style="background: var(--link)"></span>acme-api<span class="mut sm" style="margin-left: auto">Work</span></a>
<a class="nav" href="Main.dc.html"><span class="dot" aria-hidden="true" style="background: var(--fill)"></span>side-project<span class="mut sm" style="margin-left: auto">Personal</span></a>
</nav>
<main style="flex: 999 1 480px; min-width: 0; display: flex; flex-direction: column">
${content}
</main>
<aside class="side" aria-label="Master session" style="flex: 1 1 316px; border-left: 1px solid var(--line); display: flex; flex-direction: column">
<div class="ln" style="display: flex; align-items: center; gap: 8px; padding: 10px 12px">
<span class="dot" aria-hidden="true" style="background: var(--link)"></span>
<span style="font-weight: 600">Master</span>
<span class="mut sm">Opus · high effort</span>
<span style="flex: 1"></span>
<span class="mut sm">running</span>
</div>
<div style="flex: 1; display: flex; flex-direction: column; gap: 8px; padding: 12px">
<div class="me">Add OAuth device flow login to the CLI. Use the feature-build workflow.</div>
<div class="them">Started run 12 with feature-build. Leader #1 owns it.</div>
<div class="them">You approved the plan at 14:02. Two Developers are building in separate worktrees.</div>
<div class="them">Two things need you: an approval for Developer #2 and a login for chrome-devtools. <a href="Inbox.dc.html">Open inbox</a></div>
<sc-for list="{{ mSent }}" as="m" hint-placeholder-count="0"><div class="me">{{m.text}}</div></sc-for>
</div>
<div style="display: flex; gap: 6px; padding: 10px 12px; border-top: 1px solid var(--line)">
<label style="flex: 1; display: flex"><span class="sr">Message to Master</span><input class="inp" style="flex: 1; min-width: 0; border-radius: 14px" placeholder="Message Master" value="{{mDraft}}" onChange="{{ setMDraft }}"></label>
<button class="btn pri" style="border-radius: 14px" onClick="{{ sendM }}">Send</button>
</div>
</aside>
</div>
<footer class="tb" style="border-top: 1px solid var(--line); border-bottom: 0; padding: 5px 12px; font-size: 12px; gap: 4px 16px">
<a href="Workflow.dc.html" style="color: var(--text)"><span class="dot" aria-hidden="true" style="background: var(--link); margin-right: 6px"></span>Run 12 · Build, step 3 of 5 · 24 min</a>
<span class="mut">5 running · 1 queued</span>
<a href="Inbox.dc.html" style="color: var(--warn)">${inbox} need you</a>
<span style="flex: 1"></span>
<a href="Settings.dc.html" style="color: var(--text); display: flex; align-items: center; gap: 6px">Work <span aria-hidden="true" style="display: inline-block; width: 56px; height: 5px; border-radius: 3px; background: var(--fill); overflow: hidden"><span style="display: block; width: 41%; height: 5px; background: var(--link)"></span></span> 41%</a>
<a href="Settings.dc.html" style="color: var(--text); display: flex; align-items: center; gap: 6px">Personal <span aria-hidden="true" style="display: inline-block; width: 56px; height: 5px; border-radius: 3px; background: var(--fill); overflow: hidden"><span style="display: block; width: 12%; height: 5px; background: var(--link)"></span></span> 12%</a>
<span class="mut">Subscription billing · no API key</span>
</footer>
</div>
</x-dc>
<script type="text/x-dc" data-dc-script data-props='{"appearance":{"editor":"enum","options":["light","dark"],"default":"light"},"$preview":{"width":1440,"height":900}}'>
class Component extends DCLogic {
renderVals() {
const st = this.state || {};
const v = this.vals();
v.theme = (this.props.appearance ?? 'light') === 'dark' ? 'dark' : 'light';
const sent = st.mSent || [];
v.mSent = sent.map((t) => ({ text: t }));
v.mDraft = st.mDraft || '';
v.setMDraft = (e) => this.setState({ mDraft: e.target.value });
v.sendM = () => { if (st.mDraft) this.setState({ mDraft: '', mSent: sent.concat([st.mDraft]) }); };
return v;
}
${part('SCRIPT')}
}
</script>
</body>
</html>
`;
}

for (const name of Object.keys(meta)) {
  fs.writeFileSync(path.join(out, name + '.dc.html'), page(name));
  console.log(name, page(name).length);
}
