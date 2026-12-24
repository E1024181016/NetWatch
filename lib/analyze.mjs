export const median = xs => {
  const s = xs.filter(x => x != null).sort((a, b) => a - b);
  return s.length ? s[s.length >> 1] : null;
};
export const MIN_BASELINE = 20;

/** rows：由新到舊 [{rtt, sent, lost}]；baseline：{value, n} */
export function evaluateTarget(rows, baseline) {
  if (!rows.length) return { state: 'learning', rtt: null, loss: null, baseline: null };
  const recent = rows.slice(0, 10);
  const sent = recent.reduce((s, r) => s + r.sent, 0);
  const loss = sent ? recent.reduce((s, r) => s + r.lost, 0) / sent : 0;
  const rtt = median(rows.slice(0, 5).map(r => r.rtt));
  const base = baseline?.n >= MIN_BASELINE ? baseline.value : null;
  const out = { rtt, loss, baseline: base };
  if (rows.length >= 3 && rows.slice(0, 3).every(r => r.rtt == null)) return { ...out, state: 'down' };
  if (sent >= 20 && loss >= (base == null ? 0.5 : Math.max(0.2, (baseline.loss ?? 0) + 0.15))) return { ...out, state: 'degraded', reason: `丟包 ${Math.round(loss * 100)}%` };
  if (base == null) return { ...out, state: 'learning' };
  if (rtt != null && rtt > base * 1.4 && rtt > base + 20) return { ...out, state: 'degraded', reason: `延遲 ${Math.round(rtt)} ms，平時 ${Math.round(base)} ms` };
  return { ...out, state: 'ok' };
}

/** 單一端點異常多半是該業者的問題，需過半端點異常才視為整區異常 */
export function evaluateRegion(states) {
  const down = states.filter(s => s === 'down').length;
  const bad = down + states.filter(s => s === 'degraded').length;
  if (states.length && down === states.length) return 'down';
  if (bad > states.length / 2) return 'degraded';
  if (bad) return 'partial';
  return states.every(s => s === 'learning') ? 'learning' : 'ok';
}

export function evaluateDns(rows, baseline) {
  if (!rows.length) return { state: 'learning', ms: null, freshMs: null };
  const last = rows.slice(0, 3), ms = median(rows.slice(0, 5).map(r => r.ms)), freshMs = median(rows.slice(0, 5).map(r => r.freshMs));
  const out = { ms, freshMs, baseline: baseline?.n >= MIN_BASELINE ? baseline.value : null };
  if (last.length === 3 && last.every(r => r.ok === 0)) return { ...out, state: 'down', reason: '連續 3 次無回應' };
  if (last.length >= 2 && last.slice(0, 2).every(r => r.hijack)) return { ...out, state: 'degraded', reason: '不存在的網域遭改寫' };
  if (last.length >= 2 && last.slice(0, 2).every(r => r.bogus?.length)) return { ...out, state: 'degraded', reason: `${last[0].bogus.join('、')} 回應內網位址` };
  if (last.length >= 2 && last.slice(0, 2).every(r => r.ok < r.total)) return { ...out, state: 'degraded', reason: `部分解析失敗：${last[0].failed.join('、')}` };
  if (out.baseline != null && ms != null && ms > Math.max(out.baseline * 3, out.baseline + 80)) return { ...out, state: 'degraded', reason: `回應 ${Math.round(ms)} ms，平時 ${Math.round(out.baseline)} ms` };
  return { ...out, state: 'ok' };
}

const LEARNING = { level: 'learning', title: '正在建立基準值', detail: '約需 15 分鐘才能判斷延遲是否異常。連線中斷不需等待，連續 3 回合失敗就會告警。' };

/** regions：[{id,name,domestic,state}]；dns：[{group,state}]；gateway：true/false/null；faults：進行中的國際海纜障礙 */
export function diagnose({ regions, dns, gateway, faults = [] }) {
  const tw = regions.find(r => r.domestic);
  const intl = regions.filter(r => !r.domestic);
  const down = intl.filter(r => r.state === 'down'), slow = intl.filter(r => r.state === 'degraded');
  const bad = [...down, ...slow], names = xs => xs.map(r => r.name).join('、');
  const recursive = dns.filter(d => d.group !== 'auth');
  const dnsDown = recursive.filter(d => d.state === 'down');

  if (regions.every(r => r.state === 'learning')) return LEARNING;
  if (tw?.state === 'down' && down.length === intl.length) {
    return gateway === false
      ? { level: 'critical', title: '本機或區域網路斷線', detail: '連預設閘道都無法到達，與海纜或 ISP 無關。請檢查網路線、Wi-Fi 或路由器。' }
      : { level: 'critical', title: 'ISP 連線中斷', detail: '境內與海外端點全部無法連線，但預設閘道沒有異常。問題可能在數據機、線路或 ISP。' };
  }
  if (down.length === intl.length && intl.length) return { level: 'critical', title: '海外連線全面中斷', detail: '境內仍可連線，所有海外區域都無法到達。問題在國際出口。' };
  const related = faults.filter(f => f.regions?.some(id => bad.some(r => r.id === id))).map(f => f.code || f.name);
  const hint = related.length ? `通往這些區域且目前有障礙的海纜：${[...new Set(related)].join('、')}。兩者時間相近時可能有關，但無法僅由延遲證實。` : '目前官方公告中沒有通往這些區域的海纜障礙。';
  if (tw?.state === 'down' || tw?.state === 'degraded') return { level: 'serious', title: '境內連線異常', detail: `${tw.state === 'down' ? '境內端點無法到達' : '境內端點品質下降'}${bad.length ? `，海外的${names(bad)}也受影響` : ''}。應先排查 ISP 或本地線路，而非海纜。` };
  if (bad.length >= 2 || down.length) return { level: down.length ? 'critical' : 'serious', title: `${names(bad)}連線${down.length ? '中斷或異常' : '品質下降'}`, detail: `境內正常，問題出在國際路徑。${hint}` };
  if (recursive.length && dnsDown.length === recursive.length) return { level: 'critical', title: 'DNS 全面失效', detail: 'IP 連線正常，但所有解析器都沒有回應。UDP 53 可能遭阻擋。' };
  if (dns.some(d => d.system && d.state === 'down')) return { level: 'serious', title: '系統使用的 DNS 沒有回應', detail: 'IP 連線正常。可先改用下方表格中狀態正常的解析器。' };
  if (slow.length) return { level: 'warning', title: `${names(slow)}連線品質下降`, detail: `${intl.some(r => r.state === 'learning') ? '其他區域仍在建立基準值。' : '其他海外區域沒有整區異常。'}${hint}` };
  const dnsBad = dns.filter(d => d.state === 'down' || d.state === 'degraded');
  if (dnsBad.length) return { level: 'warning', title: '部分 DNS 異常', detail: `海外連線正常。異常的解析器：${dnsBad.map(d => d.name).join('、')}。` };
  if (regions.some(r => r.state === 'learning')) return LEARNING;
  return { level: 'good', title: '海外連線正常', detail: faults.length ? `目前有 ${new Set(faults.map(f => f.code || f.name)).size} 條國際海纜障礙中，但各區域延遲都與平時相近。平時值取自最近 7 天，若障礙發生得更早，其影響已包含在內。` : '所有海外區域與 DNS 都在平時範圍內。' };
}
