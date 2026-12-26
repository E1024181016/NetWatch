import { Globe, VIEWS } from './globe.js';
import { cableSegment } from './cablepath.js';
import { network } from './wayfind.js';
import { Player, playlist } from './show.js';
import * as WX from './skywx.js';
import { TW } from './twsats.js';
import { CLOUDS, COLO, cities, loose } from './clouds.js';
import { Fleet, KINDS, KM, compass, leaves, look, parse, place } from './orbit.js';
import { clean, derive } from './palette.js';
import { CENTER, byPlace, countryName } from './world.js';
const $ = s => document.querySelector(s);
const esc = s => String(s ?? '').replace(/[&<>"']/g, c => `&#${c.charCodeAt(0)};`);
const ms = v => v == null ? '無回應' : v < 10 ? `${v.toFixed(1)} ms` : `${Math.round(v)} ms`;
const when = t => t ? new Date(t).toLocaleString('zh-TW', { month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit', hour12: false }) : '從未';
const LV = { none: ['–', '未使用'], good: ['✓', '正常'], warning: ['!', '注意'], serious: ['!', '異常'], critical: ['✕', '中斷'], learning: ['…', '建立基準中'] };
const ST = { ok: ['good', '正常'], partial: ['warning', '單一端點異常'], degraded: ['serious', '品質下降'], down: ['critical', '無法連線'], learning: ['learning', '建立基準中'] };
const icon = lv => `<span class="ic ${lv}" aria-hidden="true">${LV[lv][0]}</span>`;
const badge = (st, label) => `<span class="st">${icon(ST[st][0])}${label ?? ST[st][1]}</span>`;
let player = null; // 展示中的播放器
const api = async (u, o) => { const r = await fetch(u, o), j = await r.json(); if (!r.ok) throw new Error(j.error); return j; };

const NODE_AT = { tw: [121.5, 25], jp: [139.7, 35.7], kr: [127, 37.5], hk: [114.2, 22.3], cn: [121.4, 31.2], sg: [103.8, 1.3], us: [-119.5, 36], au: [151.2, -33.9], eu: [8.7, 50.1] };
const root = document.documentElement, STYLES = { // 名稱、說明、縮圖用的底色／面板／文字／重點色
  classic: ['經典', '深藍底、準星框面板', '#040a12', '#0e2435', '#8fb0c2', '#4cc9ff'], holo: ['全息', '光格地面、點陣陸地與掃描光', '#02040c', '#0c2140', '#9a7bff', '#3df0ea'],
  day: ['晴日', '淺色介面，白天看得清楚', '#edf2f5', '#ffffff', '#506675', '#00679f'], aurora: ['極光', '圓角半透明面板、流動色光', '#0b0a1c', '#2b2758', '#a89bff', '#7df0d0'],
  radar: ['雷達', '綠色螢光幕、旋轉掃描線', '#010502', '#08200f', '#7fbd91', '#4dff88'], blueprint: ['藍圖', '工程圖紙、白線與角度刻度', '#0a2a54', '#0e3d78', '#b2cdec', '#ffffff'],
  rgb: ['RGB', '電競燈效，彩虹光沿著邊框流動', '#050507', '#15151d', '#ff5ad0', '#5ff0ff'],
  ink: ['素黑', '純黑底、沒有裝飾，適合 OLED', '#000000', '#1b1b1b', '#8a8a8a', '#ffffff'] };
const savedStyle = () => { const s = localStorage.getItem('style'); return s === 'own' || Object.hasOwn(STYLES, s ?? '') ? s : 'classic'; };
let style, own = null, ownVars = [];
const readOwn = () => { try { return clean(JSON.parse(localStorage.getItem('styleown')), STYLES); } catch { return clean(null, STYLES); } };
/** 套用風格；自訂風格以底稿為基礎，再蓋上推算出的顏色 */
function wear(k) {
  style = k; for (const v of ownVars) root.style.removeProperty(v); ownVars = [];
  if (k !== 'own') { root.dataset.style = k; delete root.dataset.own; return null; }
  own ??= readOwn(); const d = derive(own); root.dataset.style = own.base; root.dataset.own = own.light;
  for (const [n, v] of Object.entries(d.vars)) { root.style.setProperty('--' + n, v); ownVars.push('--' + n); }
  return d;
}
wear(savedStyle());
let state, hist, hours = 6, map, globe, painted;
const tip = $('#tip');
function showTip(e, html) {
  tip.innerHTML = html; tip.hidden = false;
  const r = tip.getBoundingClientRect();
  tip.style.left = Math.max(4, Math.min(innerWidth - r.width - 8, e.clientX + 14)) + 'px';
  tip.style.top = (e.clientY + r.height + 24 > innerHeight ? e.clientY - r.height - 12 : e.clientY + 14) + 'px';
}
const hideTip = () => { tip.hidden = true; };
addEventListener('scroll', hideTip, { passive: true });

// ---------- 狀態 ----------
async function loadState() {
  try { state = await api('/api/state'); } catch {
    document.documentElement.dataset.level = 'critical';
    $('#verdict').innerHTML = `${icon('critical')}<h1>無法連到 NetWatch 服務</h1><p>畫面上的資料已停止更新。請確認 NetWatch 仍在執行。</p>`;
    return;
  }
  const v = state.verdict ?? { level: 'learning', title: '啟動中', detail: '' };
  $('#verdict').innerHTML = `${icon(v.level)}<h1>${esc(v.title)}</h1><p title="${esc(v.detail)}">${esc(v.detail)}</p>`;
  document.documentElement.dataset.level = v.level;
  document.title = `${v.level === 'good' || v.level === 'learning' ? '' : '⚠ '}${v.title}｜NetWatch 一纜無遺`;
  $('#ver').textContent = `v${state.version}`;
  const up = state.update, nv = $('#newver'); nv.hidden = !up; if (up) { nv.textContent = up.progress?.step ? '更新中' : `更新 ${up.version}`; nv.title = '有新版本'; } renderUpdate();
  const m = state.mobile;
  document.querySelectorAll('[data-pc]').forEach(x => x.textContent = PC());
  $('#labtabs [data-b=apps]').hidden = $('#tabs [data-p=live]').hidden = !!m; $('#bgpanel').hidden = !m; if (m) { $('#bg').setAttribute('aria-pressed', m.background); $('#bg').textContent = m.background ? '已開啟' : '已關閉'; }
  $('#meta').textContent = `${m ? `${m.net ?? '沒有網路'}　` : ''}${m && state.gateway?.ok !== false ? '' : `閘道 ${state.gateway?.ip ?? '未知'} ${state.gateway?.ok === false ? '無 ping 回應' : state.gateway?.ok ? '正常' : ''}　`}更新於 ${new Date(state.at).toLocaleTimeString('zh-TW', { hour12: false })}`;
  renderFaults(); renderSpecs(); renderDnsMap(); renderRoutes(); renderOutages(); renderSpace(); renderStorms(); renderHosting(); renderServices(); renderSvcPath(); renderTraffic(); renderNav(); renderDns(); renderBlocking(); renderSide(); renderMine(); renderRegions(); paintCables();
}

// ---------- 更新 ----------
let upOpen = false, upTimer = null, upShown = false;
function renderUpdate() {
  const u = state.update;
  // 從系統匣開始更新時，自動顯示進度
  if (wall) return;
  if (u?.progress?.step && !upShown && !$('#trace').open) { upShown = upOpen = true; $('#trace').showModal(); }
  if (!u && upOpen) $('#trace').close(); // 已更新完成
  if (!upOpen || !u) return;
  const p = u.progress ?? {}, link = `<a href="${esc(u.url)}" target="_blank" rel="noopener">在 GitHub 查看更新內容${u.auto ? '' : '並下載'}</a>`;
  $('#tracebody').innerHTML = `<h2>NetWatch ${esc(u.version)}</h2><p>目前是 ${esc(state.version)}。</p>${p.step ? `<p class="step">${esc(p.step)}${p.percent ? `　${p.percent}%` : ''}</p><div id="upbar"><i style="width:${p.percent}%"></i></div><p class="note">完成後會自動關閉並開啟新版。</p>`
    : `${p.error ? `<p class="err">${esc(p.error)}</p>` : ''}${u.auto ? '<p>按下後會從 GitHub 下載並核對檔案，再自動關閉、換上新版並重新開啟，紀錄和設定都會保留。新版無法啟動時會換回目前的版本。</p><button class="go" id="upgo">更新並重新啟動</button>' : ''}`}<p>${link}</p>`;
  clearTimeout(upTimer); if (p.step) upTimer = setTimeout(loadState, 700);
}
$('#newver').addEventListener('click', () => { upOpen = true; renderUpdate(); $('#trace').showModal(); });
$('#trace').addEventListener('close', () => { upOpen = false; });
$('#tracebody').addEventListener('click', async e => { if (e.target.id !== 'upgo') return; e.target.disabled = true; try { await api('/api/update', { method: 'POST' }); } catch (x) { e.target.insertAdjacentHTML('beforebegin', `<p class="err">${esc(x.message)}</p>`); return; } setTimeout(loadState, 300); });

const srcErr = k => state.sources[k].error ? `<p class="err">更新失敗：${esc(state.sources[k].error)}。${state.sources[k].ts ? `顯示 ${when(state.sources[k].ts)} 的資料。` : ''}</p>` : '';
const localDay = () => new Date().toLocaleDateString('sv');
// ---------- 選擇國家 ----------
const HOME = 'taiwan';
let areas = [], nation = localStorage.getItem('nation') ?? HOME, nat = null, natErr = null, natReq = 0;
let homeNat = null; // 台灣的條數、直達國家與登陸站，格式與其他國家相同；取得前先用地圖內建的資料
const abroadNow = () => nation !== HOME;
const cur = () => !['faults', 'specs'].includes(side) ? null : abroadNow() ? nat : homeNat;
function loadHome(wait = 20e3) { api(`/api/country?id=${HOME}`).then(r => { homeNat = r; if (globe && state) { applyNation(false); drawRoute(false); } }, () => setTimeout(loadHome, wait, Math.min(wait * 2, 600e3))); }
loadHome();
const nationName = id => areas.flatMap(a => a[1]).find(c => c[0] === id)?.[1] ?? id;
const nationCable = id => abroadNow() ? nat?.cables.find(c => c.id === id) : null;
function fillNation() {
  const area = areas.find(a => a[1].some(c => c[0] === nation)) ?? areas[0];
  $('#area').innerHTML = areas.map(a => `<option${a === area ? ' selected' : ''}>${esc(a[0])}</option>`).join('');
  $('#nation').innerHTML = area[1].map(c => `<option value="${c[0]}"${c[0] === nation ? ' selected' : ''}>${esc(c[1])}</option>`).join('');
}
function setNation(id) {
  nation = id; localStorage.setItem('nation', id); nat = natErr = pickedCable = null; const n = ++natReq;
  if (worldOn()) press($('#views'), $('#views [data-v=tw]'));
  fillNation(); showNation(true); if (!abroadNow()) return;
  const ask = first => api(`/api/country?id=${id}`).then(r => { if (n === natReq) nat = r; }, e => { if (n === natReq && first) natErr = e.message; }).then(() => {
    if (n !== natReq) return; first ? showNation(true) : renderSpecs();
    if (nat && !nat.full) setTimeout(() => { if (n === natReq) ask(false); }, 3000); // 全長在背景補上
  });
  ask(true);
}
/** 在海纜分頁選「全球」時，顯示全世界的海纜 */
const worldOn = () => ['faults', 'specs'].includes(side) && $('#views [data-v=globe]').getAttribute('aria-pressed') === 'true';
const tint = id => { let h = 0; for (const c of id) h = (h * 31 + c.charCodeAt(0)) >>> 0; return 'w' + h % 5; };
/** 只有海纜障礙與海纜規格會換國家，路由、DNS 與路徑追蹤一律以台灣為準 */
function applyNation(fly) {
  const on = abroadNow() && ['faults', 'specs'].includes(side), all = worldOn() && !fly;
  $('#maptitle').textContent = { faults: `${nationName(nation)}海纜`, specs: `${nationName(nation)}海纜`, routes: '對外路由', dnsmap: '對外 DNS', svcpath: '路徑追蹤', live: '即時連線', outages: '全球斷網', sats: '衛星', space: '太空天氣', storms: '颱風與海纜', hosting: '雲端機房' }[side];
  if (all) $('#maptitle').textContent = '全球海纜';
  $('#okword').previousElementSibling.classList.toggle('all', all);
  $('#okword').textContent = all ? '沒有通報或沒有資料（顏色只用來區分）' : on ? '沒有通報或沒有資料' : '無通報障礙';
  $('#views [data-v=tw]').textContent = on ? '國家周邊' : '台灣周邊';
  if (!globe) return;
  const key = all ? 'world' : cur() ? nation : on ? 'wait' : 'home';
  if (globe.shown0 !== key) { if (globe.shown0 === 'world') { pickedCable = null; globe.focusCable(null); if (side === 'specs') renderSpecs(); } globe.shown0 = key; globe.choose(all ? { all, ids: new Set(map.cables.map(c => c.id)), landings: map.landings } : key === 'home' ? null : { mix: !on, ids: new Set(cur()?.cables.map(c => c.id)), landings: (cur()?.landings ?? []).map(l => ({ ...l, short: l.name.split(',')[0] })), places: natPlaces() }); painted = null; paintCables(); }
  natBar(all);
  if (fly) flyNation(on);
}
/** 國名標在各國登陸站的中間；同一國在這批海纜中的數量一併標出 */
const NODE_OF = { japan: 'jp', 'south-korea': 'kr', singapore: 'sg', 'united-states': 'us', australia: 'au' }; // 與延遲標籤同一處的國家，條數併入該標籤
function natPlaces() {
  const nat = cur(); if (!nat) return [];
  const mid = id => { const v = nat.landings.filter(l => l.in === id).map(l => l.at.map(x => x * Math.PI / 180)).map(([o, a]) => [Math.cos(a) * Math.cos(o), Math.cos(a) * Math.sin(o), Math.sin(a)]), s = v.reduce((p, q) => p.map((x, i) => x + q[i]), [0, 0, 0]), m = Math.hypot(...s); return v.length && m ? [Math.atan2(s[1], s[0]), Math.asin(s[2] / m)].map(x => x * 180 / Math.PI) : null; };
  const near = id => { const c = mid(id); return c && nat.landings.filter(l => l.in === id).map(l => l.at).sort((a, b) => Math.hypot(a[0] - c[0], a[1] - c[1]) - Math.hypot(b[0] - c[0], b[1] - c[1]))[0]; };
  const n = new Map(); for (const c of nat.cables) if (!c.planned) for (const k of c.to) n.set(k, (n.get(k) ?? 0) + 1);
  return [{ id: nation, own: true, text: nationName(nation), at: near(nation) }, ...[...n].sort((a, b) => b[1] - a[1]).map(([id, k]) => ({ id, text: nationName(id) + (counts ? ` ${k} 條` : ''), at: near(id), node: NODE_OF[id], count: counts ? k : 0 }))].filter(p => p.at);
}
let counts = localStorage.getItem('counts') !== 'off';
const showCounts = () => $('#counts').setAttribute('aria-pressed', counts);
showCounts();
$('#counts').addEventListener('click', () => { counts = !counts; localStorage.setItem('counts', counts ? 'on' : 'off'); showCounts(); if (globe && state) { if (cur() && globe.shown0 === nation) globe.setPlaces(natPlaces()); applyNation(false); } });
$('#reset').addEventListener('click', () => { if (!globe || !state) return; setNation(HOME); drawRoute(false); press($('#views'), $('#views [data-v=tw]')); globe.fly('tw'); });
function natBar(all) {
  const nat = cur();
  if (all) {
    const c = map.cables.find(c => c.id === pickedCable), b = $('#natbar'); b.hidden = !c && !counts; $('#domword').hidden = true;
    b.innerHTML = c ? `<span><b>${esc(c.name)}</b>再點一次或點空白處，恢復全部</span>` : `<span><b>${map.cables.length}</b>條海纜，點選可單獨顯示</span>`; return;
  }
  $('#domword').hidden = !nat; const b = $('#natbar'); b.hidden = !nat || !counts; if (b.hidden) return;
  const live = nat.cables.filter(c => !c.planned), far = new Set(live.flatMap(c => c.to)), cell = (v, k) => v ? `<span><b>${v}</b>${k}</span>` : '';
  b.innerHTML = cell(live.filter(c => c.to.length).length, '條國際海纜') + cell(live.filter(c => !c.to.length).length, '條國內海纜') + cell(far.size, '個直達國家') + cell(nat.landings.filter(l => l.own).length, '個登陸站');
}
function flyNation(on) {
  const own = on ? nat?.landings.filter(l => l.own).map(l => l.at) : null; if (on && !own?.length) return;
  press($('#views'), $(`#views [data-v=${on ? 'tw' : 'asia'}]`)); on ? globe.frameOn(own) : globe.fly('asia');
}
function showNation(fly) { if (!state) return; renderFaults(); renderSpecs(); applyNation(fly); drawRoute(false); }
$('#area').addEventListener('change', e => setNation(areas[e.target.selectedIndex][1][0][0]));
$('#nation').addEventListener('change', e => setNation(e.target.value));
/** 障礙公告只有台灣的，其他國家只能指出同時連到台灣的海纜 */
function foreignFaults() {
  const name = esc(nationName(nation)), wait = natErr ? `<p class="err">${name}的海纜資料取得失敗：${esc(natErr)}</p><div class="seg acts"><button data-retry>重試</button></div>` : '<p class="note">讀取海纜資料中…</p>';
  const cs = nat?.cables ?? [], shared = cs.filter(c => c.to.includes(HOME)), bad = shared.filter(c => cableFaults(c.id).length);
  return `<h2>沒有${name}的障礙公告</h2><p class="note">NetWatch 的障礙資料來自台灣的<a href="${state.urls.fault}" target="_blank" rel="noopener">數位發展部</a>，只涵蓋連到台灣的海纜。其他海纜就算有障礙，這裡也不會知道。</p>${!nat ? wait : `<p>${name}共有 ${cs.length} 條海纜：國際 ${cs.filter(c => c.to.length && !c.planned).length} 條、國內 ${cs.filter(c => !c.to.length && !c.planned).length} 條、規劃中 ${cs.filter(c => c.planned).length} 條。</p>
    <p class="sub">同時連到台灣，有障礙通報</p>${bad.map(c => `<div class="fault"><h3>${esc(c.name)}</h3><ul>${cableFaults(c.id).map(x => `<li>${esc(x.detail)}<br><span class="muted">${x.since} 起，${esc(x.retiring ? `預計 ${x.eta ?? ''} 除役` : `預計 ${x.eta ?? x.etaText} 修復`)}</span></li>`).join('')}</ul></div>`).join('') || `<p class="note">${shared.length ? '目前沒有。' : `${name}沒有直接連到台灣的海纜。`}</p>`}
    ${shared.length > bad.length ? `<p class="sub">同時連到台灣，沒有通報</p><p>${shared.filter(c => !bad.includes(c)).map(c => `<span class="chip">${esc(c.name)}${c.planned ? '（規劃中）' : ''}</span>`).join('')}</p>` : ''}`}`;
}
$('.side').addEventListener('click', e => { if ('retry' in e.target.dataset) setNation(nation); });
function renderFaults() {
  if (abroadNow()) return void ($('#faults').innerHTML = foreignFaults());
  const f = state.faults, groups = new Map();
  for (const x of f?.faults ?? []) { const k = x.code ?? x.name; groups.has(k) ? groups.get(k).push(x) : groups.set(k, [x]); }
  const item = xs => {
    const cut = xs.some(x => x.kind === 'cut');
    return `<div class="fault"><div class="row"><h3>${esc(xs[0].name)} ${xs[0].code ? `<span class="muted">${esc(xs[0].code)}</span>` : ''}</h3><span class="st">${icon(cut ? 'critical' : 'warning')}${cut ? '斷纜' : '部分受損'}</span></div><ul>${xs.map(x =>
      `<li>${esc(x.detail)}<br><span class="muted">${x.since} 起，${x.retiring ? `預計 ${x.eta ?? ""} 除役，不再修復` : x.eta ? `預計 ${x.eta} 修復${x.eta < localDay() ? '（已逾期）' : ''}` : esc(x.etaText)}${x.alt ? `；替代 ${esc(x.alt)}` : ''}${x.mapId ? '' : "；地圖無此路線"}</span></li>`).join('')}</ul></div>`;
  };
  const all = [...groups.values()], intl = all.filter(g => !g[0].domestic), dom = all.filter(g => g[0].domestic);
  $('#faults').innerHTML = `<h2>${f ? `目前 ${all.length} 條海纜障礙中` : '海纜障礙'}</h2>
    <p class="note">${f ? `<a href="${state.urls.fault}" target="_blank" rel="noopener">數位發展部公告</a>，${f.updated ?? '日期不明'} 版` : '尚未取得官方資料'}</p>${srcErr('faults')}
    ${intl.length ? `<p class="sub">國際海纜</p>${intl.map(item).join('')}` : ''}${dom.length ? `<p class="sub">國內離島海纜</p>${dom.map(item).join('')}` : ''}
    ${f && !all.length ? '<p>官方清單目前沒有障礙。</p>' : ''}
    <p class="sub">計畫性維修</p>${state.maintenance?.length ? state.maintenance.map(m => `<div class="fault"><h3>${esc(m.name)}</h3>${esc(m.detail)}<br><span class="muted">${esc(m.eta)}</span></div>`).join('') : `<p class="note">${state.maintenance ? '目前沒有公告。' : '尚未取得資料。'}</p>`}`;
}

// ---------- 流量 ----------
const PC = () => state?.mobile ? '這支手機' : '這台電腦';
const size = v => { const u = ['B', 'KB', 'MB', 'GB', 'TB']; let i = 0; while (v >= 1000 && i < 4) { v /= 1000; i++; } return `${v >= 100 || !i ? Math.round(v) : v.toFixed(1)} ${u[i]}`; };
const bits = v => v >= 1e12 ? `${(v / 1e12).toFixed(2)} Tbps` : `${Math.round(v / 1e9)} Gbps`;
function renderTraffic() {
  const { tpix: x, tpixError, pc } = state.traffic, r = pc?.rate, old = x?.at && Date.now() - x.at > 30 * 60e3;
  const top = Math.max(1, ...(pc?.recent ?? []).flat()), line = k => pc.recent.map((v, i) => `${(60 - pc.recent.length + i) * 2},${(27 - v[k] / top * 25).toFixed(1)}`).join(' ');
  const start = pc && new Date(pc.from), since = start && (start.getHours() || start.getMinutes() > 1) ? `（${start.toLocaleTimeString('zh-TW', { hour: '2-digit', minute: '2-digit', hour12: false })} 起）` : '';
  const row = (name, big, note, extra = '') => `<div class="tf"><strong>${name}</strong><span class="big">${big}</span><span class="muted" title="${esc(note)}">${esc(note)}</span>${extra}</div>`;
  $('#traffic').innerHTML = row(PC(), r ? `↓ ${size(r.rx)}/秒　↑ ${size(r.tx)}/秒` : pc ? '量測中' : '讀取不到網路介面', pc ? `今天${since}下載 ${size(pc.rx)}，上傳 ${size(pc.tx)}；${state.mobile ? '所有 App 合計，只在監測期間累計' : '含區域網路與遠端桌面'}` : '',
      '<span class="tx">' + (state.mini == null ? '' : `<button class="lnk" id="minigo">${state.mini ? '關閉小視窗' : '開啟小視窗'}</button>`) + (pc?.recent.length > 1 ? `<svg viewBox="0 0 120 28" preserveAspectRatio="none" role="img" aria-label="最近十分鐘的下載與上傳"><polyline class="l l0" points="${line(0)}"/><polyline class="l l1" points="${line(1)}"/></svg>` : '') + '</span>')
    + row('台灣 TPIX 交換量', x ? `${bits(x.now)}　約 ${size(x.now / 8)}/秒` : tpixError ? '更新失敗' : '讀取中', x ? `不是海纜流量；24 小時平均 ${bits(x.avg)}，最高 ${bits(x.max)}；${old ? '資料停在' : '更新於'} ${when(x.at)}` : tpixError ?? '', x ? `<a href="${esc(x.page)}" target="_blank" rel="noopener">來源</a>` : '');
}
$('#traffic').addEventListener('click', async e => { if (e.target.id !== 'minigo') return; e.target.disabled = true; try { await api(`/api/mini?on=${+!state.mini}`, { method: 'POST' }); } catch { /* 下次更新時恢復 */ } setTimeout(loadState, 400); });
const capText = c => c?.cap ? `${c.cap.tbps} Tbps${c.cap.more ? ' 以上' : ''}` : null;
const capLine = c => `${c?.length ? `全長 ${esc(c.length.replace('km', '公里'))}，` : ''}${c?.cap ? `設計容量 ${capText(c)}（最多約每秒 ${size(c.cap.tbps / 8 * 1e12)}${c.cap.old ? '，早期數字，可能已擴充' : ''}）` : '設計容量未查到'}`;
function renderSpecs() {
  const box = $('#specs'), focus = document.activeElement?.dataset?.cable, top = box.scrollTop, on = abroadNow(), on0 = on, all = on ? nat?.cables ?? [] : state.cables.filter(c => c.regions?.length);
  if (on && !nat) return void (box.innerHTML = foreignFaults());
  const watched = new Set(state.cables.map(c => c.id));
  const live = all.filter(c => !c.planned).sort((a, b) => (b.cap?.tbps ?? 0) - (a.cap?.tbps ?? 0) || (on ? (b.rfs ?? 0) - (a.rfs ?? 0) : 0)), now = on ? live.filter(c => c.to.length) : live, dom = on ? live.filter(c => !c.to.length) : [], plan = all.filter(c => c.planned).sort((a, b) => (a.rfs ?? 9999) - (b.rfs ?? 9999));
  const row = c => {
    const fs = cableFaults(c.id), cut = fs.some(f => f.kind === 'cut'), on = pickedCable === c.id, far = c.to?.map(nationName);
    const cell = (k, v) => `<div><dt>${k}</dt><dd>${v}</dd></div>`;
    return `<div class="spec${on ? ' on' : ''}"><button data-cable="${c.id}" aria-pressed="${on}"><strong>${esc(c.name)}</strong><span class="st">${c.planned ? `<span class="muted">規劃中</span>` : !watched.has(c.id) ? '' : `${icon(cut ? 'critical' : fs.length ? 'warning' : 'good')}${cut ? '斷纜' : fs.length ? '部分受損' : '無通報'}`}</span></button>
      <dl>${on0 && !c.cap ? '' : cell('設計容量', c.cap ? `<b>${capText(c)}</b>` : '未查到') + cell('最多每秒', c.cap ? `約 ${size(c.cap.tbps / 8 * 1e12)}` : '—')}${cell('全長', c.length ? esc(c.length.replace('km', '公里')) : on0 && !nat.full ? '讀取中' : '未查到')}${cell(c.planned ? '預計啟用' : '啟用', c.rfs ? `${c.rfs} 年` : '未公布')}</dl>
      <span class="muted">${far ? far.length ? `連到${far.length > 6 && !on ? `${far.slice(0, 6).join('、')}等 ${far.length} 國，點選看全部` : far.join('、')}` : '國內海纜' : `台灣直達${c.regions.map(r => CC[r] ?? r).join('、')}`}${c.cap?.old ? '；容量為早期數字，可能已擴充' : ''}${c.cap ? `　<a href="${esc(c.cap.src)}" target="_blank" rel="noopener">來源</a>` : ''}</span></div>`;
  };
  box.innerHTML = `<h2>${now.length} 條國際海纜連到${esc(nationName(nation))}</h2><p class="note">設計容量是整個系統最多能傳的量，不是現在的流量；${on ? '只整理了部分連到台灣的海纜，查不到的不列。' : '各海纜的即時流量業者沒有公開。'}點選可在地球上單獨顯示。</p>${now.map(row).join('')}${dom.length ? `<p class="sub">國內海纜</p>${dom.map(row).join('')}` : ''}${plan.length ? `<p class="sub">規劃中</p>${plan.map(row).join('')}` : ''}`;
  box.scrollTop = top; if (focus) box.querySelector(`[data-cable="${focus}"]`)?.focus({ preventScroll: true });
}
$('#specs').addEventListener('click', e => { const b = e.target.closest('[data-cable]'); if (!b) return; pickedCable = pickedCable === b.dataset.cable ? null : b.dataset.cable; renderSpecs(); if (worldOn()) natBar(true); drawRoute(false); });

// ---------- 分頁 ----------
const PAGES = ['overview', 'services', 'latency', 'dns', 'stats', 'lab', 'events', 'settings'];
const page = () => { const p = location.hash.slice(1); return PAGES.includes(p) ? p : 'overview'; };
function showPage() {
  const p = page(); hideTip();
  for (const el of document.querySelectorAll('[data-page]')) el.hidden = el.dataset.page !== p;
  for (const a of document.querySelectorAll('#nav a')) a.hash === '#' + p ? a.setAttribute('aria-current', 'page') : a.removeAttribute('aria-current');
  scrollTo(0, 0); if (state) renderNav();
  if (p === 'overview' && side === 'live') loadApps(); if (p === 'stats') loadStats(); if (p === 'lab') { loadLab(); loadApps(); loadGame(); } if (p === 'settings') loadSettings();
  p === 'settings' ? $('#cog').setAttribute('aria-current', 'page') : $('#cog').removeAttribute('aria-current');
  if (p === 'latency') drawCharts(); // 剛才看不到的圖表沒有畫
}
addEventListener('hashchange', showPage);
const isBad = x => x.state === 'down' || x.state === 'degraded';
function renderNav() {
  const top = state.events[0]?.id ?? 0;
  // 首次使用時，既有事件不算未讀
  if (page() === 'events' || localStorage.getItem('seen') === null) localStorage.setItem('seen', top);
  const seen = +localStorage.getItem('seen'), fresh = state.events.filter(e => e.id > seen).length;
  const sv = state.services ?? [], n = { services: sv.filter(isBad), latency: [...state.regions, ...state.mine ?? []].filter(isBad), dns: [...(state.blocking?.platforms ?? []).filter(isBad).map(p => ({ name: `${p.name} 遭封鎖`, state: 'down' })), ...state.dns.filter(isBad)] };
  for (const a of document.querySelectorAll('#nav a')) { const k = a.hash.slice(1), b = a.querySelector('b'); if (!b) continue; const c = k === 'events' ? fresh : n[k].length; b.textContent = c > 0 ? c : ''; b.className = c > 0 ? (k === 'events' ? 'on new' : 'on') : ''; b.title = k === 'events' ? '則未讀' : '項異常'; }
  const card = (k, name, all, bad, extra) => { const learn = all.length && all.every(x => x.state === 'learning'), worst = bad.some(x => x.state === 'down') ? 'critical' : 'serious'; return `<a href="#${k}">${icon(!all.length || learn ? 'learning' : bad.length ? worst : 'good')}<strong>${name}</strong><span>${bad.length ? `異常：${bad.map(x => esc(x.name)).join('、')}` : learn ? '建立基準中' : extra}</span></a>`; };
  const e = state.events[0];
  $('#glance').innerHTML = card('services', '服務障礙', sv, n.services, `${sv.length} 個服務沒有異常`) + card('latency', '區域延遲', state.regions, n.latency, `${state.regions.length} 個區域沒有整區異常`) + card('dns', 'DNS', state.dns, n.dns, `${state.dns.length} 台伺服器正常`)
    + `<a href="#events">${icon(e?.level ?? 'good')}<strong>最近事件</strong><span title="${esc(e?.title)}">${e ? `${when(e.ts)} ${esc(e.title)}` : '尚無事件'}</span></a>`;
}

// 名稱就在旁邊，圖示對螢幕閱讀器沒有額外資訊，因此 alt 留空
const logo = x => x.icon ? `<img class="lg" src="icons/${esc(x.icon)}.png" alt="" width="22" height="22" decoding="sync">` : `<i class="lg" aria-hidden="true">${esc([...x.name][0])}</i>`;

// ---------- 常用服務 ----------
const strip = bins => `<svg viewBox="0 0 ${bins.length * 5} 7" preserveAspectRatio="none" aria-hidden="true">${bins.map((b, i) => `<rect class="${b == null ? 'bn' : b >= .5 ? 'b2' : b >= .1 ? 'b1' : 'b0'}" x="${i * 5}" width="4" height="7"/>`).join('')}</svg>`;
function renderServices() {
  const list = state.services ?? []; if (!list.length) { $('#svclist').innerHTML = '<p class="note">設定檔中沒有服務。</p>'; return; }
  const bad = list.filter(s => ['down', 'degraded'].includes(s.state)), wait = list.every(s => s.state === 'learning'), focus = document.activeElement?.dataset?.svc;
  $('#svchead').textContent = wait ? '服務障礙：首次量測中' : state.localFault ? '過半服務連不上，應是自己的網路問題' : bad.length ? `服務障礙：${bad.map(s => s.name).join('、')}` : `服務障礙：${list.length} 個常用服務都沒有異常`;
  $('#svclist').innerHTML = [...new Set(list.map(s => s.group))].map(g => `<div class="panel sg"><h3>${esc(g)}</h3>${list.filter(s => s.group === g).map(s =>
    `<button class="sv" data-svc="${s.id}">${icon(ST[s.state][0])}${logo(s)}<span>${esc(s.name)}</span><span class="t">${s.state === 'ok' ? ms(s.probe.ms) : esc(s.label)}</span>${s.probe.reason ? `<span class="why">${esc(s.probe.reason)}</span>` : ''}${s.official?.items?.length ? `<span class="why">${esc(s.official.items[0])}</span>` : ''}${strip(s.bins)}</button>`).join('')}</div>`).join('');
  if (focus) $(`[data-svc="${focus}"]`)?.focus({ preventScroll: true });
}
function serviceDetail(id) {
  const s = state.services.find(x => x.id === id), l = s.last, max = l ? Math.max(1, l.dns ?? 0, l.tcp ?? 0, l.tls ?? 0, l.ttfb ?? 0) : 1, o = s.official;
  const LV2 = { none: '沒有通報問題', minor: '局部問題', major: '重大障礙', unknown: '無法取得' };
  $('#tracebody').innerHTML = `<h2 class="wl">${logo(s)}${esc(s.name)}</h2><p>${badge(s.state, esc(s.label))}</p><p class="sub">從${PC()}實測</p>${l ? `<p class="note">${esc(s.host)}，${when(l.at)}${l.status ? `，HTTP ${l.status}${l.status >= 400 && l.status < 500 ? '（拒絕自動程式，但伺服器有回應）' : ''}` : ''}</p>${l.err ? `<p class="err">${esc(l.err)}</p>` : ''}${[['DNS 解析', l.dns], ['建立連線', l.tcp], ['加密交握', l.tls], ['等待回應', l.ttfb]].map(([n, v]) => `<div class="stage"><span>${n}</span>${v == null ? '<span class="muted">未完成</span><span></span>' : `<i style="width:${v / max * 100}%"></i><span class="num">${ms(v)}</span>`}</div>`).join('')}` : '<p class="note">尚無資料。</p>'}
    <p class="sub">官方公告</p>${s.officialUrl ? `<p>${o ? LV2[o.level] : '尚未取得'}${o?.error ? `（${esc(o.error)}）` : ''}${s.scope ? `<br><span class="muted">只涵蓋${esc(s.scope)}，不含一般使用者的 App</span>` : ''}</p>${o?.items?.length ? `<ul>${o.items.map(i => `<li>${esc(i)}</li>`).join('')}</ul>` : ''}<p><a href="${esc(s.officialUrl)}" target="_blank" rel="noopener">開啟官方狀態頁</a></p>` : '<p class="note">這項服務沒有可自動讀取的官方狀態，只能靠實測判斷。</p>'}
    <p class="note">實測只看首頁有沒有回應。若這裡正常但 App 不能用，可能是登入或傳訊息等內部功能的問題。</p>`;
  $('#trace').showModal();
}

// ---------- 路由 ----------
const segHtml = segs => segs.map(s => `<span class="org">${logo({ icon: s.icon, name: s.org })}<b>${esc(s.org)}</b></span>${s.places.length ? ` ${s.places.map(p => esc(p.name)).join('、')}` : ''}`).join('<i>→</i>');
const cableName = id => { const c = state.cables.find(c => c.id === id); return c ? `${c.name}${c.cap ? `　${capText(c)}` : ''}` : id; };
const CC = { jp: '日本', kr: '韓國', hk: '香港', cn: '中國', sg: '新加坡', us: '美國', au: '澳洲', eu: '歐洲', de: '德國', gb: '英國', fr: '法國', nl: '荷蘭' };
/** 可能經過的海纜；只是推估，因此固定附上依據 */
function cableHtml(c, open, city) {
  if (!c) return '';
  if (c.via === 'tw') return '<span class="cb">在台灣境內回應，不需要經過國際海纜</span>';
  if (!c.via) return '<span class="cb">沒有看到境外節點，無法推估海纜</span>';
  const to = CC[c.via] ?? c.via.toUpperCase();
  if (!c.ok.length && !c.cut.length) return `<span class="cb">台灣沒有直達${to}的海纜，無法推估</span>`;
  if (!open) return `<span class="cb">出境到${to}，可能走 ${c.ok.length} 條海纜${c.cut.length ? `，另有 ${c.cut.length} 條斷纜中` : ''}</span>`;
  const chip = (id, x = '') => city ? `<button class="chip${x}" data-seg="${id}" aria-pressed="${pickedSeg === id}">${esc(cableName(id))}</button>` : `<span class="chip${x}">${esc(cableName(id))}</span>`;
  const sg = city && pickedSeg && segment(pickedSeg, c.via, city);
  return `<span class="cb"><strong>可能的海纜（台灣到${to}）</strong>${city ? '<span class="muted">　點選可單獨顯示</span>' : ''}<br>${c.ok.map(id => chip(id)).join('') || '沒有未斷纜的直達系統'}${c.cut.length ? `<br><strong>斷纜中，可能性低</strong><br>${c.cut.map(id => chip(id, ' down')).join('')}` : ''}${sg ? `<br><strong>${esc(state.cables.find(q => q.id === pickedSeg)?.name)}</strong>：台灣到${to}這段約 ${sg.km.toLocaleString()} 公里，光在海纜中來回至少 ${Math.round(sg.km / 100)} ms` : ''}<br><span class="muted">${c.basis === 'trace' ? '依路由看到的第一個境外地點推估' : c.basis === 'site' ? '依 DNS 回報的機房位置推估' : '路由沒有看到境外節點，以目的地推估'}，無法確認實際走哪一條。</span></span>`;
}
let cmp = null, cmpHtml = '', picked = null, pickedSeg = null, pickedDns = null, side = 'faults', svcSel = null, svcRes = null, svcErr = null, svcReq = 0, pickedCable = null, dnsRes = null, dnsErr = null, dnsReq = 0;
const DAY = 864e5;
function renderRoutes() {
  if (cmp) return renderCompare();
  const box = $('#routes'), focus = document.activeElement?.dataset?.route, top = box.scrollTop, rs = state.routes ?? {};
  const n = Object.keys(rs).length, total = state.regions.filter(r => !r.domestic).reduce((s, r) => s + r.targets.length, 0);
  box.innerHTML = `<h2>到海外的實際路徑</h2><p class="note">${n < total ? `首次追蹤中，已完成 ${n}／${total}。` : ''}點選路徑可在地球儀上顯示。城市由路由器主機名稱推測，未回應的節點不會列出。</p>${recentHtml()}${state.regions.filter(r => !r.domestic).map(r => {
    const items = r.targets.filter(t => rs[t.id]);
    return items.length ? `<p class="sub">${esc(r.name)}</p>${items.map(t => {
      const x = rs[t.id], c = x.changes[0], abroad = x.segments.some(s => s.places.some(p => p.cc !== 'tw'));
      return `<button class="route" data-route="${t.id}" aria-pressed="${picked === t.id}"><span class="row"><strong class="wl">${logo(t)}${esc(t.name)}</strong><span class="muted">${x.pending ? '疑似改道，複查中' : x.multi ? '多重路徑' : c && Date.now() - c.at < DAY ? `${when(c.at)} 改道` : ''}</span></span>
        <span class="segs" style="display:block">${segHtml(x.segments)}${abroad || x.segments.length > 1 ? '' : '<i>→</i><span class="muted">之後的節點不回應</span>'}</span>
        ${c && Date.now() - c.at < 7 * DAY ? `<span class="chg" style="display:block">原本 ${esc(c.from)}<br>現在 ${esc(c.to)}</span>` : ''}${picked === t.id ? '' : cableHtml(x.cables)}</button>${picked === t.id ? `<div class="detail">${cableHtml(x.cables, true, legTo(x, t, r).at)}${x.changes.length ? `<p class="sub">改道紀錄</p>${x.changes.map(c => cmpBtn(t.id, c.at, when(c.at))).join('')}` : ''}</div>` : ''}`;
    }).join('')}` : '';
  }).join('')}`;
  box.scrollTop = top; if (focus) box.querySelector(`[data-route="${focus}"]`)?.focus();
  drawRoute(false);
}
let net = null, cutKey = '', cutNow = new Set();
/** 讓各段沿著海纜與陸上骨幹走；斷線的海纜盡量避開 */
function follow(pts) {
  if (!net) return pts;
  return pts.map((p, i) => { if (!i || p.skip) return p; const w = net(pts[i - 1].at, p.at, cutNow); return w ? { ...p, via: w.path } : p; });
}
function drawRoute(fly) {
  if (!globe) return;
  const cuts = (state.faults?.faults ?? []).filter(f => f.kind === 'cut' && f.mapId).map(f => f.mapId).sort(); if (cuts.join() !== cutKey) { cutKey = cuts.join(); cutNow = new Set(cuts); }
  globe.focusCable(side === 'specs' || worldOn() ? pickedCable : null, (abroadNow() ? nationCable(pickedCable) : cur()?.cables.find(c => c.id === pickedCable))?.points);
  globe.showCables(!bare(side)); globe.setMarks(side === 'outages' ? outageMarks() : side === 'hosting' ? hostMarks() : null); drawSats();
  drawSpace(); drawStorms();
  if (['sats', 'space', 'storms', 'hosting'].includes(side)) return globe.setRoutes(null);
  if (side === 'live') return drawLive(fly);
  if (side === 'svcpath') return drawSvc(fly);
  if (side === 'dnsmap') return drawDns(fly);
  if (side === 'routes' && cmp) return drawCompare(fly);
  const x = side === 'routes' && picked && state.routes?.[picked];
  if (!x) return globe.setRoutes(null);
  const r = state.regions.find(q => q.targets.some(t => t.id === picked)), own = r.targets.find(t => t.id === picked), pts = pathPts(x.segments, own, r);
  if (own.icon) pts[pts.length - 1] = { ...pts.at(-1), icons: [own.icon] };
  const leg = legTo(x, own, r), cutIds = new Set(x.cables.cut);
  const segs = [...x.cables.ok, ...x.cables.cut].filter(id => !pickedSeg || id === pickedSeg).map(id => ({ id, cut: cutIds.has(id), path: segment(id, x.cables.via, leg.at)?.path })).filter(s => s.path);
  if (segs.length) pts[1] = { ...pts[1], skip: true };
  globe.setRoutes([follow(pts)], fly, segs);
}
function pathPts(segments, own, r) {
  const dest = cityOf(own, r), pts = [{ name: '台灣', at: NODE_AT.tw }];
  for (const p of segments.flatMap(s => s.places)) if (p.at && p.cc !== 'tw' && p.name !== pts.at(-1).name) pts.push({ name: p.name, at: p.at });
  // 沒有量到端點所在城市時，最後一段是推估
  const l = pts.at(-1).at; if (pts.length === 1 || Math.hypot(dest.at[0] - l[0], dest.at[1] - l[1]) > 2) pts.push({ ...dest, dash: true });
  return pts;
}
// ---------- 改道前後比較 ----------
/** 中文接英文時補空格 */
const pad = s => (/^[\x21-\x7e]/.test(s) ? ' ' : '') + s;
const WAS = '#ffa94d', NOW = '#c48cff';
const cmpBtn = (id, at, label) => `<button class="cmpb" data-cmp="${id}" data-at="${at}"><span>${esc(label)}</span><b>比較</b></button>`;
/** 各端點最近 7 天的改道，新的在前 */
function recentHtml() {
  const xs = state.regions.flatMap(r => r.targets.flatMap(t => (state.routes?.[t.id]?.changes ?? []).map(c => ({ id: t.id, at: c.at, name: t.name })))).filter(c => state.now - c.at < 7 * DAY).sort((a, b) => b.at - a.at);
  return xs.length ? `<div class="recent"><p class="sub">最近 7 天改道 ${xs.length} 次</p>${xs.slice(0, 3).map(c => cmpBtn(c.id, c.at, `${when(c.at)} ${c.name}`)).join('')}${xs.length > 3 ? '<p class="note">更早的紀錄請點選下方的路徑查看。</p>' : ''}</div>` : '';
}
async function openCompare(id, at) {
  picked = id; pickedSeg = null; cmp = { id, at }; cmpHtml = '';
  setSide('routes'); if (page() !== 'overview') location.hash = 'overview';
  renderCompare();
  const mine = cmp;
  try { const r = await api(`/api/routechange?id=${encodeURIComponent(id)}&at=${at}`); if (cmp !== mine) return; cmp.data = r; } catch (x) { if (cmp !== mine) return; cmp.error = x.message; }
  renderCompare(); drawRoute(true);
  if (innerWidth <= 960) $('.mapsec').scrollIntoView({ block: 'start' });
}
function closeCompare() { cmp = null; cmpHtml = ''; $('#cmplegend').hidden = true; $('#maplegend').hidden = false; renderRoutes(); drawRoute(true); }
function renderCompare() {
  const d = cmp.data, show = side === 'routes'; $('#cmplegend').hidden = !show || !d?.full; $('#maplegend').hidden = show;
  const pc = x => x >= .005 ? `丟包 ${(x * 100).toFixed(x < .1 ? 1 : 0)}%` : '沒有丟包';
  const side2 = (x, cls, label, odd) => `<div class="cmps ${cls}"><strong>${label}</strong><span class="segs">${x.segments.length ? segHtml(x.segments) : esc(x.text)}</span>${odd.length ? `<span class="chips">${odd.map(o => `<span class="chip">${esc(o)}</span>`).join('')}</span>` : ''}<span class="q">${x.quality.n && x.quality.ms != null ? `<b>${ms(x.quality.ms)}</b> ${pc(x.quality.loss)}<br><span class="muted">${when(x.quality.from)} 到 ${when(x.quality.to)}，${x.quality.n} 次量測</span>` : '<span class="muted">這段時間沒有量測紀錄</span>'}</span></div>`;
  let html = '<button class="lnk" data-cmpx>返回路由清單</button>';
  if (cmp.error) html += `<p class="err">${esc(cmp.error)}</p>`; else if (!d) html += '<p class="step">正在整理改道前後的紀錄…</p>';
  else {
    const a = d.before.quality, b = d.after.quality, both = a.n >= 10 && b.n >= 10 && a.ms != null && b.ms != null, diff = both ? b.ms - a.ms : 0, same = Math.abs(diff) < Math.max(3, a.ms * .05);
    const loss = both ? b.loss - a.loss : 0, all = (o, k) => [...o.orgs, ...o.places], word = [[d.gone, '不再經過'], [d.came, '改為經過']].filter(x => all(x[0]).length).map(x => `${x[1]}${pad(all(x[0]).join('、'))}`).join('，');
    html += `<h2>往${esc(d.region)}（${esc(d.name)}）</h2><p class="note">${when(d.at)} 確認改道${d.current ? '，目前仍走這條' : '，之後又改道過'}</p>
      <p class="cmpsum">${icon(!both ? 'learning' : loss >= .02 || (diff > 0 && !same) ? 'warning' : 'good')}<span>${word ? `${esc(word)}。` : ''}${!both ? '改道前後的量測不足，無法比較延遲。' : same ? `延遲差不多（${ms(a.ms)} 與 ${ms(b.ms)}）。` : `延遲${diff > 0 ? '增加' : '減少'}約 ${ms(Math.abs(diff))}。`}${loss >= .02 ? `丟包增加 ${(loss * 100).toFixed(0)} 個百分點。` : loss <= -.02 ? `丟包減少 ${(-loss * 100).toFixed(0)} 個百分點。` : ''}</span></p>
      ${side2(d.before, 'was', '改變前', all(d.gone))}${side2(d.after, 'now', '改變後', all(d.came))}
      <p class="note">${d.full ? '' : '這筆是 2.10.0 以前的紀錄，只有電信商與國家，無法在地球上畫出完整路徑。'}標籤是只出現在這一側的電信商或國家。延遲取前後各最多 6 小時的中位數，也會受尖峰時段影響，不一定都是改道造成。</p>`;
    const more = (state.routes?.[cmp.id]?.changes ?? []).filter(c => c.at !== cmp.at);
    if (more.length) html += `<p class="sub">這個端點的其他改道</p>${more.map(c => cmpBtn(cmp.id, c.at, when(c.at))).join('')}`;
  }
  if (html !== cmpHtml) $('#routes').innerHTML = cmpHtml = html;
}
function drawCompare(fly) {
  const d = cmp.data; if (!d?.full) return globe.setRoutes(null);
  const r = state.regions.find(q => q.targets.some(t => t.id === cmp.id)), own = r.targets.find(t => t.id === cmp.id);
  const make = (x, tone, lift) => { const p = pathPts(x.segments, own, r); p[0] = { ...p[0], tone, lift, wide: tone === WAS }; if (own.icon) p[p.length - 1] = { ...p.at(-1), icons: [own.icon] }; return follow(p); };
  globe.setRoutes([make(d.before, WAS, 1.9), make(d.after, NOW, 1)], fly);
}
const CITY_AT = { 東京: [139.7, 35.7], 首爾: [127, 37.5], 香港: [114.2, 22.3], 上海: [121.5, 31.2], 深圳: [114.1, 22.6], 新加坡: [103.8, 1.35], 奧勒岡: [-119.7, 45.8], 洛杉磯: [-118.2, 34], 雪梨: [151.2, -33.9], 法蘭克福: [8.7, 50.1] };
/** 端點名稱結尾是城市，例如「AWS 東京」；認不出來時用區域代表位置 */
const cityOf = (t, r) => { const c = Object.keys(CITY_AT).find(k => t.name.endsWith(k)); return c ? { name: c, at: CITY_AT[c] } : { name: r.name, at: NODE_AT[r.id] }; };
/** 離開台灣後的第一站：優先用量到的地點 */
function legTo(x, t, r) { const p = x.segments.flatMap(s => s.places).find(p => p.cc && p.cc !== 'tw'); return p?.at ? p : cityOf(t, r); }
const segCache = new Map();
function segment(id, region, city) {
  const c = map?.cables.find(q => q.id === id); if (!c || !region) return null;
  const k = `${id}|${region}|${city}`; if (!segCache.has(k)) segCache.set(k, cableSegment(c, map.landings, region, city));
  return segCache.get(k);
}
$('#routes').addEventListener('click', e => {
  if (e.target.closest('[data-cmpx]')) return closeCompare();
  const m = e.target.closest('[data-cmp]'); if (m) return openCompare(m.dataset.cmp, +m.dataset.at);
  const g = e.target.closest('[data-seg]');
  if (g) { pickedSeg = pickedSeg === g.dataset.seg ? null : g.dataset.seg; renderRoutes(); return drawRoute(true); }
  const b = e.target.closest('[data-route]'); if (!b) return;
  picked = picked === b.dataset.route ? null : b.dataset.route; pickedSeg = null;
  renderRoutes();
  if (picked) $('#views').querySelectorAll('button').forEach(x => x.setAttribute('aria-pressed', false));
  drawRoute(true);
});
// ---------- 路徑追蹤（服務或自行輸入的目的地） ----------
const typed = id => id?.startsWith('ip:') ? id.slice(3) : null;
/** 目前追蹤的對象；自行輸入的目的地以主機名稱、業者或位址稱呼 */
const svcNow = () => { const t = typed(svcSel); return t ? { id: svcSel, name: t, icon: svcRes?.icon } : state.services.find(x => x.id === svcSel); };
function openService(id, fresh) {
  const n = ++svcReq; svcSel = id; svcErr = null; if (svcRes?.id !== id || fresh) svcRes = null;
  setSide('svcpath'); if (page() !== 'overview') location.hash = 'overview';
  renderSvcPath();
  api(`/api/svcpath?${typed(id) ? `target=${encodeURIComponent(typed(id))}` : `id=${id}`}${fresh ? '&fresh=1' : ''}`, { method: 'POST' }).then(r => { if (n !== svcReq) return; if (typed(id) && r.id) svcSel = r.id; if (r.error) svcErr = r.error; else svcRes = r; }, e => { if (n === svcReq) svcErr = e.message; })
    .then(() => { if (n === svcReq) { renderSvcPath(); drawRoute(true); } });
}
/** 自行輸入的目的地沒有圖示時留白 */
const mark = x => typed(x.id) && !x.icon ? '' : logo(x);
/** 逐一列出節點；end 為目的地延遲的備用值 */
function hopsHtml(s, r, end, alive) {
  const hops = []; let last = 0;
  for (const h of r.hops) {
    if (h.ttl > last + 1) hops.push(`<li class="gap">第 ${last + 1}${h.ttl > last + 2 ? `–${h.ttl - 1}` : ''} 個節點沒有回應</li>`);
    last = h.ttl; const where = h.end ? r.place?.name : h.place;
    hops.push(`<li class="${h.end ? 'end' : ''}"><span class="row"><span class="org"><span class="no">${h.ttl}</span>${h.local ? '<b>自家或電信商內部網路</b>' : `${mark(h.end ? s : { icon: h.icon, name: h.org ?? '?' })}<b>${esc(h.end ? s.name : h.org ?? '未知業者')}</b>`}${where ? ` ${esc(where)}` : ''}</span><span class="num">${h.ms == null ? '—' : ms(h.ms)}</span></span><span class="muted">${esc(h.ip)}${h.host && !h.local ? `　${esc(h.host)}` : ''}</span></li>`);
  }
  if (!r.reached) hops.push(`<li class="gap">之後的節點不回應</li><li class="end"><span class="row"><span class="org">${mark(s)}<b>${esc(s.name)}</b>${r.place ? ` ${esc(r.place.name)}` : ''}</span><span class="num">${end != null ? ms(end) : '—'}</span></span><span class="muted">${esc(r.ip)}${alive ? '，不回應追蹤，但連得上' : alive === null ? '，沒有回應，可能擋下追蹤或不在線上' : '，連不上'}</span></li>`);
  return `<ol class="hops"><li><b>${PC()}</b></li>${hops.join('')}</ol><p class="note">${when(r.at)} 追蹤。「—」表示該節點不回應延遲量測，不代表故障；中間節點比後面慢也屬正常。</p>`;
}
const ipLine = r => r.hops.length && r.hops.every(h => h.local) && r.reached ? `區網內的位址；共 ${r.hops.at(-1).ttl} 個節點` : `${r.host !== r.ip ? `位址 ${esc(r.ip)}；` : ''}${r.org ? `由 ${esc(r.org)} 營運` : '查不到營運業者'}，${r.place ? `位於${esc(r.place.name)}` : '無法確認所在城市'}；${r.reached ? `共 ${r.hops.at(-1).ttl} 個節點` : r.connected ? '目的地不回應追蹤，但連得上' : '追蹤沒有抵達目的地，以下是封包能走到的地方'}`;
function renderSvcPath() {
  const wrap = $('#svcpath'), box = $('#svcbody'), s = svcNow(), ip = typed(svcSel), top = wrap.scrollTop, a = document.activeElement, key = box.contains(a) ? ['svcgo', 'act'].find(k => a.dataset[k]) : null, sel = key && `[data-${key}="${a.dataset[key]}"]`;
  const pick = `<div class="picks">${state.services.map(x => `<button data-svcgo="${x.id}" title="${esc(x.name)}" aria-label="${esc(x.name)}" aria-pressed="${x.id === svcSel}">${logo(x)}</button>`).join('')}</div>`;
  let body = `<p class="note">輸入 IP 或網域，或選一個服務，查看從${PC()}到它沿途經過的節點。</p>`;
  if (s) {
    const r = svcRes;
    body = `<h2 class="wl">${mark(s)}${esc(s.name)}</h2>${ip ? '' : `<p>${badge(s.state, esc(s.label))}</p>`}${svcErr ? `<p class="err">${esc(svcErr)}</p>` : !r ? '<p class="note">正在追蹤到目的地的每個節點，約需 5 到 15 秒，沒有回應時會再久一些。</p>' : `<p class="site">${ip ? ipLine(r) + (r.entry ? `</p><p class="cmpsum">${icon('warning')}<span><b>這是 Anycast 入口，不一定是伺服器所在地。</b>${ENTRY}${peer(r.ip)?.reply != null ? `<br>伺服器回應約 <b>${ms(peer(r.ip).reply)}</b>。${FAR()}` : ''}</span>` : '') : `${r.place ? `由${esc(r.place.name)}的機房服務` : '業者沒有標示機房位置'}${r.connected ? '' : '；目前連不上，以下是封包能走到的地方'}`}</p>${!ip && r.place ? '<p class="note">依網站回應的機房代碼或主機名稱判斷。大型服務的 DNS 會輪流分配不同機房，重新追蹤可能換到別的城市。</p>' : ''}<p class="segs">${segHtml(r.segments)}</p>${hopsHtml(s, r, s.last?.tcp, r.connected || (ip ? null : false))}${r.hops.length && r.hops.every(h => h.local) ? '' : cableHtml(r.cables, true)}`}
      <div class="seg acts">${r || svcErr ? '<button data-act="again">重新追蹤</button>' : ''}${ip ? '' : '<button data-act="detail">連線階段與官方公告</button>'}</div>`;
  }
  box.innerHTML = pick + body; wrap.scrollTop = top; if (sel) box.querySelector(sel)?.focus({ preventScroll: true });
}
function drawSvc(fly) {
  const s = svcNow();
  svcRes && s ? drawPath(s, svcRes, s.last?.tcp, fly) : globe.setRoutes(null);
}
function drawPath(s, r, alt, fly) {
  const pts = [{ key: 'tw', name: '台灣', at: NODE_AT.tw }];
  for (const h of r.hops) {
    if (!h.place || h.cc === 'tw' || h.end) continue;
    const at = h.at ?? NODE_AT[h.cc]; if (!at) continue;
    const l = pts.at(-1); if (l.key === h.place) { if (h.ms != null) l.ms = Math.min(l.ms ?? Infinity, h.ms); } else pts.push({ key: h.place, name: h.place, at, ms: h.ms });
  }
  const d = r.place, at = d && (d.at ?? NODE_AT[d.cc]), end = r.hops.find(h => h.end)?.ms ?? alt ?? null;
  // 台灣境內的機房與起點相距太近，合併成一點
  if (d?.cc === 'tw' && pts.length === 1) pts[0] = { ...pts[0], name: d.name, ms: end };
  else if (at && d.name !== pts.at(-1).key) pts.push({ key: d.name, name: d.name, at, ms: end });
  else if (d) pts.at(-1).ms = end;
  pts.at(-1).icons = s.icon && (d || !typed(s.id)) ? [s.icon] : []; // 不知道目的地在哪時，不把圖示標在最後看到的城市
  if (r.entry && typed(s.id)) pts.at(-1).name += '（入口）';
  globe.setRoutes([follow(pts.map(({ name, at, ms: v, icons }) => ({ name: v == null ? name : `${name} ${ms(v)}`, at, icons })))], fly);
}
$('#svcpath').addEventListener('click', e => {
  const b = e.target.closest('button'); if (!b) return;
  if (b.dataset.svcgo) openService(b.dataset.svcgo); else if (b.dataset.act === 'again') { openService(svcSel, true); renderSvcPath(); } else if (b.dataset.act === 'detail') serviceDetail(svcSel);
});
$('#ipform').addEventListener('submit', e => { e.preventDefault(); const v = $('#ipq').value.trim(); if (!v) return $('#ipq').focus(); openService('ip:' + v, typed(svcSel) === v); $('#ipq').blur(); $('#svcpath').scrollTop = 0; });
$('#svclist').addEventListener('click', e => { const b = e.target.closest('[data-svc]'); if (b) openService(b.dataset.svc); });
// ---------- 即時連線 ----------
let liveSel = null, liveErr = null, liveHtml = '';
/** 延遲與台灣境內相近，又遠低於最近的國外節點，才視為在台灣 */
const nearHome = v => { const low = d => Math.min(...state.regions.filter(r => r.domestic === d).flatMap(r => r.targets.map(t => t.rtt ?? Infinity))); return v != null && v <= low(true) + 6 && v < low(false) * .6; };
const liveSpots = () => byPlace((apps?.programs ?? []).filter(p => !p.own), nearHome);
const liveBy = s => { const m = new Map(); for (const x of s.list) m.set(x.program, [...m.get(x.program) ?? [], x]); return [...m]; };
const liveRow = ({ item: i, guess }) => `<li>${i.icon ? logo({ icon: i.icon, name: i.org }) : ''}<span>${esc(i.org ?? (i.wait ? '查詢業者中' : '業者不明'))}${i.entry ? `<span class="entry" title="${ENTRY}">Anycast 入口</span>` : ''}<br>${i.trace ? `<button class="lnk" data-ip="${esc(i.ip)}" title="追蹤路徑">${esc(i.ip)}</button>` : `<span class="muted">${esc(i.ip)}</span>`}<span class="muted">:${i.port}${guess ? '　依延遲推估' : ''}</span></span><span class="muted num">${i.udp != null ? `UDP ${size(i.udp)}/秒` : i.open ? `${i.open} 條連線` : '連線中'}</span></li>`;
function renderLive() {
  if (side !== 'live') return;
  const box = $('#live'), { spots, lost } = liveSpots(); if (liveSel && !spots.some(s => s.key === liveSel)) liveSel = null;
  const away = spots.filter(s => !s.home), names = new Set([...spots.flatMap(s => s.list), ...lost].map(x => x.program));
  const body = (s, open) => liveBy(s).map(([n, xs]) => open ? `<p class="sub">${esc(n)}</p><ul class="lv">${xs.map(liveRow).join('')}</ul>` : '').join('');
  const html = (liveErr ? `<p class="err">${esc(liveErr)}</p>` : '') + (!apps ? '<p class="note">正在讀取連線…</p>' : `<h2>${names.size} 個程式，${away.length ? `連到國外 ${away.length} 個地點` : '都在台灣境內'}</h2>
    ${spots.map(s => `<button class="route" data-spot="${esc(s.key)}" aria-pressed="${liveSel === s.key}"><span class="row"><strong>${esc(s.name)}</strong><span class="muted">${s.list.length} 個位址</span></span><span class="site">${esc(liveBy(s).map(x => x[0]).join('、'))}</span></button>${liveSel === s.key ? `<div class="detail">${body(s, true)}</div>` : ''}`).join('')}
    ${lost.length ? `<details class="lost"${box.querySelector('.lost')?.open ? ' open' : ''}><summary>${lost.length} 個位址查不到所在地</summary>${body({ list: lost }, true)}</details>` : ''}`);
  if (html === liveHtml) return;
  const a = document.activeElement, key = box.contains(a) ? (a.dataset.spot ? `[data-spot="${CSS.escape(a.dataset.spot)}"]` : a.dataset.ip ? `[data-ip="${a.dataset.ip}"]` : null) : null, top = box.scrollTop;
  box.innerHTML = liveHtml = html; box.scrollTop = top; if (key) box.querySelector(key)?.focus({ preventScroll: true });
}
function drawLive(fly) {
  if (!globe || side !== 'live') return;
  const { spots } = liveSpots(), home = { name: '台灣', at: NODE_AT.tw }, icons = s => [...new Set(s.list.map(x => x.item.icon).filter(Boolean))].slice(0, 4);
  const own = spots.find(s => s.home), show = spots.filter(s => !s.home && (!liveSel || s.key === liveSel));
  globe.setRoutes([[{ ...home, icons: own && (!liveSel || liveSel === own.key) ? icons(own) : [] }], ...show.map(s => follow([home, { name: s.name, at: s.at, icons: icons(s) }]))], fly, [], true);
}
function pickSpot(key) { liveSel = liveSel === key ? null : key; renderLive(); drawLive(true); if (liveSel) $(`[data-spot="${CSS.escape(liveSel)}"]`)?.scrollIntoView({ block: 'nearest' }); }
$('#live').addEventListener('click', e => { const b = e.target.closest('button'); if (b?.dataset.ip) openService('ip:' + b.dataset.ip); else if (b?.dataset.spot) pickSpot(b.dataset.spot); });
// ---------- 全球斷網 ----------
let outSel = null;
/** 轉到最近一次中斷的那一面，否則可能在地球背面看不到 */
const seeOutages = () => { const o = outageMarks()[0]; globe?.goto(o ? [o.at[0], o.at[1] * .5, VIEWS.globe[2]] : VIEWS.globe); };
const outLevel = o => o.until ? 'none' : o.now < .5 ? 'critical' : 'warning';
const outText = o => `${o.until ? `${when(o.since)} 到 ${when(o.until)}，最低剩 ${Math.round(o.low * 100)}%` : `${when(o.since)} 開始，目前剩 ${Math.round(o.now * 100)}%，最低 ${Math.round(o.low * 100)}%`}<br>依${o.source === 'bgp' ? '全球可見的 BGP 路由' : '會回應 ping 的網段'}`;
const outageMarks = () => (state.outages?.list ?? []).filter(o => CENTER[o.cc.toLowerCase()]).map(o => ({ key: o.cc, name: countryName(o.cc), at: CENTER[o.cc.toLowerCase()], live: !o.until, tone: { none: '#7f9bad', critical: '#ff5558', warning: '#fbb315' }[outLevel(o)] }));
function renderOutages() {
  if (side !== 'outages') return;
  const box = $('#outages'), s = state.sources.outages, l = state.outages?.list, now = l?.filter(o => !o.until) ?? [], past = l?.filter(o => o.until) ?? [], top = box.scrollTop, focus = document.activeElement?.dataset?.out;
  const row = o => `<button class="route" data-out="${o.cc}" aria-pressed="${outSel === o.cc}"><span class="row"><strong class="wl">${icon(outLevel(o))}${esc(countryName(o.cc))}</strong><span class="muted">${o.until ? '已恢復' : o.now < .5 ? '大規模中斷' : '部分中斷'}</span></span><span class="site">${outText(o)}</span></button>`;
  box.innerHTML = (s?.error ? `<p class="err">無法更新：${esc(s.error)}</p>` : '') + (!l ? (s?.error ? '' : '<p class="note">正在讀取各國資料…</p>') : `<h2>${now.length ? `${now.length} 個國家的網路中斷中` : '目前沒有國家大規模斷網'}</h2><p class="note">${s?.ts ? `${when(s.ts)} 更新` : ''}</p>${now.map(row).join('')}${past.length ? `<p class="sub">最近 7 天內已恢復</p>${past.map(row).join('')}` : ''}`);
  box.scrollTop = top; if (focus) box.querySelector(`[data-out="${focus}"]`)?.focus({ preventScroll: true });
  globe?.setMarks(outageMarks());
}
function pickOutage(cc) { outSel = outSel === cc ? null : cc; renderOutages(); outSel ? globe?.frameOn([CENTER[cc.toLowerCase()].map(x => x - 9), CENTER[cc.toLowerCase()].map(x => x + 9)]) : seeOutages(); if (outSel) $(`[data-out="${cc}"]`)?.scrollIntoView({ block: 'nearest' }); }
$('#outages').addEventListener('click', e => { const b = e.target.closest('[data-out]'); if (b) pickOutage(b.dataset.out); });
// ---------- 衛星 ----------
const SKY = [121, 23.8]; // 台灣中央
let fleet = null, satTs = 0, satErr = null, satBusy = false, satTry = 0, satAll = false, satKinds = new Set(['starlink', 'oneweb', 'tw']), satTw = false, satSel = null, satUp = [], satHtml = '';
/** 有人要看時才向後端索取；後端一天最多抓一次。auto 為自動播放 */
let satTimer = null;
async function loadSats(auto, again) {
  if (satBusy && !again || (fleet && Date.now() - satTs < 864e5) || (auto && !again && Date.now() - satTry < 6e5)) return;
  clearTimeout(satTimer); satBusy = true; let more = false; satTry = Date.now(); renderSats();
  try {
    const r = await api('/api/sats' + (auto ? '?auto=1' : ''));
    satErr = r.error && (/HTTP 4/.test(r.error) ? `來源暫時拒絕下載（${r.error}），通常是同一個網路短時間內已下載過，約 2 小時後可再試` : r.error);
    if (r.data && r.ts !== satTs) { const was = fleet?.sats[satSel]?.name; fleet = new Fleet(Object.entries(r.data).flatMap(([k, v]) => parse(v, k)).map(s => s.kind === 'tw' && TW.has(s.name) ? { ...s, tw: TW.get(s.name), name: TW.get(s.name).name } : s)); satTs = r.ts; satSel = was ? fleet.sats.findIndex(s => s.name === was) : null; if (satSel < 0) satSel = null; }
    more = r.busy; if (more) satTimer = setTimeout(loadSats, fleet ? 20000 : 3000, auto, true);
    if (!r.data && !satErr && !more) satErr = auto ? '使用行動數據，暫不下載' : '目前無法下載';
  } catch (x) { satErr = x.message; }
  satBusy = more; satTick(true); drawSats();
}
const satKm = v => Math.round((Math.hypot(...v) - 1) * KM);
const satPath = i => { const s = fleet.sats[i], t = Date.now(), T = 1440 / s.n * 6e4; return s.kind === 'geo' ? null : Array.from({ length: 181 }, (_, k) => place(s, t + T * k / 180)); };
/** 550 公里高的衛星在仰角 25 度以上的範圍 */
const satRing = (() => { const r = 1 + 550 / KM, e = 25 * Math.PI / 180, a = Math.acos(Math.cos(e) / r) - e, la = SKY[1] * Math.PI / 180, lo = SKY[0] * Math.PI / 180; return Array.from({ length: 73 }, (_, k) => { const b = k * Math.PI / 36, y = Math.asin(Math.sin(la) * Math.cos(a) + Math.cos(la) * Math.sin(a) * Math.cos(b)), x = lo + Math.atan2(Math.sin(b) * Math.sin(a) * Math.cos(la), Math.cos(a) - Math.sin(la) * Math.sin(y)); return [Math.cos(y) * Math.cos(x), Math.cos(y) * Math.sin(x), Math.sin(y)].map(v => v * 1.0005); }); })();
let satOrbit = null;
function drawSats() {
  if (!globe) return;
  if (side !== 'sats' || !fleet) { if (globe.sats) globe.setSats(null); return; }
  const show = !!player, kinds = show ? new Set(Object.keys(KINDS)) : satTw ? ONLY_TW : satKinds, pick = show ? null : satSel;
  if (pick == null) satOrbit = null; else if (satOrbit?.i !== pick || Date.now() - satOrbit.at > 6e4) satOrbit = { i: pick, at: Date.now(), line: satPath(pick) };
  globe.setSats({ fleet, all: show || satAll || satTw, names: !show && satTw, kinds, near: satUp, pick, home: SKY, orbit: satOrbit?.line, ring: satRing, linked: pick != null && satUp.some(x => x.i === pick) });
}
const ONLY_TW = new Set(['tw']);
const seeSats = () => globe?.goto(satTw ? [121, 18, .42] : satAll ? [121, 14, .4] : satKinds.has('starlink') || satKinds.has('oneweb') ? [121, 21, 1.35] : [121, 8, .33]);
function satTick(force) {
  if (side !== 'sats' || !fleet || (document.hidden && !force)) { if (force) renderSats(); return; }
  fleet.tick(Date.now()); satUp = fleet.above(SKY, player ? new Set(Object.keys(KINDS)) : satTw ? ONLY_TW : satKinds); renderSats(); drawSats(); if (globe) globe.repaint = true;
}
function satDetail(i) {
  const s = fleet.sats[i], v = fleet.at(i), l = look(SKY, v), T = 1440 / s.n, up = l.up >= 25, left = up && s.kind !== 'geo' ? leaves(s, SKY, Date.now()) : null, a = 331.25 * T ** (2 / 3); // 半長軸（公里）
  const rows = [...(s.tw ? [['研製', esc(s.tw.by)], ['用途', esc(s.tw.use)]] : []), ['離地高度', `${satKm(v).toLocaleString()} 公里`], ['速度', `每秒 ${(2 * Math.PI * a / T / 60).toFixed(1)} 公里`], ['繞地球一圈', T > 1000 ? `${(T / 60).toFixed(1)} 小時` : `${T.toFixed(0)} 分鐘`], ['從台灣看', l.up > 0 ? `${compass(l.dir)}方，仰角 ${l.up.toFixed(0)}°` : '在地平線下'], ...(up ? [['距離台灣', `${Math.round(l.km).toLocaleString()} 公里`], ['經它來回至少', `約 ${ms(l.km * 4 / 299.792)}`], ['離開上空', s.kind === 'geo' ? (l.up >= 25 && Math.abs(s.i) < 1 ? '固定不動' : '緩慢擺動') : left ? `約 ${left < 1 ? '不到 1' : Math.round(left)} 分鐘後` : '30 分鐘後以上']] : [])];
  return `<div class="detail"><dl>${rows.map(([k, x]) => `<dt>${k}</dt><dd>${x}</dd>`).join('')}</dl></div>`;
}
function renderSats() {
  if (side !== 'sats') return;
  const box = $('#sats'), n = k => fleet.sats.filter(s => s.kind === k).length;
  let html = satErr ? `<p class="err">無法更新：${esc(satErr)}</p>` : '';
  if (!fleet) html += satBusy ? '<p class="note">正在下載軌道資料，約 2 MB。來源忙碌時可能要一兩分鐘，可以先看其他分頁。</p>' : `<div class="seg"><button data-sat="load">重新下載</button></div>`;
  else {
    const num = k => satUp.filter(x => fleet.sats[x.i].kind === k).length, row = i => { const s = fleet.sats[i], x = satUp.find(q => q.i === i); return `<button class="route" data-sati="${i}" aria-pressed="${satSel === i}"><span class="row"><strong class="wl"><i class="sat k${Object.keys(KINDS).indexOf(s.kind) + 1}"></i>${esc(s.name)}</strong><span class="muted">${x ? `${compass(x.dir)}　${x.up.toFixed(0)}°` : '不在上空'}</span></span></button>${satSel === i ? satDetail(i) : ''}`; };
    const pickMode = `<div class="seg" role="group" aria-label="顯示範圍"><button data-sat="near" aria-pressed="${!satAll && !satTw}">台灣上空</button><button data-sat="all" aria-pressed="${satAll}">全部衛星</button><button data-sat="tw" aria-pressed="${satTw}">台灣衛星</button></div>`;
    if (satTw) {
      const up = new Map(satUp.map(x => [x.i, x.up])), own = fleet.sats.flatMap((s, i) => s.kind === 'tw' ? [i] : []), sort = l => l.sort((a, b) => (up.get(b) ?? -1) - (up.get(a) ?? -1) || a - b), A = sort(own.filter(i => fleet.sats[i].tw?.own)), B = sort(own.filter(i => !fleet.sats[i].tw?.own));
      html += `<h2>台灣的衛星${own.length ? ` ${own.length} 顆` : ''}</h2>${pickMode}` + (own.length ? `<p class="note">${satUp.length ? `現在有 ${satUp.length} 顆在台灣上空。` : '現在沒有一顆在台灣上空。'}點選可看軌道、研製單位與用途。</p><p class="sub">台灣研製 ${A.length} 顆</p>${A.map(row).join('')}<p class="sub">與國外合作 ${B.length} 顆</p>${B.map(row).join('')}` : `<p class="note">${satBusy ? '正在下載台灣衛星的軌道資料。' : '目前的軌道資料還沒有台灣衛星，下次更新後就會出現。'}</p>`);
    } else {
    const list = satUp.slice(0, 60).map(x => x.i), head = satSel != null && !list.includes(satSel) ? [satSel] : [];
    html += `<h2>台灣上空 ${satUp.length} 顆</h2>${pickMode}
      <div class="seg" role="group" aria-label="衛星種類">${Object.entries(KINDS).map(([k, t]) => `<button data-kind="${k}" aria-pressed="${satKinds.has(k)}">${t}${satKinds.has(k) ? ` ${satAll ? n(k).toLocaleString() : num(k)}` : ''}</button>`).join('')}</div>
      <p class="note">仰角由高到低，軌道資料 ${when(satTs)} 更新。點選可看軌道。</p>${[...head, ...list].map(row).join('')}${satUp.length > 60 ? `<p class="note">另有 ${satUp.length - 60} 顆較低的未列出</p>` : ''}`;
    }
  }
  if (html === satHtml) return;
  const a = document.activeElement, key = box.contains(a) ? (a.dataset.sati ? `[data-sati="${a.dataset.sati}"]` : a.dataset.kind ? `[data-kind="${a.dataset.kind}"]` : a.dataset.sat ? `[data-sat="${a.dataset.sat}"]` : null) : null, top = box.scrollTop;
  box.innerHTML = satHtml = html; box.scrollTop = top; if (key) box.querySelector(key)?.focus({ preventScroll: true });
}
function pickSat(i) { satSel = satSel === i ? null : i; satTick(true); if (satSel != null) $(`[data-sati="${satSel}"]`)?.scrollIntoView({ block: 'nearest' }); }
$('#sats').addEventListener('click', e => {
  const b = e.target.closest('button'); if (!b) return; const d = b.dataset;
  if (d.sati) return pickSat(+d.sati);
  if (d.sat === 'load') return void loadSats();
  if (d.sat) { satAll = d.sat === 'all'; satTw = d.sat === 'tw'; satSel = null; $('#sats').scrollTop = 0; }
  if (d.kind) { satKinds.has(d.kind) ? satKinds.delete(d.kind) : satKinds.add(d.kind); if (!satKinds.size) satKinds.add(d.kind); }
  satTick(true); seeSats();
});
setInterval(satTick, 2000);
// ---------- 雲端機房 ----------
let hostSel = null, hostBy = null;
const hostWord = l => l.some(e => e.lv === 'critical') ? '服務中斷' : '部分受影響';
const hostList = () => hostBy === 'cf' ? [] : cities(state.hosting, hostBy), hostCity = k => cities(state.hosting, hostBy === 'cf' ? null : hostBy).find(c => c.name === k);
const coloState = id => { const c = state.hosting?.cf; return !c ? null : c.down.includes(id) ? 'down' : c.part.includes(id) ? 'part' : c.fix.includes(id) ? 'fix' : 'ok'; };
const coloWord = id => ({ down: '中斷', part: '流量改由附近據點服務', fix: '維護中', ok: '正常' })[coloState(id)] ?? '沒有資料';
const hostMs = id => state.regions.flatMap(r => r.targets).find(t => t.host === `ec2.${id}.amazonaws.com`)?.rtt;
/** 目前連到指定機房的服務；at 為 cf 或 g:、a: 開頭的地區代號 */
const viaOf = at => state.services.filter(s => state.hosting?.via?.[s.id] === at);
const viaText = (at, lead) => { const l = viaOf(at); return l.length ? `<p class="note">${lead}：${l.map(s => esc(s.name)).join('、')}</p>` : ''; };
const HT = { critical: '#ff5558', warning: '#fbb315', good: '#4cc9ff' };
function hostMarks() {
  if (!state.hosting) return [];
  const dots = hostBy && hostBy !== 'cf' ? [] : [...COLO.values()].map(d => ({ key: d.id, at: d.at, dot: hostBy === 'cf' ? 2.6 : 1.4, tone: { down: '#ff5558', part: '#fbb315', fix: '#fbb315' }[hostBy === 'cf' ? coloState(d.id) : coloState(d.id) === 'down' ? 'down' : ''] ?? (hostBy === 'cf' ? '#4cc9ff' : '#6f8fa3'), ...(hostBy === 'cf' ? { name: d.name, near: ['tw', 'hk'].includes(d.cc) ? .8 : 2.2 } : {}) }));
  return [...dots, ...hostList().slice().reverse().map(c => ({ key: c.name, at: c.at, name: c.name, near: c.level !== 'good' || c.name === hostSel ? 0 : c.cc === 'tw' ? .3 : .8, tone: HT[c.level], live: c.level !== 'good', ...(c.level === 'good' && c.name !== hostSel ? { dot: 3.6 } : {}) }))];
}
const seeHosting = () => globe?.goto([113, 20, .62]);
function hostDetail(c) {
  const ev = (e, u) => `<p><strong>${esc(e.title)}</strong></p><p class="note">${e.at ? `${when(e.at)} 開始` : ''}${e.end ? `，${when(e.end)} 恢復` : ''}${e.n ? `${e.at ? '，' : ''}影響 ${e.n} 項服務` : ''}</p>${e.text ? `<details class="note"><summary>最新官方說明（英文）</summary>${esc(e.text)}</details>` : ''}`;
  return `<div class="detail">${c.parts.map(x => { const t = hostMs(x.id); return `<div class="cp"><span class="row"><span class="wl">${logo({ ...CLOUDS[x.p] })}<span>${CLOUDS[x.p].name}</span></span><span class="st">${icon(x.open.length ? (x.open.some(e => e.lv === 'critical') ? 'critical' : 'warning') : 'good')}${x.open.length ? hostWord(x.open) : '沒有通報'}</span></span><span class="muted">${esc(x.id)}${t != null ? `，延遲 ${ms(t)}` : ''}</span>${[...x.open, ...x.past].map(e => ev(e)).join('')}${viaText(`${{ aws: 'a', gcp: 'g' }[x.p]}:${x.id}`, x.open.length ? '你目前連到這裡，可能受影響的服務' : '你目前連到這裡的服務')}${x.open.length || x.past.length ? `<p><a href="${CLOUDS[x.p].url}" target="_blank" rel="noopener">查看官方狀態頁</a></p>` : ''}</div>`; }).join('')}</div>`;
}
function renderHosting() {
  if (side !== 'hosting') return;
  const box = $('#hosting'), s = state.sources.hosting, d = state.hosting, top = box.scrollTop, a = document.activeElement, focus = box.contains(a) ? (a.dataset.host ? `[data-host="${a.dataset.host}"]` : a.dataset.by != null ? `[data-by="${a.dataset.by}"]` : null) : null;
  let html = srcErr('hosting');
  if (!d) html += s.error ? '' : '<p class="note">正在讀取各家機房狀態…</p>';
  else {
    const all = hostList(), bad = all.filter(c => c.level !== 'good'), rest = all.filter(c => c.level === 'good'), wide = loose(d, hostBy === 'cf' ? 'none' : hostBy).filter(e => !e.end), cf = d.cf, off = cf ? [...cf.down, ...cf.part, ...cf.fix] : [];
    const row = c => `<button class="route" data-host="${esc(c.name)}" aria-pressed="${hostSel === c.name}"><span class="row"><strong class="wl">${c.level === 'good' ? '' : icon(c.level)}${esc(c.name)}</strong><span class="muted">${c.level === 'good' ? (c.past ? '7 天內曾異常' : countryName(c.cc)) : hostWord(c.parts.flatMap(x => x.open))}</span></span><span class="site">${c.level === 'good' ? [...new Set(c.parts.map(x => CLOUDS[x.p].name))].join('、') : c.parts.filter(x => x.open.length).map(x => `${CLOUDS[x.p].name}${x.open[0].at ? `，${when(Math.min(...x.open.map(e => e.at)))} 起` : ''}`).join('<br>')}</span></button>${hostSel === c.name ? hostDetail(c) : ''}`;
    const colo = c => `<button class="route" data-host="${c.id}" aria-pressed="${hostSel === c.id}"><span class="row"><strong class="wl">${coloState(c.id) === 'ok' ? '' : icon(coloState(c.id) === 'down' ? 'critical' : 'warning')}${esc(c.name)}</strong><span class="muted">${countryName(c.cc)}</span></span><span class="site">${coloWord(c.id)}</span></button>`;
    const near = hostBy === 'cf' ? [...COLO.values()].map(c => ({ ...c, km: WX.km(SKY, c.at) })).sort((x, y) => x.km - y.km) : [];
    html += `<h2>${hostBy === 'cf' ? (!cf ? '沒有 Cloudflare 的資料' : cf.down.length ? `${cf.down.length} 個據點中斷` : `${COLO.size} 個據點，${off.length} 個調整中`) : bad.length ? `${bad.length} 個地區有官方通報的問題` : '各地機房都沒有通報問題'}</h2>
      <div class="seg" role="group" aria-label="雲端業者"><button data-by="" aria-pressed="${!hostBy}">全部</button>${Object.entries(CLOUDS).map(([k, c]) => `<button data-by="${k}" aria-pressed="${hostBy === k}">${c.name}</button>`).join('')}</div>${Object.keys(d.err).filter(k => !hostBy || hostBy === k).map(k => `<p class="err">${CLOUDS[k].name} 無法更新：${esc(d.err[k])}</p>`).join('')}
      <p class="note">${s.ts ? `${when(s.ts)} 更新。` : ''}${hostBy === 'cf' ? `據點調整或維護時，流量會自動改由附近據點服務。</p>${viaText('cf', 'Cloudflare 異常時可能受影響，因為目前入口就在它的網路')}<p class="note">` : `共 ${all.length} 個城市，由近到遠。點選可看各家狀態。`}</p>`;
    if (hostBy === 'cf') { const hit = near.filter(c => coloState(c.id) !== 'ok'), ok = near.filter(c => coloState(c.id) === 'ok'); html += cf ? `${hit.length ? `<p class="sub">調整或維護中</p>${hit.map(colo).join('')}` : ''}<p class="sub">離台灣最近的正常據點</p>${ok.slice(0, 20).map(colo).join('')}` : ''; }
    else html += `${bad.map(row).join('')}${wide.length ? `<p class="sub">沒有指明地區的通報</p>${wide.map(e => `<div class="wx"><span class="row"><strong class="wl">${icon(e.lv)}${CLOUDS[e.p].name}</strong><span class="muted">${e.at ? `${when(e.at)} 起` : ''}</span></span><span class="site">${esc(e.title)}</span></div>`).join('')}` : ''}${bad.length || wide.length ? '<p class="sub">沒有通報問題</p>' : ''}${rest.map(row).join('')}${!hostBy && cf ? `<p class="note">另有 ${COLO.size} 個 Cloudflare 據點，以灰色小點標示。</p>` : ''}`;
  }
  if (box.dataset.html !== html) { box.innerHTML = html; box.dataset.html = html; box.scrollTop = top; if (focus) box.querySelector(focus)?.focus({ preventScroll: true }); }
  globe?.setMarks(hostMarks());
}
function pickHost(k, scroll) {
  if (COLO.has(k) && hostBy !== 'cf') return; hostSel = hostSel === k ? null : k; renderHosting();
  const at = hostSel && (hostCity(k)?.at ?? COLO.get(k)?.at); if (at) globe?.goto([at[0], at[1], Math.max(1.3, Math.min(3, globe.z))]); else seeHosting();
  if (scroll && hostSel) $(`[data-host="${CSS.escape(k)}"]`)?.scrollIntoView({ block: 'nearest' });
}
$('#hosting').addEventListener('click', e => { const b = e.target.closest('button'); if (!b) return; if (b.dataset.host) return pickHost(b.dataset.host); hostBy = b.dataset.by || null; hostSel = null; $('#hosting').scrollTop = 0; renderHosting(); seeHosting(); });
// ---------- 太空天氣 ----------
let aur = null, aurAt = 0, aurErr = null;
/** 極光每 15 分鐘更新一次，只在有人看時抓 */
async function loadAurora() {
  if (Date.now() - aurAt < 9e5) return; aurAt = Date.now();
  try { const r = await api('/api/aurora' + (player ? '?auto=1' : '')); aurErr = r.error; if (r.data) aur = { at: r.data.at, cells: WX.aurora(r.data.grid) }; else if (!r.error) aurErr = '目前無法下載'; } catch (x) { aurErr = x.message; }
  if (aurErr) aurAt = Date.now() - 84e4; // 失敗時一分鐘後再試
  renderSpace(); drawSpace();
}
const seeSpace = () => globe?.goto([121, 58, .62]);
function drawSpace() { if (!globe) return; if (side !== 'space') { if (globe.sky) globe.setSky(null); return; } globe.setSky({ sun: WX.sunAt(Date.now()), cells: aur?.cells ?? [] }); }
setInterval(() => { if (side === 'space' && !document.hidden) { loadAurora(); drawSpace(); } }, 60000);
const kpTone = v => WX.grade(v >= 9 ? 5 : v >= 5 ? Math.floor(v) - 4 : 0);
const kpHour = t => new Date(t).toLocaleString('zh-TW', { month: 'numeric', day: 'numeric', hour: '2-digit', hour12: false }) + '時';
function kpChart(kp) {
  const W0 = 340, H = 118, x0 = 18, base = 98, w = (W0 - x0) / kp.length, y = v => base - v * 10, days = [];
  kp.forEach(([t], i) => { const d = new Date(t).getDate(); if (i && new Date(kp[i - 1][0]).getDate() !== d) days.push([x0 + i * w, d]); });
  const cut = kp.findIndex(k => !k[2]), cx = x0 + cut * w;
  return `<svg class="kp" viewBox="0 0 ${W0} ${H}" role="img" aria-label="地磁指數 Kp，過去三天最高 ${Math.max(...kp.filter(k => k[2]).map(k => k[1])).toFixed(1)}，預報最高 ${Math.max(0, ...kp.filter(k => !k[2]).map(k => k[1])).toFixed(1)}">
    ${[0, 5, 9].map(v => `<line x1="${x0}" x2="${W0}" y1="${y(v)}" y2="${y(v)}" class="${v === 5 ? 'lim' : ''}"/><text x="${x0 - 5}" y="${y(v) + 4}" text-anchor="end">${v}</text>`).join('')}
    ${kp.map(([t, v, seen], i) => `<g><title>${kpHour(t)}　Kp ${v.toFixed(1)}${seen ? '' : '（預報）'}</title><rect x="${x0 + i * w}" y="${y(9)}" width="${w}" height="90" fill="transparent"/><rect class="b ${kpTone(v)}${seen ? '' : ' f'}" x="${x0 + i * w + 1}" y="${y(Math.max(v, .15))}" width="${w - 2}" height="${Math.max(v, .15) * 10}" rx="1.5"/></g>`).join('')}
    ${cut > 0 ? `<line class="now" x1="${cx}" x2="${cx}" y1="4" y2="${base}"/><text x="${cx + 4}" y="13">預報</text>` : ''}${days.filter(([x]) => x < W0 - 28).map(([x, d]) => `<text x="${x}" y="112">${d} 日</text>`).join('')}</svg>`;
}
function renderSpace() {
  if (side !== 'space') return;
  const s = state.sources.space, d = state.space, box = $('#space'), top = box.scrollTop;
  let html = srcErr('space');
  if (!d) html += s.error ? '' : '<p class="note">正在讀取太空天氣…</p>';
  else {
    const now = [['g', '地磁風暴'], ['r', '短波通訊中斷'], ['s', '太陽輻射風暴']], worst = Math.max(...now.map(([k]) => d[k] ?? 0)), ahead = WX.peak(d.kp);
    const day = x => new Date(x.date + 'T00:00').toLocaleDateString('zh-TW', { month: 'numeric', day: 'numeric' });
    html += `<h2>${worst ? (d.g ? `${WX.G[d.g]}發生中` : d.r ? '太陽閃焰正在影響短波通訊' : '太陽輻射風暴發生中') : '太空天氣平靜'}</h2><p class="note">${ahead ? `三天內預報最高為${WX.G[ahead]}。` : '三天內沒有地磁風暴預報。'}${s.ts ? `${when(s.ts)} 更新` : ''}</p>
      ${now.map(([k, t]) => `<div class="wx"><span class="row"><strong class="wl">${icon(d[k] == null ? 'learning' : WX.grade(d[k]))}${t}</strong><span class="muted">${d[k] == null ? '沒有資料' : d[k] ? `${k.toUpperCase()}${d[k]}，共 5 級` : '無'}</span></span><span class="site">${WX.EFFECT[k][d[k] ?? 0]}</span></div>`).join('')}
      <p class="sub">地磁指數 Kp，達到 5 為地磁風暴</p>${kpChart(d.kp)}
      <table class="wxt"><thead><tr><th title="每天從台灣時間早上 8 點算起">三天預報</th><th class="num">地磁風暴</th><th class="num">短波中斷</th><th class="num">輻射風暴</th></tr></thead><tbody>${d.days.map(x => `<tr><td>${day(x)}</td><td class="num">${x.g ? `G${x.g}` : '無'}</td><td class="num">${x.r == null ? '–' : `${x.r}%`}</td><td class="num">${x.s == null ? '–' : `${x.s}%`}</td></tr>`).join('')}</tbody></table>
      ${d.flare.max ? `<p class="note">最近一次閃焰為 ${esc(d.flare.max)}，${when(d.flare.at)}。M 級以上才會影響短波。</p>` : ''}${aurErr ? `<p class="err">極光無法更新：${esc(aurErr)}</p>` : aur?.at ? `<p class="note">極光為 ${when(aur.at)} 的預測。</p>` : ''}`;
  }
  if (box.dataset.html !== html) { box.innerHTML = html; box.dataset.html = html; box.scrollTop = top; }
}
// ---------- 颱風 ----------
let stormSel = null, stormTrack = {}, stormErr = null, stormReq = 0;
const stormNear = new Map();
const stormList = () => state.storms?.list ?? [];
const dayText = t => new Date(t).toLocaleDateString('zh-TW', { month: 'numeric', day: 'numeric' });
const stormSpan = s => `${dayText(s.from)} 到 ${s.on ? '現在' : dayText(s.to)}，最大風速每小時 ${s.wind ?? '–'} 公里`;
const trackOf = id => state.storms?.tracks?.[id] ?? stormTrack[id];
function nearOf(id) {
  const t = trackOf(id), s = stormList().find(x => x.id === id); if (!t || !map || !s) return null;
  const key = `${id}|${t.to}|${s.on}`; if (!stormNear.has(key)) { const pts = WX.ahead(t.points, s.on); stormNear.set(key, { ...WX.around(pts, map.cables.filter(c => !c.planned), map.landings.filter(l => l.name.endsWith(', Taiwan'))), tw: WX.closest(pts, SKY) }); }
  return stormNear.get(key);
}
function stormDetail(s) {
  const t = trackOf(s.id), n = nearOf(s.id);
  if (!t) return `<div class="detail">${stormErr ? `<p class="err">${esc(stormErr)}</p>` : '<p class="note">正在讀取路徑…</p>'}</div>`;
  const seen = t.points.filter(p => !p[4]).at(-1), rows = [];
  if (s.on && seen) rows.push(['目前強度', WX.POWER[seen[3]]?.[0] ?? '–'], ['觀測時間', when(seen[0])]);
  if (n) rows.push([s.on ? '預測最接近台灣' : '最接近台灣', `${Math.round(n.tw.km / 10) * 10} 公里，${dayText(n.tw.t)} ${new Date(n.tw.t).getHours()} 時`]);
  const own = n?.cables.filter(c => c.tw) ?? [], rest = (n?.cables.length ?? 0) - own.length;
  return `<div class="detail"><dl>${rows.map(([k, v]) => `<dt>${k}</dt><dd>${v}</dd>`).join('')}</dl>${n ? `<p class="sub">${s.on ? '預測路徑' : '路徑'} ${WX.NEAR} 公里內</p>
    <p>${own.length ? `連到台灣的海纜 ${own.length} 條：${own.map(c => esc(c.name)).join('、')}` : '沒有連到台灣的海纜'}${rest ? `。其他海纜 ${rest} 條` : ''}</p>
    <p>${n.landings.length ? `台灣的登陸站 ${n.landings.length} 處：${n.landings.map(l => WX.STATION[l.name.split(',')[0]] ?? esc(l.name.split(',')[0])).join('、')}` : '沒有台灣的登陸站'}</p>` : ''}</div>`;
}
function renderStorms() {
  if (side !== 'storms') return;
  const box = $('#storms'), s = state.sources.storms, l = stormList(), now = l.filter(x => x.on), past = l.filter(x => !x.on), top = box.scrollTop, focus = document.activeElement?.dataset?.storm;
  const row = x => `<button class="route" data-storm="${x.id}" aria-pressed="${stormSel === x.id}"><span class="row"><strong class="wl">${esc(WX.stormName(x.name))}</strong><span class="muted">${x.on ? '活動中' : new Date(x.from).getFullYear()}</span></span><span class="site">${stormSpan(x)}</span></button>${stormSel === x.id ? stormDetail(x) : ''}`;
  const html = srcErr('storms') + (!state.storms ? (s.error ? '' : '<p class="note">正在讀取颱風資料…</p>') : `<h2>${now.length ? `西北太平洋有 ${now.length} 個颱風或熱帶低壓` : '西北太平洋目前沒有颱風'}</h2><p class="note">${s.ts ? `${when(s.ts)} 更新。` : ''}颱風警報與防災請以<a href="https://www.cwa.gov.tw/V8/C/P/Typhoon/TY_NEWS.html" target="_blank" rel="noopener">中央氣象署</a>為準。</p>${now.map(row).join('')}${past.length ? `<p class="sub">最近一年 ${past.length} 個，點選可看路徑與經過的海纜</p>${past.map(row).join('')}` : ''}`);
  if (box.dataset.html === html) return;
  box.innerHTML = html; box.dataset.html = html; box.scrollTop = top; if (focus) box.querySelector(`[data-storm="${focus}"]`)?.focus({ preventScroll: true });
}
function drawStorms() {
  if (!globe) return;
  if (side !== 'storms') { if (globe.storms) globe.setStorms(null); return; }
  const ids = player ? stormList().filter(s => s.on).map(s => s.id) : stormSel ? [stormSel] : [];
  const list = ids.map(id => { const s = stormList().find(x => x.id === id), t = trackOf(id), n = nearOf(id); if (!s || !t) return null;
    const at = s.on ? WX.stormAt(t.points, Math.min(Date.now(), t.points.at(-1)[0])) : t.points.filter(p => !p[4]).at(-1) ?? t.points[0];
    return { id, name: WX.stormName(s.name), points: t.points.filter(p => s.on || !p[4]).map(p => [p[1], p[2], WX.POWER[p[3]]?.[1] ?? '#9fb6c6', p[4]]), cone: s.on ? t.cone : [], winds: t.winds.filter(w => w[0] !== 90).map(w => w[1]), at: [at[1], at[2]], cables: (n?.cables ?? []).map(c => ({ own: !!c.tw, lines: c.lines })), stations: (n?.landings ?? []).map(l => [l.at, WX.STATION[l.name.split(',')[0]] ?? l.name.split(',')[0]]) }; }).filter(Boolean);
  globe.setStorms(list);
}
function seeStorm() { const t = stormSel && trackOf(stormSel); if (!globe) return; t ? globe.frameOn(t.points.map(p => [p[1], p[2]])) : globe.goto([135, 20, .8]); }
async function pickStorm(id, keep) {
  stormSel = !keep && stormSel === id ? null : id; stormErr = null; const n = ++stormReq;
  renderStorms(); drawStorms(); seeStorm(); if (!stormSel) return;
  const show = () => { const b = $(`[data-storm="${id}"]`), box = $('#storms'); if (b) box.scrollTop += b.getBoundingClientRect().top - box.getBoundingClientRect().top - 4; };
  if (!keep) show(); if (trackOf(id)) return;
  try { const t = await api(`/api/storm?id=${id}`); stormTrack[id] = t; } catch (x) { if (n === stormReq) stormErr = x.message; }
  if (n === stormReq) { renderStorms(); if (side === 'storms') { show(); drawStorms(); seeStorm(); } }
}
$('#storms').addEventListener('click', e => { const b = e.target.closest('[data-storm]'); if (b) pickStorm(+b.dataset.storm); });
// ---------- 對外 DNS ----------
const dnsState = id => state.dns.find(d => d.id === id);
function renderDnsMap() {
  const box = $('#dnsmap'), list = state.dnsPaths ?? [], done = list.filter(d => d.at), focus = document.activeElement?.dataset?.dnsp, top = box.scrollTop;
  const home = done.filter(d => d.cables.via === 'tw').length, away = done.filter(d => d.cables.via && d.cables.via !== 'tw').length;
  box.innerHTML = `<h2>${!done.length ? '對外 DNS：首次追蹤中' : `${home} 台在台灣境內，${away} 台要出國${done.length > home + away ? `，${done.length - home - away} 台無法確認` : ''}`}</h2><p class="note">${done.length < list.length && done.length ? `已完成 ${done.length}／${list.length}。` : ''}同一個 DNS 位址在世界各地都有機房，這裡顯示你實際連到的那一個，由業者自己回報。點選可查看每個節點。</p>${done.map(d => {
    const s = dnsState(d.id), open = pickedDns === d.id;
    return `<button class="route" data-dnsp="${d.id}" aria-pressed="${open}"><span class="row"><strong class="wl">${logo(d)}${esc(d.name)}</strong><span class="muted">${d.pending ? '疑似換機房，複查中' : s?.ms != null ? ms(s.ms) : ''}</span></span>
      <span class="site">${s && s.state !== 'ok' && s.state !== 'learning' ? badge(s.state) + ' ' : ''}${d.place?.name ? `${esc(d.place.name)}機房` : '業者沒有提供機房位置'}</span>
      <span class="segs" style="display:block">${segHtml(d.segments)}</span></button>${open ? `<div class="detail">${dnsErr ? `<p class="err">${esc(dnsErr)}</p>` : !dnsRes ? '<p class="note">正在追蹤每個節點，約需 5 到 15 秒，沒有回應時會再久一些。</p>' : hopsHtml(d, dnsRes, s?.ms, s?.ms != null)}${cableHtml(d.cables, true)}${dnsRes || dnsErr ? '<div class="seg acts"><button data-dnsagain>重新追蹤</button></div>' : ''}</div>` : ''}`;
  }).join('')}`;
  box.scrollTop = top; if (focus) box.querySelector(`[data-dnsp="${focus}"]`)?.focus({ preventScroll: true });
}
function drawDns(fly) {
  const one = pickedDns && dnsRes && state.dnsPaths.find(d => d.id === pickedDns); if (one) return drawPath(one, dnsRes, dnsState(one.id)?.ms, fly);
  const list = (state.dnsPaths ?? []).filter(d => d.at && (!pickedDns || d.id === pickedDns));
  const routes = list.map(d => {
    const pts = [{ name: '台灣', at: NODE_AT.tw }];
    for (const p of d.segments.flatMap(s => s.places)) if (p.at && p.cc !== 'tw' && p.name !== pts.at(-1).name) pts.push({ name: p.name, at: p.at });
    if (d.place?.at && d.place.cc !== 'tw' && d.place.name !== pts.at(-1).name) pts.push({ name: d.place.name, at: d.place.at });
    pts[pts.length - 1] = { ...pts.at(-1), icons: d.icon ? [d.icon] : [] };
    return follow(pts);
  });
  globe.setRoutes(routes, fly);
}
$('#dnsmap').addEventListener('click', e => {
  if (e.target.closest('[data-dnsagain]')) return openDns(pickedDns, true);
  const b = e.target.closest('[data-dnsp]'); if (b) openDns(pickedDns === b.dataset.dnsp ? null : b.dataset.dnsp);
});
function openDns(id, fresh) {
  const n = ++dnsReq; pickedDns = id; dnsRes = dnsErr = null;
  renderDnsMap(); setSide('dnsmap'); if (page() !== 'overview') location.hash = 'overview';
  if (!id) return;
  // 換頁後才有版面可以計算位置
  setTimeout(() => { const el = $(`[data-dnsp="${id}"]`); if (el) $('#dnsmap').scrollTop += el.getBoundingClientRect().top - $('#dnsmap').getBoundingClientRect().top; }, 80);
  api(`/api/svcpath?id=dns:${encodeURIComponent(id)}${fresh ? '&fresh=1' : ''}`, { method: 'POST' }).then(r => { if (n !== dnsReq) return; if (r.error) dnsErr = r.error; else dnsRes = r; }, e => { if (n === dnsReq) dnsErr = e.message; })
    .then(() => { if (n === dnsReq) { renderDnsMap(); if (side === 'dnsmap') drawRoute(true); } });
}
$('#dnslist').addEventListener('click', e => { const b = e.target.closest('[data-dnsgo]'); if (b) openDns(b.dataset.dnsgo); });
$('#tabs').addEventListener('click', e => { if (e.target.dataset.p) setSide(e.target.dataset.p); });
const bare = p => ['dnsmap', 'svcpath', 'live', 'outages', 'sats', 'space', 'storms', 'hosting'].includes(p);
function setSide(p) {
  const from = side; press($('#tabs'), $(`#tabs [data-p=${p}]`)); side = p;
  $('#map canvas').setAttribute('aria-label', p === 'outages' ? '各國網路中斷地球儀，清單見右側' : p === 'sats' ? '衛星位置地球儀，清單見右側' : p === 'space' ? '極光與日夜範圍地球儀，說明見右側' : p === 'storms' ? '颱風路徑地球儀，清單見右側' : p === 'hosting' ? '雲端機房地球儀，清單見右側' : bare(p) ? '網路路徑地球儀，清單見右側' : '連接台灣的海底電纜地球儀，清單見右側');
  for (const x of document.querySelectorAll('.mapsec [data-m]')) x.hidden = !x.dataset.m.split(' ').includes(p);
  for (const id of ['faults', 'specs', 'routes', 'dnsmap', 'svcpath', 'live', 'outages', 'sats', 'space', 'storms', 'hosting']) $('#' + id).hidden = id !== p;
  if (p === 'svcpath') renderSvcPath();
  if (p === 'live') { liveSel = null; renderLive(); loadApps(); }
  if (p === 'outages') { outSel = null; renderOutages(); }
  if (p === 'sats') { satSel = null; satHtml = ''; loadSats(!!player); satTick(true); }
  if (p === 'space') { renderSpace(); loadAurora(); }
  if (p === 'hosting') { hostSel = null; renderHosting(); }
  if (p === 'storms') { renderStorms(); pickStorm(stormSel ?? stormList().find(s => s.on)?.id ?? null, true); }
  $('#cmplegend').hidden = !(cmp?.data?.full && p === 'routes'); $('#maplegend').hidden = !!cmp && p === 'routes';
  applyNation(false);
  drawRoute(bare(p) || (p === 'routes' && !!picked)); if (p === 'outages') seeOutages(); if (p === 'sats') seeSats(); if (p === 'space') seeSpace(); if (p === 'storms') seeStorm(); if (p === 'hosting') seeHosting();
  if (bare(p)) $('#views').querySelectorAll('button').forEach(x => x.setAttribute('aria-pressed', false));
  else if (!(p === 'routes' && picked) && (bare(from) || (abroadNow() && (p === 'routes') !== (from === 'routes')))) { if (globe) flyNation(abroadNow() && p !== 'routes'); }
}

function renderDns() {
  const G = [['system', '本機設定'], ['tw', '台灣解析器'], ['global', '國際解析器'], ['auth', '根與頂級網域']];
  const focus = document.activeElement?.dataset?.dnsgo, can = new Set((state.dnsPaths ?? []).filter(d => d.at).map(d => d.id));
  $('#dnslist').innerHTML = `<p class="note">點選名稱可在地球上查看路徑與節點。</p><table><thead><tr><th>伺服器</th><th>狀態</th><th class="num">回應</th><th class="num" title="查詢不存在快取中的隨機網域，反映解析器往外查詢的時間">未快取查詢</th></tr></thead>${G.map(([g, label]) => {
    const rows = state.dns.filter(d => d.group === g);
    return rows.length ? `<tbody><tr class="g"><th colspan="4">${label}</th></tr>${rows.map(d => `<tr><td><div class="wl">${logo(d)}<span>${can.has(d.id) ? `<button class="lnk" data-dnsgo="${esc(d.id)}">${esc(d.name)}</button>` : esc(d.name)}${d.system && g !== 'system' ? '（本機使用中）' : ''}<br><code>${esc(d.ip ?? '無法解析')}</code></span></div></td><td>${badge(d.state)}${d.reason ? `<br><span class="muted">${esc(d.reason)}</span>` : ''}</td><td class="num">${d.state === 'learning' ? '' : ms(d.ms)}</td><td class="num">${g === 'auth' || d.state === 'learning' ? '' : ms(d.freshMs)}</td></tr>`).join('')}</tbody>` : '';
  }).join('')}</table>`;
  if (focus) $(`[data-dnsgo="${focus}"]`)?.focus({ preventScroll: true });
}

function renderBlocking() {
  const b = state.blocking, bad = b.platforms.filter(p => p.state === 'down');
  $('#blkhead').textContent = !b.at ? 'DNS 封鎖：首次檢查中' : bad.length ? `遭 DNS 封鎖：${bad.map(p => p.name).join('、')}` : 'DNS 封鎖：共用平台都沒有被封鎖';
  $('#platforms').innerHTML = b.platforms.map(p => `<div class="pf">${icon(ST[p.state][0])}${logo(p)}<strong>${esc(p.name)}</strong><span>${esc(p.domain)}${p.state === 'down' ? `<br>${p.by.length ? `${esc(p.by.join('、'))}封鎖中` : '封鎖似乎已解除，確認中'}，${when(p.since)} 起` : p.state === 'learning' ? '<br>DNS 沒有回應' : ''}</span></div>`).join('');
  const l = b.list, ym = s => `${+s.slice(0, 3) + 1911} 年 ${+s.slice(3)} 月`;
  $('#blklist').innerHTML = (b.listSrc.error ? `<p class="err">無法更新：${esc(b.listSrc.error)}</p>` : '') + (l ? `<p>${ym(l.first)}到 ${ym(l.last)}共 <strong>${l.total.toLocaleString()}</strong> 筆，最近一個月 ${l.lastCount.toLocaleString()} 筆。</p>${l.shared.length ? `<p class="err">清單中包含整個共用平台：${esc(l.shared.join('、'))}</p>` : ''}<p class="note">只包含涉詐網站，其他法源的封鎖不在內。取得於 ${when(b.listSrc.ts)}，<a href="https://data.gov.tw/dataset/176455" target="_blank" rel="noopener">政府資料開放平臺</a>。</p>` : `<p class="note">尚未取得清單。${state.mobile?.metered ? '清單約 12 MB，使用行動數據時不自動下載，連上 Wi-Fi 後才會取得。' : ''}</p>`);
}
const RES = { blocked: ['critical', '封鎖'], ok: ['good', '正常'], empty: ['learning', '沒有位址'], nx: ['learning', '不存在'], fail: ['learning', '沒有回應'] };
$('#blkform').addEventListener('submit', async e => {
  e.preventDefault(); const q = $('#blkq').value.trim(), btn = $('#blkform button'), out = $('#blkout'); if (!q) return;
  btn.disabled = true; out.innerHTML = '<p class="note">查詢中</p>';
  try {
    const r = await fetch(`/api/dnscheck?domain=${encodeURIComponent(q)}`, { method: 'POST' }), d = await r.json();
    if (!r.ok) throw new Error(d.error);
    const lv = { blocked: 'critical', ok: 'good', differs: 'warning' }[d.state] ?? 'learning';
    out.innerHTML = `<div class="pf nolg" style="border:0">${icon(lv)}<strong>${esc(d.domain)}</strong><span>${esc(d.text)}</span></div>${d.listed ? `<p>警政署清單列有 ${esc(d.listed.domain)}（民國 ${+d.listed.ym.slice(0, 3)} 年 ${+d.listed.ym.slice(3)} 月，${esc(d.listed.kind)}）。${d.state === 'blocked' ? '' : '目前沒有偵測到封鎖，可能已經解除。'}</p>` : d.state === 'blocked' ? '<p class="note">不在警政署的涉詐清單中，可能是依其他法源封鎖，或清單尚未更新。</p>' : ''}<table><tbody>${d.rows.map(x => `<tr><td><div class="wl">${logo(x)}${esc(x.name)}</div></td><td>${icon(RES[x.result][0])} ${RES[x.result][1]}</td><td><code>${esc(x.a.join(' '))}</code></td></tr>`).join('')}</tbody></table>`;
  } catch (x) { out.innerHTML = `<p class="err">${esc(x.message)}</p>`; } finally { btn.disabled = false; }
});

$('#bg').addEventListener('click', async () => { const on = !state.mobile.background; try { await api(`/app/background?on=${+on}`, { method: 'POST' }); } catch { return; } setTimeout(loadState, 400); });
function renderSide() {
  $('#ioda').innerHTML = srcErr('ioda') + (state.ioda?.map(s => `<div class="sig"><span>${esc(s.name)}</span>${badge(s.state, s.state === 'ok' ? '正常' : s.state === 'learning' ? '無資料' : '低於平時')}<strong>${s.value?.toLocaleString() ?? '無'}</strong><span class="muted">${s.ratio ? `24 小時中位數的 ${(s.ratio * 100).toFixed(1)}%` : ''}</span><span class="note" style="margin:0">量測於 ${when(s.at)}</span></div>`).join('') ?? '<p class="note">尚未取得資料。</p>');
  renderEvents();
  $('#sources').innerHTML = `資料來源：<a href="${state.urls.fault}" target="_blank" rel="noopener">數位發展部</a>（${when(state.sources.faults.ts)}）、<a href="https://www.submarinecablemap.com/" target="_blank" rel="noopener">TeleGeography Submarine Cable Map</a>（CC BY-NC-SA）、<a href="https://ioda.inetintel.cc.gatech.edu/country/TW" target="_blank" rel="noopener">IODA</a>（${when(state.sources.ioda.ts)}）、<a href="https://celestrak.org/" target="_blank" rel="noopener">CelesTrak</a>（衛星軌道）、<a href="https://www.swpc.noaa.gov/" target="_blank" rel="noopener">NOAA SWPC</a>（太空天氣）、<a href="https://www.gdacs.org/" target="_blank" rel="noopener">GDACS</a>（颱風路徑）、${Object.values(CLOUDS).map(c => `<a href="${c.url}" target="_blank" rel="noopener">${c.name}</a>`).join('、')}（機房狀態）、Natural Earth。延遲與 DNS 由本機直接量測。`;
}

// ---------- 設定 ----------
let conf = null, setTimer = null;
function setMsg(t, bad) { const e = $('#setmsg'); e.textContent = t; e.className = bad ? 'err' : 'note'; clearTimeout(setTimer); if (!bad && t) setTimer = setTimeout(() => { e.textContent = ''; }, 4000); }
async function loadSettings() { try { conf = await api('/api/settings'); renderSettings(); } catch (x) { setMsg(x.message, true); } }
async function putSetting(key, value) {
  try { conf = await api(`/api/settings?key=${encodeURIComponent(key)}&value=${encodeURIComponent(value)}`, { method: 'POST' }); setMsg('已儲存'); return true; } catch (x) { setMsg(x.message, true); return false; } finally { renderSettings(); }
}
function renderSettings() {
  const c = conf; if (!c) return;
  const el = k => document.querySelector(`[data-set="${k}"]`), put = (box, html) => { if (box.dataset.html === html) return; const f = document.activeElement?.dataset?.set; box.innerHTML = box.dataset.html = html; if (f && !document.activeElement?.dataset?.set) el(f)?.focus({ preventScroll: true }); };
  put($('#setkinds'), c.kinds.map(k => `<label class="opt"><input type="checkbox" data-set="kind:${k.id}"${k.on ? ' checked' : ''}><span><strong>${k.name}</strong><br><span class="muted">${k.note}</span></span></label>`).join(''));
  for (const k of c.kinds) el('kind:' + k.id).checked = k.on;
  for (const k of ['recover', 'quiet', 'urgent', 'update']) el(k).checked = c[k];
  for (const k of ['from', 'to']) if (document.activeElement !== el(k)) el(k).value = c[k];
  $('#setquiet').hidden = !c.quiet; $('#setspan').textContent = c.from === c.to ? '整天' : c.from > c.to ? '到隔天' : '';
  const sec = s => s % 60 ? `${s} 秒` : `${s / 60} 分鐘`;
  for (const k of ['probe', 'service', 'route']) { put(el(k), c.choices[k].map(v => `<option value="${v}">${k === 'route' ? (v ? `每 ${v} 分鐘` : '關閉') : `每 ${sec(v)}`}</option>`).join('')); el(k).value = c[k]; }
  const v = c.voice, none = !c.mobile && !c.voices.length;
  $('#voicenote').textContent = c.mobile ? '使用手機的文字轉語音，聲音可在系統設定更換。' : none ? '這台電腦沒有中文語音。請到 Windows 設定的「時間與語言」→「語音」新增。' : '使用 Windows 內建的中文語音，不需連網。從執行 NetWatch 的電腦播放。';
  el('voice').checked = v.on; el('voice:full').checked = v.full; el('voice:rate').value = v.rate; $('#voicemore').hidden = !v.on; $('#voicepick').hidden = c.voices.length < 2; $('#voicetry').disabled = el('voice').disabled = none;
  put($('#voicewho'), c.voices.map(x => `<option value="${esc(x.id)}">${esc(x.name)}</option>`).join('')); el('voice:who').value = c.voices.some(x => x.id === v.who) ? v.who : c.voices[0]?.id ?? '';
  if (document.activeElement !== $('#voicevol')) $('#voicevol').value = v.volume; $('#voicevol').nextElementSibling.textContent = `${$('#voicevol').value}%`;
  $('#hooknow').innerHTML = c.webhook ? `目前傳到 <strong>${esc(c.webhook)}</strong>　<button class="lnk" type="button" id="hookoff">停用</button>` : '<span class="muted">目前沒有設定。</span>';
  const g = Map.groupBy ? Map.groupBy(c.services, s => s.group) : c.services.reduce((m, s) => m.set(s.group, [...m.get(s.group) ?? [], s]), new Map());
  put($('#setsvcs'), [...g].map(([n, xs]) => `<p class="sub">${esc(n)}</p><div class="svcs">${xs.map(s => `<button type="button" data-set="svc:${s.id}" aria-pressed="${s.on}">${logo(s)}<span>${esc(s.name)}</span></button>`).join('')}</div>`).join(''));
  $('#svccount').textContent = `監測中 ${c.services.filter(s => s.on).length}／${c.services.length}`;
}
document.querySelector('[data-page=settings]').addEventListener('change', e => { const k = e.target.dataset.set; if (!k) return; if (e.target.type === 'time' && !e.target.value) return renderSettings(); putSetting(k, e.target.type === 'checkbox' ? +e.target.checked : e.target.value); });
$('#setsvcs').addEventListener('click', async e => { const b = e.target.closest('[data-set]'); if (!b) return; await putSetting(b.dataset.set, +(b.getAttribute('aria-pressed') !== 'true')); loadState(); });
$('#hookform').addEventListener('submit', async e => { e.preventDefault(); const q = $('#hookq'); if (q.value.trim() && await putSetting('webhook', q.value.trim())) { q.value = ''; setMsg('已儲存，可以按「傳送測試通知」確認'); } });
$('#hooknow').addEventListener('click', e => { if (e.target.id === 'hookoff') putSetting('webhook', ''); });
$('#voicevol').addEventListener('input', e => { e.target.nextElementSibling.textContent = `${e.target.value}%`; });
$('#voicetry').addEventListener('click', async e => {
  const m = $('#voicemsg'), b = e.currentTarget; b.disabled = true; m.className = 'note'; m.textContent = '準備播放';
  try { await api('/api/settings/voice', { method: 'POST' }); m.textContent = '正在播放。沒聽到時，請檢查音量與輸出裝置。'; } catch (x) { m.className = 'err'; m.textContent = x.message; }
  b.disabled = false;
});
$('#setest').addEventListener('click', async e => {
  e.target.disabled = true; setMsg('傳送中');
  try { const r = await api('/api/settings/test', { method: 'POST' }); r.webhook === false ? setMsg(`已送出系統通知，但 webhook 失敗：${r.error}`, true) : setMsg(`已送出系統通知${r.webhook ? '，webhook 也已收到' : ''}。沒看到時，請檢查系統的通知設定。`); } catch (x) { setMsg(x.message, true); }
  e.target.disabled = false;
});

// ---------- 事件與回放 ----------
let older = [], evHtml = '', rep = null, repId = null, repAt = 0, repTimer = null;
const hm = t => new Date(t).toLocaleTimeString('zh-TW', { hour: '2-digit', minute: '2-digit', hour12: false });
function renderEvents() {
  const seen = new Set(state.events.map(e => e.id)), xs = [...state.events, ...older.filter(e => !seen.has(e.id))];
  // 量測只保留 30 天，更早的事件沒有資料可以回放
  const html = xs.map(e => `<div class="ev${e.id === repId ? ' on' : ''}">${icon(e.level)}<div><time>${when(e.ts)}</time>${e.level !== 'good' && state.now - e.ts < 30 * DAY ? `<button class="lnk" data-replay="${e.id}">回放</button>` : ''}<br><strong>${esc(e.title)}</strong><br>${esc(e.detail)}</div></div>`).join('') || '<p class="note">尚無事件。狀態改變、海纜新增障礙或修復日期變更時會記錄在這裡。</p>';
  if (html !== evHtml) { const f = document.activeElement?.dataset?.replay; $('#evlist').innerHTML = evHtml = html; if (f) $(`[data-replay="${f}"]`)?.focus({ preventScroll: true }); }
  if (!older.length) $('#evmore').hidden = state.events.length < 60;
}
$('#evmore').addEventListener('click', async e => {
  e.target.disabled = true;
  try { const xs = await api(`/api/events?before=${(older.at(-1) ?? state.events.at(-1)).id}`); older.push(...xs); renderEvents(); e.target.hidden = xs.length < 60; } catch { /* 可再按一次 */ }
  e.target.disabled = false;
});
$('#evlist').addEventListener('click', e => { const id = +e.target.dataset.replay; if (id) openReplay(id); });
function stopReplay() { clearInterval(repTimer); repTimer = null; const b = $('#rpgo'); if (b) b.textContent = '播放'; }
$('#rpx').addEventListener('click', () => { stopReplay(); const id = repId; rep = repId = null; $('#rp').hidden = true; renderEvents(); $(`[data-replay="${id}"]`)?.focus(); });
async function openReplay(id) {
  stopReplay(); repId = id; rep = null; $('#rp').hidden = false; renderEvents();
  $('#rpbody').innerHTML = '<p class="step">正在整理當時的紀錄…</p>';
  try { const r = await api(`/api/replay?id=${id}`); if (repId !== id) return; rep = r; } catch (x) { if (repId === id) $('#rpbody').innerHTML = `<p class="err">${esc(x.message)}</p>`; return; }
  drawReplay();
  if (innerWidth <= 960) { const h = $('header'); scrollTo(0, Math.max(0, $('#rp').getBoundingClientRect().top + scrollY - (getComputedStyle(h).position === 'sticky' ? h.offsetHeight : 0) - 10)); }
}
const RS = { ok: '正常', partial: '單一端點異常', degraded: '品質下降', down: '連不上', learning: '平時值不足', none: '沒有紀錄' };
const repTime = i => rep.from + i * rep.step;
function drawReplay() {
  const r = rep, end = r.n - 1, pos = t => Math.max(0, Math.min(100, (t - r.from) / (end * r.step) * 100));
  // 相同狀態的連續格子合併，寬度依格數
  const strip = l => { const v = []; for (const c of l.cells) v.at(-1)?.s === c.s ? v.at(-1).n++ : v.push({ s: c.s, n: 1 }); return v.map(x => `<i class="r-${x.s}" style="flex:${x.n}"></i>`).join(''); };
  const ticks = innerWidth <= 480 ? [0, .5, 1] : [0, .25, .5, .75, 1], used = new Set(r.lanes.flatMap(l => l.cells.map(c => c.s)));
  // 通報在整輪追蹤結束後才發出，比確認改道的時間晚幾分鐘
  const near = !r.event.title.includes('路由改變') ? [] : state.regions.flatMap(q => q.targets.flatMap(t => (state.routes?.[t.id]?.changes ?? []).filter(c => c.at <= r.event.ts && r.event.ts - c.at < 6e5).map(c => ({ id: t.id, at: c.at, name: t.name }))));
  $('#rpbody').innerHTML = `<p class="rpt">${icon(r.event.level)}<span><strong>${esc(r.event.title)}</strong><br><span class="muted">${when(r.event.ts)} 通報</span></span></p>
    <ul class="rps">${r.text.map(x => `<li>${esc(x)}</li>`).join('')}</ul>${near.length ? `<div class="recent">${near.map(c => cmpBtn(c.id, c.at, `${c.name} 的改道前後路徑`)).join('')}</div>` : ''}
    <div class="rpc"><button class="go" id="rpgo">播放</button><input type="range" id="rpr" min="0" max="${end}" value="0" aria-label="回放時間"><b id="rptime"></b></div>
    <div class="rpg" id="rpg"><span class="muted">事件</span><div class="rpm">${r.marks.map(m => `<span class="${m.id === r.event.id ? 'me' : ''}" style="left:${pos(m.ts)}%" data-m="${m.id}">${icon(m.level)}</span>`).join('')}</div><span></span>
    ${r.lanes.map((l, i) => `<span>${esc(l.name)}</span><div class="rpl" data-l="${i}">${strip(l)}</div><span class="num" id="rv${i}"></span>`).join('')}
    <span></span><div class="rpx">${ticks.map(p => `<span style="left:${p * 100}%">${hm(r.from + p * end * r.step)}</span>`).join('')}</div><span></span>
    <div class="rpo" aria-hidden="true"><i class="at" style="left:${pos(r.event.ts)}%"></i><i class="cur" id="rpcur"></i></div></div>
    <div class="legend">${Object.keys(RS).filter(k => used.has(k)).map(k => `<span><i class="sw r-${k}"></i>${RS[k]}</span>`).join('')}<span><i class="sw at"></i>通報時間</span></div>
    <p class="note">右側為該時間點的延遲與丟包，取最近幾次量測，判斷標準與即時監測相同，所以會比實際狀況晚幾分鐘。先後順序只代表時間，不代表因果。</p>`;
  moveReplay(Math.round((r.event.ts - r.from) / r.step));
}
function moveReplay(i) {
  repAt = Math.max(0, Math.min(rep.n - 1, i));
  $('#rpr').value = repAt; $('#rpr').setAttribute('aria-valuetext', hm(repTime(repAt))); $('#rptime').textContent = hm(repTime(repAt)); $('#rpcur').style.left = `${repAt / (rep.n - 1) * 100}%`;
  rep.lanes.forEach((l, k) => { const c = l.cells[repAt], e = $('#rv' + k); e.className = 'num v-' + c.s; e.innerHTML = c.s === 'none' ? '—' : c.s === 'down' && c.ms == null ? '連不上' : `${c.ms == null ? '—' : ms(c.ms)}${c.loss >= .05 ? `<br><small>丟包 ${Math.round(c.loss * 100)}%</small>` : ''}`; });
}
$('#rpbody').addEventListener('input', e => { if (e.target.id === 'rpr') { stopReplay(); moveReplay(+e.target.value); } });
$('#rpbody').addEventListener('click', e => {
  const m = e.target.closest('[data-cmp]'); if (m) return openCompare(m.dataset.cmp, +m.dataset.at);
  const l = e.target.closest('.rpl');
  if (l) { stopReplay(); const b = l.getBoundingClientRect(); return moveReplay(Math.round((e.clientX - b.left) / b.width * (rep.n - 1))); }
  if (e.target.id !== 'rpgo') return;
  if (repTimer) return stopReplay();
  if (repAt >= rep.n - 1) moveReplay(0);
  e.target.textContent = '暫停';
  repTimer = setInterval(() => { if (!rep || page() !== 'events') return stopReplay(); moveReplay(repAt + 1); if (repAt >= rep.n - 1) stopReplay(); }, 100);
});
$('#rpbody').addEventListener('pointerover', e => { const m = rep?.marks.find(x => x.id === +e.target.closest('[data-m]')?.dataset.m); m ? showTip(e, `${when(m.ts)}<br><strong>${esc(m.title)}</strong>`) : hideTip(); });
$('#rpbody').addEventListener('pointermove', e => {
  const l = e.target.closest('.rpl'); if (!l || !rep) return;
  const b = l.getBoundingClientRect(), i = Math.max(0, Math.min(rep.n - 1, Math.round((e.clientX - b.left) / b.width * (rep.n - 1)))), x = rep.lanes[l.dataset.l], c = x.cells[i];
  showTip(e, `${hm(repTime(i))}　${esc(x.name)}<br><strong>${RS[c.s]}</strong>${c.ms == null ? '' : `　${ms(c.ms)}`}${c.loss ? `　丟包 ${Math.round(c.loss * 100)}%` : ''}${x.base == null ? '' : `<br>平時約 ${ms(x.base)}`}`);
});
$('#rpbody').addEventListener('pointerleave', hideTip);

// ---------- 延遲圖 ----------
function renderRegions() {
  const cabs = state.cables.filter(c => !c.planned), bad = new Set((state.faults?.faults ?? []).filter(f => f.kind === 'cut' && !f.domestic).map(f => f.mapId));
  const root = $('#regions');
  for (const r of state.regions) {
    let el = root.querySelector(`[data-r="${r.id}"]`);
    if (!el) { el = document.createElement('div'); el.className = 'panel'; el.dataset.r = r.id; el.innerHTML = '<div class="h"></div><svg class="chart"></svg><div class="note"></div>'; root.append(el); wireChart(el, r.id); }
    el.dataset.s = r.state;
    const mine = cabs.filter(c => c.regions.includes(r.id)), out = mine.filter(c => bad.has(c.id));
    const focus = document.activeElement?.dataset?.t;
    el.querySelector('.h').innerHTML = `<div class="rh"><h3>${esc(r.name)}</h3>${badge(r.state)}</div><div class="keys">${r.targets.map((t, i) => `<button data-t="${t.id}" title="${esc(t.host)}，點選以追蹤路由"><i class="ln k${i + 1}"></i>${logo(t)}<span class="nm">${esc(t.name)}</span>${t.reason ? `<span>${esc(t.reason)}</span>` : ''}${t.loss ? `<span>丟包 ${Math.round(t.loss * 100)}%</span>` : ''}<b>${ms(t.rtt)}</b></button>`).join('')}</div>`;
    if (focus) el.querySelector(`[data-t="${focus}"]`)?.focus();
    el.querySelector('.note').textContent = r.domestic ? '用來區分本地問題與國際問題' : mine.length ? `直連海纜 ${mine.length} 條，${out.length ? `其中 ${out.length} 條斷纜` : '無斷纜通報'}` : '經由其他國家轉接';
  }
  drawCharts();
}
const W = 400, H = 130, L = 34, B = 18, T = 8;
function geom(id) {
  const reg = state.regions.find(r => r.id === id) ?? mineReg(state.mine.find(t => t.id === id)), ser = reg.targets.map(t => hist.series[t.id] ?? []);
  const max = Math.max(10, ...ser.flat().map(p => p[1] ?? 0)), step = [5, 10, 20, 25, 50, 100, 200, 250, 500, 1000].find(s => max * 1.08 / s <= 3.001) ?? 1000;
  const top = Math.ceil(max * 1.08 / step) * step, t1 = Date.now();
  return { reg, ser, step, top, x: t => L + (t - hist.since) / (t1 - hist.since) * (W - L - 6), y: v => H - B - v / top * (H - B - T), t1 };
}
function drawCharts() {
  if (!hist || !state) return;
  for (const el of document.querySelectorAll('[data-r]')) {
    if (!el.offsetParent) continue; // 看不到的圖等切換過去再畫
    if (![...state.regions, ...state.mine ?? []].some(x => x.id === el.dataset.r)) continue; // 剛移除的目標
    const g = geom(el.dataset.r), svg = el.querySelector('svg');
    svg.setAttribute('viewBox', `0 0 ${W} ${H}`); svg.setAttribute('preserveAspectRatio', 'none');
    svg.setAttribute('role', 'img'); svg.setAttribute('aria-label', `${g.reg.name}延遲走勢`);
    let s = '';
    for (let v = 0; v <= g.top; v += g.step) s += `<line class="${v ? 'grid' : 'base'}" x1="${L}" x2="${W - 6}" y1="${g.y(v)}" y2="${g.y(v)}"/><text x="${L - 6}" y="${g.y(v) + 4}" text-anchor="end">${v}</text>`;
    const f = t => new Date(t).toLocaleString('zh-TW', hours > 24 ? { month: 'numeric', day: 'numeric' } : { hour: '2-digit', minute: '2-digit', hour12: false });
    s += `<text x="${L}" y="${H - 3}">${f(hist.since)}</text><text x="${W - 6}" y="${H - 3}" text-anchor="end">現在</text>`;
    g.ser.forEach((ps, i) => {
      let d = '', prev = null;
      for (const [t, v] of ps) { if (v == null) { prev = null; continue; } d += `${prev != null && t - prev <= hist.bucket * 3 ? 'L' : 'M'}${g.x(Math.max(t, hist.since)).toFixed(1)} ${g.y(v).toFixed(1)}`; if (prev == null) d += 'h.1'; prev = t; }
      s += `<path class="l l${i}" d="${d}"/>`;
    });
    const loss = new Map(); g.ser.flat().forEach(p => { if (p[2] >= .2) loss.set(p[0], 1); });
    for (const t of loss.keys()) s += `<rect class="lossm" x="${g.x(Math.max(t, hist.since)) - 1}" y="${H - B - 5}" width="2.5" height="5"/>`;
    svg.innerHTML = s + '<line class="cross" hidden></line>';
    svg.querySelector('.cross').style.display = 'none';
  }
}
function wireChart(el, id) {
  const svg = el.querySelector('svg');
  svg.addEventListener('pointermove', e => {
    if (!hist) return;
    const g = geom(id), b = svg.getBoundingClientRect(), px = (e.clientX - b.left) / b.width * W;
    const all = [...new Set(g.ser.flat().map(p => p[0]))]; if (!all.length) return;
    const t = all.reduce((a, c) => Math.abs(g.x(c) - px) < Math.abs(g.x(a) - px) ? c : a), c = svg.querySelector('.cross'), x = g.x(Math.max(t, hist.since));
    c.style.display = ''; c.setAttribute('x1', x); c.setAttribute('x2', x); c.setAttribute('y1', T); c.setAttribute('y2', H - B);
    showTip(e, `${when(t)}${g.reg.targets.map((tt, i) => { const p = g.ser[i].find(q => q[0] === t); return `<br><i class="ln k${i + 1}" style="display:inline-block;vertical-align:middle"></i> ${esc(tt.name)} <strong>${p ? ms(p[1]) : '無資料'}</strong>${p?.[2] ? ` 丟包 ${Math.round(p[2] * 100)}%` : ''}`; }).join('')}`);
  });
  svg.addEventListener('pointerleave', () => { hideTip(); const c = svg.querySelector('.cross'); if (c) c.style.display = 'none'; });
}
// ---------- 自訂目標 ----------
const mineReg = t => ({ id: t.id, name: t.name, state: t.state, targets: [t] });
let latTab = 'regions', dropping = null;
function setLat(t) { latTab = t; press($('#lattabs'), $(`#lattabs [data-l=${t}]`)); $('#regions').hidden = t !== 'regions'; $('#mine').hidden = t !== 'mine'; drawCharts(); }
$('#lattabs').addEventListener('click', e => { if (e.target.dataset.l) setLat(e.target.dataset.l); });
function renderMine() {
  const box = $('#minelist'), list = state.mine ?? [];
  $('#lattabs [data-l=mine]').textContent = `我的目標${list.length ? ` ${list.length}` : ''}`;
  for (const el of box.querySelectorAll('[data-r]')) if (!list.some(t => t.id === el.dataset.r)) el.remove();
  for (const t of list) {
    let el = box.querySelector(`[data-r="${t.id}"]`);
    if (!el) { el = document.createElement('div'); el.className = 'panel'; el.dataset.r = t.id; el.innerHTML = '<div class="h"></div><svg class="chart"></svg><div class="seg acts"></div>'; box.append(el); wireChart(el, t.id); }
    el.dataset.s = t.state;
    el.querySelector('.h').innerHTML = `<div class="rh"><h3>${esc(t.name)}</h3>${t.away ? '<span class="st">不在同一個網路</span>' : t.state === 'learning' && t.rtt != null ? `<span class="st">${icon('good')}連得上，建立基準中</span>` : badge(t.state)}</div><div class="mt"><b>${t.away ? '暫停監測' : ms(t.rtt)}</b><span class="muted">${esc(t.host)}${t.port ? `，連接埠 ${t.port}` : '，ping'}${t.reason ? `；${esc(t.reason)}` : t.loss ? `；丟包 ${Math.round(t.loss * 100)}%` : ''}${t.baseline != null ? `；平時 ${ms(t.baseline)}` : ''}</span></div>`;
    // 避免正要按時按鈕被換掉
    const act = dropping === t.id ? `<button data-drop="${t.id}">確定移除，紀錄一併刪除</button><button data-keep>取消</button>` : `<button data-go="${esc(t.host)}">追蹤路徑</button><button data-ask="${t.id}">移除</button>`, a = el.querySelector('.acts');
    if (a.dataset.k !== act) { a.dataset.k = act; a.innerHTML = act; }
  }
  drawCharts();
}
$('#minelist').addEventListener('click', async e => {
  const d = e.target.dataset;
  if (d.go) return openService('ip:' + d.go);
  if (d.ask) { dropping = d.ask; return renderMine(); }
  if ('keep' in d) { dropping = null; return renderMine(); }
  if (d.drop) { e.target.disabled = true; try { await api(`/api/mine/remove?id=${d.drop}`, { method: 'POST' }); } catch (x) { $('#minemsg').textContent = x.message; } dropping = null; stats = null; loadState(); }
});
$('#mineform').addEventListener('submit', async e => {
  e.preventDefault(); const q = $('#mineq'), n = $('#minen'), b = $('#mineform button'), msg = $('#minemsg'); if (!q.value.trim()) return q.focus();
  b.disabled = true; msg.className = 'note'; msg.textContent = '正在確認連得上，約需幾秒。';
  try {
    const r = await api(`/api/mine?target=${encodeURIComponent(q.value.trim())}&name=${encodeURIComponent(n.value.trim())}`, { method: 'POST' });
    msg.textContent = r.ms == null ? '已加入，但目前沒有回應；它可能沒開機，或擋下了 ping。加上連接埠重新加入通常比較準。' : `已加入，目前延遲 ${ms(r.ms)}，以${r.port ? `連接埠 ${r.port} ` : ' ping '}量測。`;
    q.value = n.value = ''; stats = null; await loadState(); await loadHist();
  } catch (x) { msg.className = 'err'; msg.textContent = x.message; } finally { b.disabled = false; }
});

// ---------- 歷史統計 ----------
let stats = null, statDays = 7, statId = null, statErr = null, statReq = 0;
const dur = v => { const m = Math.round(v / 60000); return v < 60000 ? '不到 1 分鐘' : m < 60 ? `${m} 分鐘` : `${Math.floor(m / 60)} 小時${m % 60 ? ` ${m % 60} 分` : ''}`; };
const pct = v => v == null ? '—' : v >= 1 ? '100%' : `${Math.min(99.99, v * 100).toFixed(2)}%`;
async function loadStats() {
  if (stats?.days === statDays && Date.now() - stats.at < 300e3) return renderStats();
  const n = ++statReq; if (stats?.days !== statDays) { stats = null; $('#heat').innerHTML = '<p class="note">整理紀錄中，第一次可能需要幾秒。</p>'; }
  try { const r = await api(`/api/stats?days=${statDays}`); if (n !== statReq) return; stats = r; statErr = null; } catch (x) { if (n !== statReq) return; statErr = x.message; }
  renderStats();
}
/** 時段清單合併成「20–23 時」；跨午夜時從晚上接到凌晨 */
function hourText(hs) {
  const set = new Set(hs), out = [];
  for (const h of hs) if (!set.has((h + 23) % 24)) { let e = h; while (set.has((e + 1) % 24) && (e + 1) % 24 !== h) e = (e + 1) % 24; out.push(`${h}–${(e + 1) % 24 || 24} 時`); }
  return out.join('、') || '全天';
}
const level = (c, usual) => c[0] == null || c[1] >= .1 ? 'hx' : c[0] < usual * 1.15 || c[0] < usual + 5 ? 'h0' : c[0] < usual * 1.4 ? 'h1' : c[0] < usual * 2 ? 'h2' : 'h3';
function renderStats() {
  if (statErr && !stats) { $('#heat').innerHTML = `<p class="err">${esc(statErr)}</p>`; return; }
  if (!stats) return;
  const xs = stats.items; if (!xs.some(x => x.id === statId)) statId = (xs.find(x => x.group !== '我的目標' && x.group !== '台灣境內') ?? xs[0]).id;
  const x = xs.find(q => q.id === statId), groups = [...new Set(xs.map(q => q.group))], day = i => new Date(stats.start + i * DAY);
  $('#statsel').innerHTML = groups.map(g => `<optgroup label="${esc(g)}">${xs.filter(q => q.group === g).map(q => `<option value="${q.id}"${q.id === statId ? ' selected' : ''}>${esc(q.name)}</option>`).join('')}</optgroup>`).join('');
  const p = x.peak, say = !x.n ? '這段期間沒有量測紀錄。' : p ? `<strong>通常 ${hourText(p.hours)}較慢</strong>，約 ${ms(p.slow)}，其他時間約 ${ms(p.usual)}。` : x.enough ? '沒有固定在某個時段變慢。' : '紀錄還不夠，至少要 3 天、涵蓋半天以上的時段，才能判斷是否固定變慢。';
  const row = d => `<span class="hd">${day(d).toLocaleDateString('zh-TW', { month: 'numeric', day: 'numeric' })}</span>${Array.from({ length: 24 }, (_, h) => { const c = x.cells[d * 24 + h]; return `<i class="${c ? level(c, x.ms) : 'hn'}" data-c="${d * 24 + h}"></i>`; }).join('')}`;
  $('#heat').innerHTML = `<p>${say}</p><div class="heat" role="img" aria-label="${esc(x.name)}每天每小時的延遲，數值見右側表格"><span></span>${Array.from({ length: 8 }, (_, i) => `<span class="hh">${i * 3}</span>`).join('')}${Array.from({ length: stats.days }, (_, i) => row(stats.days - 1 - i)).join('')}</div>
    <div class="legend"><span><i class="sw h0"></i>和平時差不多</span><span><i class="sw h1"></i>稍慢</span><span><i class="sw h2"></i>慢 4 成以上</span><span><i class="sw h3"></i>慢 1 倍以上</span><span><i class="sw hx"></i>丟包 1 成以上或中斷</span><span><i class="sw hn"></i>沒有紀錄</span></div>
    <p class="note">橫向為 0 到 24 時，最上面是今天。平時指這段期間的中位數${x.ms == null ? '' : `（${ms(x.ms)}）`}。</p>`;
  $('#statlist').innerHTML = `<table><thead><tr><th>目標</th><th class="num">可用率</th><th class="num">斷線</th><th class="num">延遲</th></tr></thead>${groups.map(g => `<tbody><tr class="g"><th colspan="4">${esc(g)}</th></tr>${xs.filter(q => q.group === g).map(q => `<tr${q.id === statId ? ' class="on"' : ''}><td><div class="wl">${q.icon ? logo(q) : ''}<button class="lnk" data-stat="${q.id}">${esc(q.name)}</button></div></td><td class="num">${pct(q.avail)}</td><td class="num">${q.outages ? `${q.outages} 次<br><span class="muted">共 ${dur(q.downMs)}</span>` : q.n ? '沒有' : '—'}</td><td class="num">${q.ms == null ? '—' : ms(q.ms)}</td></tr>`).join('')}</tbody>`).join('')}</table>`;
}
$('#statsel').addEventListener('change', e => { statId = e.target.value; renderStats(); });
$('#statlist').addEventListener('click', e => { const id = e.target.dataset.stat; if (!id) return; statId = id; renderStats(); $(`[data-stat="${id}"]`)?.focus({ preventScroll: true }); if (innerWidth <= 960) scrollTo(0, 0); });
$('#statdays').addEventListener('click', e => { if (!e.target.dataset.d) return; press($('#statdays'), e.target); statDays = +e.target.dataset.d; loadStats(); });
$('#heat').addEventListener('pointerover', e => {
  const i = e.target.dataset?.c; if (i == null || !stats) return hideTip();
  const c = stats.items.find(q => q.id === statId).cells[i], t = new Date(stats.start + i * 36e5);
  showTip(e, `${t.toLocaleDateString('zh-TW', { month: 'numeric', day: 'numeric' })} ${t.getHours()}–${t.getHours() + 1} 時<br>${c ? `<strong>${ms(c[0])}</strong>${c[1] ? `　丟包 ${Math.round(c[1] * 100)}%` : ''}` : '沒有紀錄'}`);
});
$('#heat').addEventListener('pointerleave', hideTip);

// ---------- 體檢與測速 ----------
let lab = null, labTimer = null, spdNode = localStorage.getItem('spdnode') ?? 'auto';
const nodeNow = () => lab?.nodes.find(n => n.id === spdNode) ?? lab?.nodes[0];
const quota = n => lab.metered ? n.up ? 60 : 40 : n.id === 'auto' ? 600 : n.up ? 350 : 250;
const speed = v => v >= 1e9 ? `${(v / 1e9).toFixed(2)} Gbps` : v < 1e7 ? `${(v / 1e6).toFixed(1)} Mbps` : `${Math.round(v / 1e6)} Mbps`;
async function loadLab() {
  clearTimeout(labTimer);
  try { lab = await api('/api/lab'); renderLab(); } catch { /* 狀態區會顯示離線 */ }
  if (page() === 'lab' && lab?.running) labTimer = setTimeout(loadLab, 400);
}
let labTab = ['use', 'net', 'apps'].find(x => x === localStorage.getItem('labtab')) ?? 'line', gameId = localStorage.getItem('game') ?? 'steam';
function showLab() {
  for (const b of $('#labtabs').children) b.setAttribute('aria-pressed', b.dataset.b === labTab);
  for (const s of document.querySelectorAll('[data-lab]')) s.hidden = s.dataset.lab !== labTab;
  loadApps(); loadGame();
}
// ---------- 遊戲連線監測 ----------
let game = null, gameTimer = null, gameHtml = '', gameAt = null;
const CAUSE = { home: ['自家網路', '路由器同時變慢或掉包，先檢查 Wi-Fi、網路線，或是不是有人在大量下載。'], isp: ['電信商', '自家路由器正常，但電信商在台灣的節點同時不穩。'], abroad: ['國外段或伺服器', '自家與電信商都正常，問題在國外線路或遊戲伺服器。'], beyond: ['自家以外', '自家路由器正常；電信商的節點不回應，無法再細分。'] };
async function loadGame() {
  clearTimeout(gameTimer); if (!appsOn()) return;
  if (!document.hidden) try { game = await api('/api/programs/watch'); renderGame(); } catch { /* 下次再試 */ }
  clearTimeout(gameTimer); if (appsOn()) gameTimer = setTimeout(loadGame, game && !game.ended ? 2000 : 6000);
}
async function gameDo(q) { try { game = await api('/api/programs/watch?' + q, { method: 'POST' }); renderGame(); loadGame(); } catch (x) { $('#appsum').textContent = x.message; } }
const lasted = v => { const s = Math.round(v / 1000); return s < 60 ? `${s} 秒` : s < 3600 ? `${Math.floor(s / 60)} 分 ${s % 60} 秒` : `${Math.floor(s / 3600)} 小時 ${Math.floor(s % 3600 / 60)} 分`; };
const clock = v => new Date(v).toLocaleTimeString('zh-TW', { hour12: false });
function gameChart(g) {
  const c = g.chart; if (c.length < 2) return '<p class="note">正在收集資料…</p>';
  const top = Math.max(20, ...c.map(x => x[2] ?? 0)) * 1.1, t0 = c[0][0], t1 = Math.max(t0 + 1, c.at(-1)[0]), X = t => (t - t0) / (t1 - t0) * 600, Y = v => 120 - v / top * 116;
  const line = k => { let d = '', pen = false; for (const x of c) { if (x[k] == null) { pen = false; continue; } d += `${pen ? 'L' : 'M'}${X(x[0]).toFixed(1)} ${Y(x[k]).toFixed(1)}`; pen = true; } return d; };
  return `<div class="gc"><span class="gy">${ms(top)}</span><span class="gy low">0</span><svg viewBox="0 0 600 120" preserveAspectRatio="none" role="img" aria-label="延遲變化，中位數 ${ms(g.sum.ms)}，最高 ${ms(g.sum.max)}">${g.troubles.map(t => `<rect class="gb" x="${X(t.from).toFixed(1)}" y="0" width="${Math.max(2, X(t.to) - X(t.from)).toFixed(1)}" height="120"/>`).join('')}<path class="gx" d="${line(2)}"/><path class="gm" d="${line(1)}"/>${c.filter(x => x[3]).map(x => `<line class="gl" x1="${X(x[0]).toFixed(1)}" x2="${X(x[0]).toFixed(1)}" y1="110" y2="120"/>`).join('')}</svg></div>
    <div class="gt muted"><span>${clock(t0)}</span><span id="gread">${gameRead()}</span><span>${clock(c.at(-1)[0])}</span></div>`;
}
function gameRead() { const x = gameAt != null && game?.chart[Math.min(game.chart.length - 1, Math.floor(gameAt * game.chart.length))]; return x ? `${clock(x[0])}　${x[1] == null ? '沒有回應' : ms(x[1])}${x[2] != null && x[2] > x[1] + 1 ? `，最高 ${ms(x[2])}` : ''}${x[3] ? `，掉 ${x[3]} 次` : ''}` : '<i class="kl"></i>延遲　<i class="kd"></i>掉包'; }
function renderGame() {
  const box = $('#game'), g = game; box.hidden = !g; if (!g) return void (box.innerHTML = gameHtml = '');
  const s = g.sum, on = !g.ended, cell = (k, v) => `<div><span class="muted">${k}</span><b>${v}</b></div>`, rate = s.sent ? s.lost / s.sent * 100 : 0;
  const by = Object.entries(CAUSE).map(([k, v]) => [v, g.troubles.filter(t => t.cause === k)]).filter(x => x[1].length).sort((a, b) => b[1].length - a[1].length);
  const word = !s.sent ? '' : !g.troubles.length ? (s.sent < 10 ? '' : `${icon('good')}<span>${on ? '目前' : '全程'}穩定，沒有偵測到明顯的延遲升高或掉包。</span>`) : `${icon('warning')}<span>有 ${g.troubles.length} 段不穩，${by.length > 1 ? '最常出在' : '問題出在'}<b>${by[0][0][0]}</b>。${by[0][0][1]}</span>`;
  const html = `<div class="ghead"><h3>${on ? '監測中' : '監測結果'}：${esc(g.name || g.ip)}</h3><span><button data-g="${on ? 'stop' : 'clear'}">${on ? '停止監測' : '關閉結果'}</button></span></div>
    <p class="note wl">${g.icon ? logo({ icon: g.icon, name: g.org }) : ''}<span>${esc(g.ip)}${g.org ? `　${esc(g.org)}` : ''}　${s.sent ? `已記錄 ${lasted((g.ended ?? g.at) - g.started)}` : g.error ? '' : '正在找出途中的節點，約需 5 到 15 秒…'}</span></p>
    ${g.error ? `<p class="err">${esc(g.error)}</p>` : ''}${g.via ? `<p class="note">這個伺服器不回應量測，改量途中最後一個有回應的節點 ${esc(g.via)}，實際延遲會再高一些。</p>` : ''}${peer(g.ip) ? `<p class="note">這是 Anycast 入口，這裡只量得到你家到入口這一段。${peer(g.ip).reply != null ? `伺服器回應約 ${ms(peer(g.ip).reply)}。` : '真正的伺服器可能在它後面。'}</p>` : ''}
    ${s.sent ? `<div class="gs">${on ? cell('現在', s.now == null ? '沒有回應' : ms(s.now)) : ''}${cell('中位數', s.ms == null ? '—' : ms(s.ms))}${cell('最高', s.max == null ? '—' : ms(s.max))}${cell('抖動', s.jitter == null ? '—' : ms(s.jitter))}${cell('掉包', `${rate && rate < .1 ? '<0.1' : rate.toFixed(rate ? 1 : 0)}%`)}</div>${word ? `<p class="cmpsum">${word}</p>` : ''}<div id="gchart">${gameChart(g)}</div>
    ${g.troubles.length ? `<ul class="gl2">${g.troubles.slice(-6).reverse().map(t => `<li><span>${clock(t.from)}　${lasted(t.to - t.from + 1000)}</span><b>${CAUSE[t.cause][0]}</b><span class="muted">${t.peak == null ? '完全沒有回應' : `最高 ${ms(t.peak)}`}${t.lost && t.peak != null ? `，掉 ${t.lost}/${t.sent}` : ''}</span></li>`).join('')}</ul>${g.troubles.length > 6 ? `<p class="note">只列出最近 6 段，共 ${g.troubles.length} 段。</p>` : ''}` : ''}` : ''}`;
  if (html === gameHtml) return; const key = box.contains(document.activeElement) && document.activeElement.dataset.g; box.innerHTML = gameHtml = html; if (key) box.querySelector('[data-g]')?.focus({ preventScroll: true });
}
$('#game').addEventListener('click', e => { const b = e.target.closest('[data-g]'); if (b) { b.disabled = true; gameDo('do=' + b.dataset.g); } });
$('#game').addEventListener('pointermove', e => { const s = e.target.closest('.gc'); if (!s) return; const r = s.querySelector('svg').getBoundingClientRect(); gameAt = Math.max(0, Math.min(.9999, (e.clientX - r.left) / r.width)); $('#gread').innerHTML = gameRead(); });
$('#game').addEventListener('pointerout', e => { if (e.target.closest('.gc') && !e.relatedTarget?.closest?.('.gc')) { gameAt = null; const x = $('#gread'); if (x) x.innerHTML = gameRead(); } });
// ---------- 程式連線 ----------
/** 同一個 IP 在世界各地都有的位址；真正的伺服器在它後面，無法追蹤 */
const ENTRY = '同一個 IP 在世界各地都有，你連到的是最近的一個；網站或遊戲真正的伺服器可能在它後面的其他國家。';
const FAR = () => { const v = state?.regions.filter(r => !r.domestic).map(r => [r.name, Math.min(...r.targets.map(t => t.baseline ?? t.rtt ?? Infinity))]).filter(x => x[1] < 1e4).sort((a, b) => a[1] - b[1]) ?? []; return v.length ? `參考：從這裡到${v.map(x => `${x[0]} ${Math.round(x[1])}`).join('、')} ms。` : ''; };
const peer = ip => apps?.programs.flatMap(p => p.items).filter(i => i.ip === ip && i.entry).sort((a, b) => (b.reply ?? 0) - (a.reply ?? 0))[0];
let apps = null, appTimer = null, appHtml = '', appAll = new Set();
const liveOn = () => page() === 'overview' && side === 'live', appsOn = () => page() === 'lab' && labTab === 'apps' || liveOn();
async function loadApps() {
  clearTimeout(appTimer); if (!appsOn() && !player) return;
  if (!document.hidden) try { apps = await api('/api/programs'); if (liveOn()) { liveErr = null; renderLive(); drawLive(false); } else renderApps(); } catch (x) { $('#appsum').textContent = liveErr = x.message; if (liveOn()) renderLive(); }
  clearTimeout(appTimer); if (player && !liveOn()) appTimer = setTimeout(loadApps, 10000); // 展示中持續更新，有連線時才排入輪播
  else if (appsOn()) appTimer = setTimeout(loadApps, apps?.programs.some(p => p.items.some(i => i.wait)) || apps?.udp?.state === 'asking' ? 1000 : 3000);
}
function renderApps() {
  if (!apps) return;
  const q = $('#appq').value.trim().toLowerCase(), lan = $('#applan').checked, has = (...xs) => xs.some(x => x?.toLowerCase().includes(q));
  const xs = apps.programs.map(p => ({ ...p, items: p.items.filter(i => (lan || !i.lan) && (!q || has(p.name, i.ip, i.org, i.host, i.place))) })).filter(p => p.items.length);
  const by = $('#appsort').value, sum = (p, f) => p.items.reduce((a, i) => a + f(i), 0), conns = i => i.udp == null ? i.n : 0;
  if (by === 'name') xs.sort((a, b) => a.name.localeCompare(b.name, 'zh-Hant', { sensitivity: 'base' }));
  if (by === 'conn') { xs.sort((a, b) => sum(b, conns) - sum(a, conns)); xs.forEach(p => p.items.sort((a, b) => conns(b) - conns(a))); }
  if (by === 'udp') { const rate = i => i.lan ? 0 : i.udp ?? 0; xs.sort((a, b) => sum(b, rate) - sum(a, rate)); xs.forEach(p => p.items.sort((a, b) => (b.udp ?? -1) - (a.udp ?? -1))); }
  const u = apps.udp ?? {}, b = $('#udpgo'), err = u.error ? `UDP：${u.error}　` : '';
  b.disabled = u.state === 'asking'; b.textContent = { asking: '等待權限確認…', on: '停止顯示 UDP' }[u.state] ?? '顯示遊戲連線（UDP）';
  $('#appsum').textContent = err + (u.state === 'on' && !apps.programs.some(p => p.items.some(i => i.udp != null)) ? '正在等待 UDP 資料。' : '') + `${xs.length} 個程式，連到 ${new Set(xs.flatMap(p => p.items.map(i => i.ip))).size} 個位址`;
  const tag = i => i.entry ? `<span class="entry" title="${ENTRY}${i.reply == null ? '按「顯示遊戲連線（UDP）」後可估計回應時間。' : ''}">Anycast 入口</span>` : '';
  const reply = i => i.reply != null ? `<br><span class="rep" title="程式送出資料到收到回應的中位數，包含伺服器處理時間。${FAR()}">伺服器回應約 ${ms(i.reply)}</span>` : '';
  const row = (i, name) => `<li><span>${i.trace ? `<button class="lnk" data-ip="${esc(i.ip)}" title="在地球上追蹤路徑">${esc(i.ip)}</button>` : `<span title="路徑追蹤只支援 IPv4">${esc(i.ip)}</span>`}<span class="muted">:${i.port}</span></span><span class="who">${i.lan ? '<span class="muted">區域網路</span>' : i.wait ? '<span class="muted">查詢業者中</span>' : `${i.icon ? logo({ icon: i.icon, name: i.org }) : ''}<span>${esc(i.org ?? '業者不明')}${i.place ? `<span class="muted">　${esc(i.place)}</span>` : ''}${tag(i)}${i.host ? `<br><span class="muted host">${esc(i.host)}</span>` : ''}${reply(i)}</span>`}</span><span class="muted num">${i.trace && !i.lan ? `<button class="mon" data-mon="${esc(i.ip)}" data-name="${esc(name)}" aria-label="監測 ${esc(i.ip)}">監測</button> ` : ''}${i.udp != null ? `UDP ${size(i.udp)}/秒` : i.open ? `${i.open} 條連線` : '連線中'}</span></li>`;
  const html = xs.map(p => { const all = q || appAll.has(p.name), list = all ? p.items : p.items.slice(0, 5); return `<div class="app"><h3>${esc(p.name)}<span class="muted">${p.pids > 1 ? `${p.pids} 個程序，` : ''}${p.items.length} 個位址</span></h3><ul>${list.map(i => row(i, p.name)).join('')}</ul>${p.items.length > 5 && !q ? `<button class="lnk" data-more="${esc(p.name)}">${all ? '收起' : `顯示其餘 ${p.items.length - 5} 個`}</button>` : ''}</div>`; }).join('') || `<p class="note">${q ? '沒有符合的連線。' : '目前沒有對外連線。'}</p>`;
  if (html === appHtml) return;
  const f = document.activeElement?.dataset, key = f?.ip ? `[data-ip="${f.ip}"]` : f?.mon ? `[data-mon="${f.mon}"]` : f?.more ? `[data-more="${CSS.escape(f.more)}"]` : null;
  $('#apps').innerHTML = appHtml = html; if (key) $('#apps').querySelector(key)?.focus({ preventScroll: true });
}
$('#udpgo').addEventListener('click', async e => { e.target.disabled = true; try { await api(`/api/programs/udp?on=${+(apps?.udp?.state !== 'on')}`, { method: 'POST' }); } catch (x) { $('#appsum').textContent = x.message; } setTimeout(loadApps, 300); });
try { $('#appsort').value = localStorage.getItem('appsort') ?? ''; } catch { /* 無法記住時用預設 */ }
if ($('#appsort').selectedIndex < 0) $('#appsort').value = '';
$('#appsort').addEventListener('change', e => { try { localStorage.setItem('appsort', e.target.value); } catch { /* 同上 */ } renderApps(); });
$('#appq').addEventListener('input', renderApps); $('#applan').addEventListener('change', renderApps);
$('#apps').addEventListener('click', e => { const b = e.target.closest('button'); if (!b) return; if (b.dataset.ip) return openService('ip:' + b.dataset.ip); if (b.dataset.mon) return void gameDo(`ip=${b.dataset.mon}&name=${encodeURIComponent(b.dataset.name)}`).then(() => $('#game').scrollIntoView({ block: 'center' })); const n = b.dataset.more; appAll.has(n) ? appAll.delete(n) : appAll.add(n); renderApps(); });
$('#labtabs').addEventListener('click', e => { const b = e.target.closest('[data-b]'); if (!b) return; localStorage.setItem('labtab', labTab = b.dataset.b); showLab(); });
showLab();
const OUT = { checkup: '#chk', speed: '#spd', webpage: '#pg', game: '#gm', dnsbest: '#db', ipv6: '#v6' };
async function runLab(u, q = '') {
  if (u === 'speed' && lab?.metered && !confirm(`目前使用行動數據，測速最多會用掉約 ${quota(nodeNow())} MB。要繼續嗎？`)) return;
  try { lab = await api('/api/' + u + (u === 'speed' ? `?node=${nodeNow()?.id ?? 'auto'}` : q), { method: 'POST' }); } catch (x) { return void ($(OUT[u]).innerHTML = `<p class="err">${esc(x.message)}</p>`); }
  renderLab(); loadLab();
}
const verdictBox = r => `<div class="res" data-lv="${r.level}">${icon(r.level)}<div><strong>${esc(r.title)}</strong><p>${esc(r.detail)}</p></div></div>`;
const span = v => v < 1000 ? `${Math.round(v)} ms` : `${(v / 1000).toFixed(1)} 秒`;
/** 依開啟順序列出各階段，長條為所占時間 */
function pageRows(p) {
  const g = p.stages, all = [['redirect', '轉址', '被轉到其他網址'], ['dns', 'DNS 查詢', '把網址換成位址'], ['tcp', '建立連線', '與主機來回一趟'], ['tls', '加密交握', '確認憑證並加密'], ['ttfb', '等待回應', '一趟來回加上網站處理'], ['body', '下載網頁', `${p.capped ? '只量前 ' : ''}${p.bytes < 1e6 ? `${Math.max(1, Math.round(p.bytes / 1000))} KB` : `${(p.bytes / 1e6).toFixed(1)} MB`}`]].filter(x => (x[0] !== 'redirect' || p.chain.length) && (x[0] !== 'tls' || p.tls));
  const top = Math.max(...all.map(x => g[x[0]]));
  return `<table class="wf"><tbody>${all.map(([k, n, d]) => `<tr class="${g[k] === top && p.result.level !== 'good' ? 'top' : ''}"><td>${n}<br><span class="muted">${d}</span></td><td><i style="width:${(g[k] / Math.max(top, 1) * 100).toFixed(1)}%"></i></td><td class="num">${span(g[k])}</td></tr>`).join('')}</tbody></table>`;
}
function renderUse() {
  const p = lab.page, g = lab.game, sel = $('#gmsel'), now = lab.games.find(x => x.id === gameId) ?? lab.games[0];
  $('#pggo').disabled = $('#gmgo').disabled = sel.disabled = lab.running;
  $('#pggo').textContent = p?.running ? '診斷中' : '開始診斷'; $('#gmgo').textContent = g?.running ? '量測中' : '開始量測';
  if (!sel.options.length) sel.innerHTML = lab.games.map(x => `<option value="${x.id}">${esc(x.name)}</option>`).join('');
  sel.value = now.id;
  $('#gmnote').textContent = `${now.note}每個地區送出 30 個小封包，約需 10 秒。英雄聯盟、特戰英豪的伺服器不回應量測，因此沒有列出。`;
  $('#pg').innerHTML = !p ? '' : p.error ? `<p class="err">${esc(p.error)}</p>` : p.running ? `<p>${esc(p.url)}</p><p class="step">${esc(p.step)}…</p>` : `${verdictBox(p.result)}${p.stages ? pageRows(p) : ''}<p>${p.chain.length ? `${[...p.chain, p.final].map(esc).join(' → ')}` : esc(p.final)}${p.ip ? `<br><span class="muted">主機 ${esc(p.ip)}${p.org ? `（${esc(p.org)}）` : ''}${p.status ? `，HTTP ${p.status}` : ''}</span>` : ''}</p><p class="note">${when(p.at)}${p.net ? `，${esc(p.net)}` : ''}。${p.stages ? `${p.runs > 1 ? `同一頁量 ${p.runs} 次取中位數。` : ''}只計算網頁本身，不含圖片、影片和程式，瀏覽器實際開啟會更久。` : ''}${p.url.includes('/') || p.stages ? '網址中「?」後面的內容不會顯示或儲存。' : ''}</p>`;
  const old = g && !g.running && g.game !== now.id;
  $('#gm').innerHTML = !g || old ? '' : g.running ? '<p class="step">正在量測各地區…</p>' : g.error ? `<p class="err">${esc(g.error)}</p>` : `${verdictBox(g.result)}<table><thead><tr><th>地區</th><th class="num">延遲</th><th class="num" title="相鄰兩次延遲的平均差距，越小越穩定">抖動</th><th class="num">丟包</th></tr></thead><tbody>${g.rows.map(r => `<tr><td><div class="wl">${icon(r.level)}<span>${esc(r.name)}<br><span class="muted">${esc(r.label)}</span></span></div></td><td class="num">${r.ms == null ? '—' : ms(r.ms)}</td><td class="num">${r.jitter == null ? '—' : `${r.jitter.toFixed(1)} ms`}</td><td class="num">${r.ms == null ? '—' : `${Math.round(r.loss * 100)}%`}</td></tr>`).join('')}</tbody></table><p class="note">${when(g.at)}${g.net ? `，${esc(g.net)}` : ''}。延遲為中位數；適合程度依一般連線遊戲的經驗訂定，實際體驗還會受伺服器負載影響。</p>`;
}
$('#pgform').addEventListener('submit', e => { e.preventDefault(); const v = $('#pgurl').value.trim(); if (v && !lab?.running) runLab('webpage', `?url=${encodeURIComponent(v)}`); });
$('#gmsel').addEventListener('change', e => { localStorage.setItem('game', gameId = e.target.value); renderUse(); });
$('#gmgo').addEventListener('click', () => runLab('game', `?id=${$('#gmsel').value}`));
function renderNet() {
  const d = lab.dns, v = lab.v6, x = v.last;
  $('#dbgo').disabled = $('#v6go').disabled = lab.running;
  $('#dbgo').textContent = d?.running ? '比較中' : d ? '重新比較' : '開始比較'; $('#v6go').textContent = v.running ? '檢查中' : '重新檢查';
  const n = q => q == null ? '—' : ms(q);
  const best = d?.rows?.find(r => r.ip2 && r.level === 'good');
  $('#db').innerHTML = !d ? '' : d.error ? `<p class="err">${esc(d.error)}</p>` : d.running ? `<p class="step">${esc(d.step)}…</p>` : `${verdictBox(d.result)}<table><thead><tr><th>DNS</th><th class="num" title="網址在對方快取裡時的回應時間">查詢</th><th class="num" title="第一次查的網址，DNS 要再往外問">首次查詢</th><th class="num" title="連到它所分配機房的平均時間">到網站</th></tr></thead><tbody>${d.rows.map(r => `<tr${r.current ? ' class="on"' : ''}><td><div class="wl">${icon(r.level)}<span>${esc(r.name)}${r.current ? ' <span class="cur">使用中</span>' : ''}<br><span class="muted">${esc(r.ip)}，${esc(r.label)}${r.loss > 0 && r.cost != null ? `，${Math.round(r.loss * 100)}% 沒有回應` : ''}${r.note ? `，${esc(r.note)}` : ''}</span></span></div></td><td class="num">${n(r.hit)}</td><td class="num">${n(r.miss)}</td><td class="num">${n(r.cdn)}</td></tr>`).join('')}</tbody></table>
    ${best && d.result.level !== 'good' ? `<p class="note">更換方式：${state?.mobile ? `在手機的 Wi-Fi 設定把 IP 改為靜態後填入 DNS${best.dot ? `，或在「私人 DNS」填入 ${esc(best.dot)}` : ''}` : '在 Windows 的「設定 → 網路和網際網路」選擇目前的網路，編輯「DNS 伺服器指派」'}；也可以在路由器更改，全家的裝置都會套用。</p>` : ''}<p class="note">${when(d.at)}${d.net ? `，${esc(d.net)}` : ''}。依「開一個新網站要等多久」排序，「到網站」為 ${d.sites} 個常用網站的平均；差距在 15 ms 內視為相同。公司或學校的內部網站可能只能用原本的 DNS。</p>`;
  $('#v6').innerHTML = !x ? '<p class="note">尚未完成第一次檢查。</p>' : `${verdictBox(x.result)}${x.rows.length ? `<table><thead><tr><th>地區</th><th class="num">IPv4</th><th class="num">IPv6</th><th class="num">差距</th></tr></thead><tbody>${x.rows.map(r => { const g = r.v4 != null && r.v6 != null ? Math.round(r.v6 - r.v4) : null; return `<tr><td><div class="wl">${icon(r.v6 == null ? 'critical' : g > 20 && g > r.v4 * .3 ? 'warning' : 'good')}<span>${esc(r.name)}<br><span class="muted">${esc(r.org)}</span></span></div></td><td class="num">${r.v4 == null ? '連不上' : ms(r.v4)}</td><td class="num">${r.v6 == null ? '連不上' : ms(r.v6)}</td><td class="num">${g == null ? '—' : `${g > 0 ? '+' : ''}${g} ms`}</td></tr>`; }).join('')}</tbody></table>` : ''}<p class="note">${when(x.at)}。${x.ok[1] ? `最近一天檢查 ${x.ok[1]} 次，IPv6 正常 ${x.ok[0]} 次。` : ''}</p>`;
}
$('#dbgo').addEventListener('click', () => runLab('dnsbest'));
$('#v6go').addEventListener('click', () => runLab('ipv6'));
$('#todb').addEventListener('click', () => { localStorage.setItem('labtab', labTab = 'net'); showLab(); location.hash = 'lab'; });
function renderLab() {
  renderUse(); renderNet();
  const c = lab.check, s = lab.speed;
  $('#chkgo').disabled = $('#spdgo').disabled = lab.running; $('#chkgo').textContent = c?.running ? '檢查中' : c ? '重新檢查' : '開始檢查';
  $('#spdgo').textContent = s?.running ? '測試中' : s ? '重新測試' : '開始測速';
  const nd = nodeNow(), sel = $('#spdnode');
  if (sel.options.length !== lab.nodes.length) sel.innerHTML = [...new Set(lab.nodes.map(n => n.group))].map(g => `<optgroup label="${esc(g)}">${lab.nodes.filter(n => n.group === g).map(n => `<option value="${n.id}">${esc(n.name)}${n.id === 'auto' ? '' : `（${esc(n.org)}）`}</option>`).join('')}</optgroup>`).join('');
  sel.value = nd.id; sel.disabled = lab.running;
  $('#spdnote').textContent = `${nd.id === 'auto' ? '由 Cloudflare 分配最近的機房，最能反映線路本身的速度' : nd.id === 'hinet' ? '連到中華電信的公開測速檔案，反映台灣境內的速度' : `連到${nd.name}的公開測速點，結果會受距離、海纜與對方負載影響，不代表線路上限`}。${nd.up ? '' : '這個節點只能測下載。'}一次最多約 ${quota(nd)} MB，測速業者會看到你的 IP；測試期間暫停例行監測。`;
  const lines = (c?.lines ?? []).map(l => `<tr><td>${icon(ST[l.state][0])}</td><td>${esc(l.name)}<br><span class="muted">${esc(l.note)}</span></td><td class="num">${esc(l.value)}</td></tr>`).join('');
  $('#chk').innerHTML = !c ? '' : c.error ? `<p class="err">${esc(c.error)}</p>` : `${c.running ? `<p class="step">${esc(c.step)}…</p>` : `<div class="res" data-lv="${c.result.level}">${icon(c.result.level)}<div><strong>${esc(c.result.title)}</strong><p>${esc(c.result.detail)}</p></div></div><div class="seg acts"><button id="copy">複製結果</button></div>`}${lines ? `<table class="lines"><tbody>${lines}</tbody></table>` : ''}${c.running ? '' : `<p class="note">${when(c.at)}${c.net ? `，${esc(c.net)}` : ''}。複製的內容包含路由器與電信商節點的位址，不含你的對外 IP。</p>`}`;
  const big = (k, name, m) => { const now = s.running && s.phase === k; return `<div class="sp${now ? ' now' : ''}"><span>${name}</span><b>${s[k] != null ? speed(s[k]) : now ? speed(s.now ?? 0) : '—'}</b><span class="muted">${s[k] != null && s[m] != null ? `期間延遲 ${ms(s[m])}` : now ? '測試中' : k === 'up' && s.noUp ? '此節點不提供' : ''}</span></div>`; };
  const worst = s && Math.max(s.downMs ?? 0, s.upMs ?? 0) - (s.idle ?? 0);
  const say = s && !s.running && !s.error && s.idle != null ? worst < 30 ? '線路滿載時延遲幾乎沒有增加，一邊下載一邊視訊或玩遊戲不太受影響。' : worst < 100 ? `線路滿載時延遲會增加約 ${Math.round(worst)} ms，一邊下載一邊玩遊戲可能有感。` : `線路滿載時延遲會增加約 ${Math.round(worst)} ms，下載時視訊和遊戲會明顯卡頓。可在路由器開啟 QoS，或限制下載軟體的速度。` : '';
  const log = lab.speeds ?? [];
  $('#spd').innerHTML = (!s ? '' : `${s.error ? `<p class="err">${esc(s.error)}</p>` : ''}${s.error && s.down == null ? '' : `<div class="sps">${big('down', '下載', 'downMs')}${big('up', '上傳', 'upMs')}</div><p>閒置延遲 ${s.idle != null ? ms(s.idle) : '量測中'}${s.place ? `，測速點：${esc(s.place)}` : ''}${s.bytes ? `，已用 ${size(s.bytes)}` : ''}</p>${say ? `<p>${say}</p>` : ''}`}${s.running ? '<div class="seg acts"><button id="halt">停止</button></div>' : ''}`)
    + (log.length ? `<p class="sub">過去的結果</p><table><thead><tr><th>時間</th><th class="num">下載</th><th class="num">上傳</th><th class="num">閒置延遲</th></tr></thead><tbody>${log.slice(0, 10).map(x => `<tr><td>${when(x.at)}${x.place || x.net ? `<br><span class="muted">${esc([x.place, x.net].filter(Boolean).join('，'))}</span>` : ''}</td><td class="num">${speed(x.down)}</td><td class="num">${x.up == null ? '—' : speed(x.up)}</td><td class="num">${x.idle == null ? '—' : ms(x.idle)}</td></tr>`).join('')}</tbody></table>` : '');
}
$('#chkgo').addEventListener('click', () => runLab('checkup'));
$('#spdnode').addEventListener('change', e => { spdNode = e.target.value; localStorage.setItem('spdnode', spdNode); renderLab(); });
$('#spdgo').addEventListener('click', () => runLab('speed'));
$('#spd').addEventListener('click', e => { if (e.target.id === 'halt') { e.target.disabled = true; api('/api/lab/stop', { method: 'POST' }).catch(() => {}); } });
$('#chk').addEventListener('click', async e => {
  if (e.target.id !== 'copy') return;
  const b = e.target; let ok = false;
  try { await navigator.clipboard.writeText(lab.check.report); ok = true; } catch { const t = document.createElement('textarea'); t.value = lab.check.report; document.body.append(t); t.select(); ok = document.execCommand('copy'); t.remove(); }
  b.textContent = ok ? '已複製' : '無法複製'; setTimeout(() => { if (b.isConnected) b.textContent = '複製結果'; }, 2000);
});

async function loadHist() { try { hist = await api(`/api/history?hours=${hours}`); drawCharts(); } catch { /* 狀態區會顯示離線 */ } }

$('#regions').addEventListener('click', async e => {
  const b = e.target.closest('[data-t]'); if (!b) return;
  const t = state.regions.flatMap(r => r.targets).find(x => x.id === b.dataset.t), body = $('#tracebody');
  body.innerHTML = `<h2 class="wl">${logo(t)}到${esc(t.name)}的路由</h2><p>追蹤中，最長約 40 秒。</p>`; $('#trace').showModal();
  try {
    const r = await api(`/api/trace?id=${t.id}`, { method: 'POST' });
    body.innerHTML = `<h2 class="wl">${logo(t)}到${esc(t.name)}的路由</h2><p class="note">${esc(r.ip)}</p><table><thead><tr><th>跳</th><th>位址</th><th class="num">延遲</th></tr></thead>${r.hops.map(h => `<tr><td>${h.hop}</td><td>${h.ip ? `<code>${esc(h.ip)}</code>` : '<span class="muted">未回應</span>'}</td><td class="num">${h.ms == null ? '' : ms(h.ms)}</td></tr>`).join('')}</table><p class="note">延遲突然增加約 30 ms 以上的那一跳，通常就是跨海段。中間節點未回應屬常見設定，不代表故障。</p>`;
  } catch (err) { body.innerHTML = `<h2>路由追蹤失敗</h2><p>${esc(err.message)}</p>`; }
});

// ---------- 地球儀 ----------
// 預設跟隨系統；遠端桌面會讓系統回報「減少動畫」，因此提供手動開關
let motion = localStorage.getItem('motion') ? localStorage.getItem('motion') === 'on' : !matchMedia('(prefers-reduced-motion: reduce)').matches;
const motionBtn = $('#motion');
function setMotion(on) { motion = on; motionBtn.setAttribute('aria-pressed', on); root.dataset.motion = on ? 'on' : 'off'; globe?.setMotion(on); }
setMotion(motion);
motionBtn.addEventListener('click', () => { setMotion(!motion); localStorage.setItem('motion', motion ? 'on' : 'off'); });
const styleBtn = $('#style'), styleBox = $('#styles'), nameStyle = () => { const k = style, name = k === 'own' ? '自訂' : STYLES[k][0]; styleBtn.lastElementChild.textContent = $('#setstyle').textContent = name; $('meta[name=theme-color]').content = k === 'own' ? root.style.getPropertyValue('--plane') : STYLES[k][2]; for (const b of styleBox.children) { const on = b.dataset.k === k; b.setAttribute('aria-checked', on); b.tabIndex = on ? 0 : -1; b.lastElementChild.textContent = on ? k === 'own' ? '修改' : '使用中' : ''; } };
const drawStyles = () => { const o = own ?? readOwn(), v = derive(o).vars; styleBox.innerHTML = [...Object.entries(STYLES), ['own', ['自訂', '自己挑顏色與燈光', v.plane, v.pop, v.ink2, v.glow]]].map(([k, [name, text, bg, box, ink, hot]]) => `<button type="button" role="radio" data-k="${k}"><svg viewBox="0 0 54 36" aria-hidden="true"><path fill="${bg}" d="M0 0h54v36H0z"/><path fill="${box}" d="M4 10h30v22H4zM37 10h13v22H37z"/><circle cx="19" cy="21" r="8" fill="${bg}" stroke="${hot}" stroke-width="1.5"/><path stroke="${ink}" stroke-width="2" d="M4 5h18M39 14h9M39 19h9"/><path stroke="${hot}" stroke-width="2" d="M39 24h6"/></svg><span>${name}<small>${text}</small></span><em></em></button>`).join(''); nameStyle(); };
drawStyles();
function openStyles(on) { styleBox.hidden = !on; styleBtn.setAttribute('aria-expanded', on); if (!on) return; const r = styleBtn.getBoundingClientRect(); styleBox.style.top = r.bottom + 6 + 'px'; styleBox.style.right = Math.max(12, root.clientWidth - r.right) + 'px'; styleBox.style.maxHeight = innerHeight - r.bottom - 18 + 'px'; styleBox.querySelector('[aria-checked=true]').focus(); }
styleBtn.addEventListener('click', () => openStyles(styleBox.hidden));
addEventListener('pointerdown', e => { if (!styleBox.hidden && !e.target.closest('#styles,#style')) openStyles(false); });
styleBox.addEventListener('keydown', e => { const all = [...styleBox.children], i = all.indexOf(document.activeElement), d = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }[e.key]; if (d) { e.preventDefault(); all[(i + d + all.length) % all.length].focus(); } else if (e.key === 'Escape') { openStyles(false); styleBtn.focus(); } });
styleBox.addEventListener('click', e => { const k = e.target.closest('button')?.dataset.k; if (k === 'own') { openStyles(false); useStyle(k); openOwn(true); } else if (k) { openOwn(false); useStyle(k); } });
const dress = k => { const d = wear(k); nameStyle(); globe?.setStyle(root.dataset.style, d?.globe); return d; };
addEventListener('storage', e => { if (e.key === 'style' || e.key === 'styleown') { own = null; dress(savedStyle()); } }); // 動態桌布跟著主視窗換
function useStyle(next) {
  if (next === style) return;
  localStorage.setItem('style', next);
  // 沒有手動設定過動態效果時，選以動畫為主的風格就一併開啟
  if (['holo', 'radar', 'aurora', 'rgb', 'own'].includes(next) && !localStorage.getItem('motion')) setMotion(true);
  motion && next !== 'own' && document.startViewTransition ? document.startViewTransition(() => { dress(next); }) : dress(next);
}
// 自訂風格的面板；一邊調整，畫面一邊跟著變
const ownBox = $('#own'), ownIn = k => ownBox.querySelector(`[data-o=${k}]`);
ownIn('base').innerHTML = Object.entries(STYLES).map(([k, x]) => `<option value="${k}">${x[0]}</option>`).join('');
function drawOwn() {
  const d = dress('own'), lights = ['aurora', 'rgb'].includes(own.base);
  for (const e of ownBox.querySelectorAll('[data-o]')) { const v = own[e.dataset.o]; if (e.value !== String(v)) e.value = v; const t = e.nextElementSibling; if (t) t.textContent = e.type === 'color' ? v : e.dataset.o === 'speed' ? `${v.toFixed(1)} 倍` : `${Math.round(v * 100)}%`; }
  $('#ownlight').hidden = !lights; $('#ownduo').hidden = own.light !== 'duo'; $('#ownnote').innerHTML = [...d.notes, ...(lights ? motion ? [] : ['「動態效果」目前關閉，開啟後燈光才會流動。'] : ['底稿選「極光」或「RGB」時，還能調整流動的燈光。'])].join('<br>');
}
function openOwn(on) { ownBox.hidden = !on; if (!on) return; useStyle('own'); drawOwn(); const y = Math.max(12, styleBtn.getBoundingClientRect().bottom + 6); ownBox.style.top = y + 'px'; ownBox.style.maxHeight = innerHeight - y - 12 + 'px'; ownIn('base').focus({ preventScroll: true }); }
const keepOwn = () => { localStorage.setItem('styleown', JSON.stringify(own)); drawStyles(); };
ownBox.addEventListener('input', e => {
  const k = e.target.dataset.o; if (!k) return;
  // 沒改過顏色時，換底稿就一併換成該風格的顏色
  if (k === 'base' && own.glow === STYLES[own.base][5] && own.bg === STYLES[own.base][2]) [own.glow, own.bg] = [STYLES[e.target.value][5], STYLES[e.target.value][2]];
  own[k] = e.target.type === 'range' ? +e.target.value : e.target.value; drawOwn();
});
ownBox.addEventListener('change', keepOwn);
ownBox.addEventListener('keydown', e => { if (e.key === 'Escape') { openOwn(false); styleBtn.focus(); } });
$('#ownclose').addEventListener('click', () => { openOwn(false); styleBtn.focus(); });
$('#ownreset').addEventListener('click', () => { own = clean({ base: own.base }, STYLES); drawOwn(); keepOwn(); });
$('#ownopen').addEventListener('click', () => openOwn(true));
async function loadMap() {
  try {
    const [m, land] = await Promise.all([api('/api/map'), api('/land.json')]);
    if (!m.cables.length) return void setTimeout(loadMap, 5000);
    map = m; globe = new Globe($('#map canvas'), { land, ...m, onHover, motion, style: root.dataset.style }); if (style === 'own') dress('own'); globe.onClick = h => { if (h?.stop && liveSpots().spots.some(s => s.key === h.stop)) pickSpot(h.stop); if (h?.mark) side === 'hosting' ? pickHost(h.mark, true) : pickOutage(h.mark); if (h?.storm) seeStorm(); if (h?.sat != null) pickSat(h.sat); if (worldOn()) { pickedCable = h?.cable && h.cable !== pickedCable ? h.cable : null; natBar(true); renderSpecs(); drawRoute(false); } }; applyNation(abroadNow()); paintCables(); renderRoutes(); drawRoute(false); if (wall) startShow();
    // 路網約需 0.2 秒建立，等畫面先出來
    setTimeout(() => { try { net = network(m.cables, land); drawRoute(false); } catch { /* 沒有路網時仍以弧線表示 */ } }, 600);
  } catch { setTimeout(loadMap, 5000); }
}
const cableFaults = id => (state?.faults?.faults ?? []).filter(f => f.mapId === id);
function paintCables() {
  if (!globe || !state) return;
  const all = globe.shown0 === 'world', own = all ? map.cables : cur()?.cables ?? (abroadNow() && ['faults', 'specs'].includes(side) ? [] : map.cables.filter(c => c.tw)), ids = new Set(own.map(c => c.id));
  const status = Object.fromEntries(own.map(c => { const f = cableFaults(c.id); return [c.id, c.planned ? 'plan' : f.some(x => x.kind === 'cut') ? 'cut' : f.length ? 'partial' : all ? tint(c.id) : c.to && !c.to.length ? 'dom' : 'ok']; }));
  const best = r => { const xs = r.targets.map(t => t.rtt).filter(x => x != null); return xs.length ? Math.min(...xs) : null; };
  const data = { status, faults: (state.faults?.faults ?? []).filter(f => !abroadNow() || !globe.shown0 || globe.shown0 === 'home' || ids.has(f.mapId)), nodes: state.regions.filter(r => NODE_AT[r.id]).map(r => ({ id: r.id, name: r.name, state: r.state, rtt: best(r), at: NODE_AT[r.id] })) };
  const key = JSON.stringify(data); if (key !== painted) { painted = key; globe.setData(data); }
}
function onHover(h, e) {
  if (!h) return hideTip();
  if (h.stop) { const s = liveSpots().spots.find(x => x.name === h.stop); return s ? showTip(e, `<strong>${esc(s.name)}</strong><br>${liveBy(s).slice(0, 8).map(([n, xs]) => `${esc(n)}：${esc([...new Set(xs.map(x => x.item.org ?? x.item.ip))].join('、'))}`).join('<br>')}`) : hideTip(); }
  if (h.sat != null) { const s = fleet?.sats[h.sat]; return s ? showTip(e, `<strong>${esc(s.name)}</strong><br>${KINDS[s.kind]}，離地 ${satKm(fleet.at(h.sat)).toLocaleString()} 公里`) : hideTip(); }
  if (h.storm) { const s = stormList().find(x => x.id === h.storm); return s ? showTip(e, `<strong>${esc(WX.stormName(s.name))}</strong><br>${stormSpan(s)}`) : hideTip(); }
  if (h.mark && side === 'hosting') { const c = hostCity(h.mark), d = COLO.get(h.mark); return c ? showTip(e, `<strong>${esc(c.name)}</strong><br>${c.parts.map(x => `${CLOUDS[x.p].name}${x.open.length ? `：${hostWord(x.open)}` : ''}`).join('<br>')}`) : d ? showTip(e, `<strong>${esc(d.name)}</strong><br>Cloudflare 據點，${coloWord(d.id)}`) : hideTip(); }
  if (h.mark) { const o = state.outages?.list.find(x => x.cc === h.mark); return o ? showTip(e, `<strong>${esc(countryName(o.cc))}</strong><br>${outText(o)}`) : hideTip(); }
  if (h.fault) { const x = h.fault; return showTip(e, `<strong>${esc(x.name)}</strong><br>${esc(x.detail)}<br>${x.since} 起，${esc(x.retiring ? `預計 ${x.eta} 除役` : `預計 ${x.eta ?? x.etaText} 修復`)}`); }
  if (h.node) return showTip(e, `<strong>${esc(h.node.name)}</strong> ${ST[h.node.state][1]}<br>最低延遲 ${ms(h.node.rtt)}`);
  if (h.landing) return showTip(e, `登陸站：${esc(h.landing.name)}`);
  const x = nationCable(h.cable) ?? map.cables.find(q => q.id === h.cable), fs = cableFaults(h.cable), here = state.cables.find(q => q.id === x.id);
  showTip(e, `<strong>${esc(x.name)}</strong><br>${x.planned ? `規劃中${x.rfs ? `，預計 ${x.rfs} 年啟用` : ''}` : `${capLine(here ?? x)}${x.rfs ? `<br>${x.rfs} 年啟用` : ''}${fs.length ? fs.map(q => `<br>${esc(q.name)}：${esc(q.detail)}`).join('') : here ? '<br>無通報障礙' : '<br>沒有障礙資料'}`}`);
}
const press = (box, b) => box.querySelectorAll('button').forEach(x => x.setAttribute('aria-pressed', x === b));
$('#views').addEventListener('click', e => { if (!VIEWS[e.target.dataset.v]) return; if (e.target.dataset.v === 'tw' && abroadNow() && ['faults', 'specs'].includes(side)) return void (globe && flyNation(true)); press($('#views'), e.target); applyNation(false); globe?.fly(e.target.dataset.v); });
$('#zoom').addEventListener('click', e => { const f = +e.target.dataset.z; if (f) globe?.zoom(f); });
$('#ranges').addEventListener('click', e => { if (!e.target.dataset.h) return; press($('#ranges'), e.target); hours = +e.target.dataset.h; loadHist(); });

// ---------- 全螢幕展示 ----------
const mapHome = $('#map'), mapSpot = document.createElement('div'); // 外層有動畫，固定定位會受限，展示時移到最外層
const wall = new URLSearchParams(location.search).has('wall'); // 動態桌布的視窗：一直播放，不能操作
let showWas = null, showTick = null, idle = null, awake = null;
const showCap = {
  world: () => ['全球海纜', `${map.cables.length} 條海纜，其中 ${state.cables.filter(c => c.regions?.length && !c.planned).length} 條連到台灣`, []],
  nation: () => {
    const n = nationName(nation), d = cur(), live = d?.cables.filter(c => !c.planned) ?? [];
    if (abroadNow()) { const to = new Map(); for (const c of live) for (const k of c.to) to.set(k, (to.get(k) ?? 0) + 1); return [`${n}海纜`, d ? `${live.filter(c => c.to.length).length} 條國際海纜，直達 ${to.size} 國` : '讀取海纜資料中', [...to].sort((a, b) => b[1] - a[1]).slice(0, 6).map(([k, v]) => [nationName(k), `${v} 條`])]; }
    const g = new Map(); for (const f of state.faults?.faults ?? []) { const k = f.code ?? f.name; g.set(k, [f.name, f.kind === 'cut' || g.get(k)?.[2] === 'critical' ? '斷纜' : '部分受損', f.kind === 'cut' || g.get(k)?.[2] === 'critical' ? 'critical' : 'warning']); }
    return ['台灣海纜', state.faults ? (g.size ? `目前 ${g.size} 條海纜障礙中` : '目前沒有海纜障礙') : '尚未取得障礙資料', [...g.values()]];
  },
  live: () => { const { spots, lost } = liveSpots(), n = new Set([...spots.flatMap(s => s.list), ...lost].map(x => x.program)).size, away = spots.filter(s => !s.home); return ['即時連線', `${n} 個程式，${away.length ? `連到國外 ${away.length} 個地點` : '都在台灣境內'}`, spots.map(s => [s.name, liveBy(s).map(x => x[0]).slice(0, 3).join('、')])]; },
  sats: () => { const n = k => satUp.filter(x => fleet.sats[x.i].kind === k).length; return ['衛星', `${fleet.sats.length.toLocaleString()} 顆衛星的目前位置`, [['台灣上空', ''], ...Object.entries(KINDS).map(([k, t]) => [t, `${n(k)} 顆`])]]; },
  space: () => { const d = state.space, lv = (k, t) => [t, d[k] ? `${k.toUpperCase()}${d[k]}` : '無', d[k] ? WX.grade(d[k]) : undefined]; return ['太空天氣', d.g ? `${WX.G[d.g]}發生中` : '目前沒有地磁風暴', [lv('g', '地磁風暴'), lv('r', '短波通訊中斷'), lv('s', '太陽輻射風暴'), ['三天內預報', WX.G[WX.peak(d.kp)]]]]; },
  storms: () => { const l = stormList().filter(s => s.on && trackOf(s.id)); return ['颱風與海纜', `西北太平洋有 ${l.length} 個颱風或熱帶低壓`, l.flatMap(s => { const n = nearOf(s.id); return [[WX.stormName(s.name), WX.POWER[trackOf(s.id).points.filter(p => !p[4]).at(-1)?.[3]]?.[0] ?? '', 'warning'], ...(n ? [['預測最接近台灣', `${Math.round(n.tw.km / 10) * 10} 公里`], ['附近的海纜', `${n.cables.length} 條`]] : [])]; })]; },
  hosting: () => { const l = cities(state.hosting), bad = l.filter(c => c.level !== 'good'); return ['雲端機房', bad.length ? `${bad.length} 個地區有官方通報的問題` : `${l.length} 個城市的機房都沒有通報問題`, bad.map(c => [c.name, c.parts.filter(x => x.open.length).map(x => `${CLOUDS[x.p].name} ${hostWord(x.open)}`).join('、'), c.level])]; },
  outages: () => { const l = state.outages?.list, now = l?.filter(o => !o.until) ?? [], past = l?.filter(o => o.until) ?? []; return ['全球斷網', !l ? '尚未取得資料' : now.length ? `${now.length} 個國家的網路中斷中` : '目前沒有國家大規模斷網', [...now.map(o => [countryName(o.cc), `剩 ${Math.round(o.now * 100)}%`, outLevel(o)]), ...past.map(o => [countryName(o.cc), `${when(o.until)} 恢復`])]]; },
};
const showList = () => playlist({ mobile: state.mobile, places: liveSpots().spots.filter(s => !s.home).length, sats: fleet?.sats.length, space: !!state.space, storms: stormList().filter(s => s.on && trackOf(s.id)).length, hosting: !!state.hosting });
const put = (e, html) => { if (e.dataset.html !== html) e.innerHTML = e.dataset.html = html; };
function showScene() {
  const s = player.scene, side0 = { world: 'faults', nation: 'faults', live: 'live', outages: 'outages', sats: 'sats', space: 'space', storms: 'storms', hosting: 'hosting' }[s];
  hideTip(); setSide(side0);
  if (s === 'world') { press($('#views'), $('#views [data-v=globe]')); applyNation(false); globe.goto([globe.lon, 14, .42]); globe.setAuto({ turn: 4 }); }
  if (s === 'nation') { press($('#views'), $('#views [data-v=tw]')); applyNation(false); abroadNow() ? flyNation(true) : globe.fly('asia'); globe.setAuto({ sway: 7 }); }
  if (s === 'live') globe.setAuto({ sway: 16 });
  if (s === 'sats') { globe.goto([globe.lon, 18, .4]); globe.setAuto({ turn: 4 }); }
  if (s === 'hosting') { globe.goto([globe.lon, 18, .46]); globe.setAuto({ turn: 4 }); }
  if (s === 'space') { globe.goto([globe.lon, 52, .46]); globe.setAuto({ turn: 4 }); }
  if (s === 'storms') { globe.frameOn(stormList().filter(x => x.on && trackOf(x.id)).flatMap(x => trackOf(x.id).points.map(p => [p[1], p[2]]))); globe.setAuto({ sway: 8 }); }
  if (s === 'outages') { const o = state.outages?.list.some(o => !o.until); globe.setAuto(o ? { sway: 14 } : { turn: 4 }); }
  drawRoute(s === 'live'); drawShow();
}
function drawShow() {
  if (!player) return;
  const now = performance.now(), d = new Date();
  if (player.update(showList(), now)) return showScene();
  if (player.progress(now) >= 1) { player.go(1, now); return showScene(); }
  const [title, sub, rows] = showCap[player.scene](), room = Math.max(3, Math.floor((innerHeight * .5 - 110) / 30)), more = rows.length > room ? rows.length - room + 1 : 0;
  put($('#scap'), `<h2>${esc(title)}</h2><p>${esc(sub)}</p><ul>${rows.slice(0, more ? room - 1 : room).map(r => `<li>${r[2] ? icon(r[2]) : ''}<strong>${esc(r[0])}</strong><span>${esc(r[1])}</span></li>`).join('')}${more ? `<li><span>另有 ${more} 項</span></li>` : ''}</ul>`);
  $('#sclock').textContent = d.toLocaleTimeString('zh-TW', { hour: '2-digit', minute: '2-digit', hour12: false }); $('#sday').textContent = d.toLocaleDateString('zh-TW', { month: 'long', day: 'numeric', weekday: 'long' });
  put($('#sstate'), state.verdict ? icon(state.verdict.level) + esc(state.verdict.title) : '');
  put($('#sdots'), player.list.map((k, i) => `<i class="${i === player.i ? 'on' : ''}"></i>`).join('')); $('#sdots .on')?.style.setProperty('--p', player.progress(now));
}
function wake() { clearTimeout(idle); root.dataset.show = 'on'; idle = setTimeout(() => { if (player && player.held == null) root.dataset.show = 'idle'; }, 3000); }
async function startShow() {
  if (player || !globe || !state) return;
  showWas = { side, view: $('#views [aria-pressed=true]')?.dataset.v, cable: pickedCable, at: [globe.lon, globe.lat, globe.z], page: page() };
  pickedCable = null; player = new Player(showList(), performance.now()); $('#show').hidden = false; wake(); mapHome.replaceWith(mapSpot); document.body.append(mapHome); globe.setBig(true); showScene(); showTick = setInterval(drawShow, 500);
  $('#wallgo').hidden = state.mini == null; $('#wallgo').textContent = state.wall ? '關閉桌布' : '設為桌布';
  loadSats(true);
  if (wall) { root.dataset.show = 'idle'; clearTimeout(idle); globe.pace = 45; loadApps(); return; }
  if (state.mini != null) { sessionStorage.setItem('full', 1); api('/api/full?on=1', { method: 'POST' }).catch(() => {}); } else document.documentElement.requestFullscreen?.().catch(() => {});
  loadApps(); navigator.wakeLock?.request('screen').then(l => { player ? awake = l : l.release(); }, () => {}); // 播放時不讓螢幕自動關閉
}
function endShow() {
  if (!player || wall) return;
  clearInterval(showTick); clearTimeout(idle); player = null; $('#show').hidden = true; mapSpot.replaceWith(mapHome); delete root.dataset.show; hideTip(); globe.setBig(false); awake?.release().catch(() => {}); awake = null;
  if (state.mini != null) { sessionStorage.removeItem('full'); api('/api/full?on=0', { method: 'POST' }).catch(() => {}); } else if (document.fullscreenElement) document.exitFullscreen().catch(() => {});
  const w = showWas; setSide(w.side); if (w.view) { press($('#views'), $(`#views [data-v=${w.view}]`)); applyNation(false); } pickedCable = w.cable; if (side === 'specs') renderSpecs(); drawRoute(false); globe.goto(w.at);
}
$('#showgo').addEventListener('click', startShow);
$('#show').addEventListener('click', e => { const s = e.target.dataset.s; if (!s) return; const now = performance.now(); if (s === 'end') return endShow(); if (s === 'wall') { api(`/api/wall?on=${+!state.wall}`, { method: 'POST' }).then(loadState, () => {}); return endShow(); } if (s === 'hold') { player.pause(now); e.target.textContent = player.held == null ? '暫停' : '繼續'; wake(); } else { player.go(s === 'next' ? 1 : -1, now); showScene(); } });
addEventListener('pointermove', () => { if (player) wake(); }); addEventListener('pointerdown', () => { if (player) wake(); });
addEventListener('keydown', e => { if (!player || document.querySelector('dialog[open]')) return; if (e.key === 'Escape') endShow(); if (e.key === 'ArrowRight' || e.key === 'ArrowLeft') { player.go(e.key === 'ArrowRight' ? 1 : -1, performance.now()); showScene(); } });
document.addEventListener('fullscreenchange', () => { if (!document.fullscreenElement) endShow(); });
addEventListener('hashchange', () => { if (player && page() !== 'overview') endShow(); });

areas = await api('/countries.json').catch(() => [['東亞', [[HOME, '台灣']]]]);
if (!areas.some(a => a[1].some(c => c[0] === nation))) nation = HOME;
fillNation(); showPage(); await loadState();
if (sessionStorage.getItem('full')) { sessionStorage.removeItem('full'); api('/api/full?on=0', { method: 'POST' }).catch(() => {}); } // 展示中重新整理時恢復視窗
 if (abroadNow()) setNation(nation); await loadHist(); loadMap();
setInterval(loadState, 10000); setInterval(loadHist, 30000);
