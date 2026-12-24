import net from 'node:net';
import dgram from 'node:dgram';
import dns from 'node:dns';
import { randomInt, randomBytes } from 'node:crypto';
import { execFile } from 'node:child_process';

const RETRANSMIT_MS = 1000; // Windows/Linux 的首次 SYN 重送為 1 秒，超過代表第一個封包遺失

export function tcpConnect(ip, port = 443, timeout = 2500, refusedIsAlive = false) {
  return new Promise(resolve => {
    const t0 = performance.now();
    const sock = net.connect({ host: ip, port });
    const done = rtt => { clearTimeout(timer); sock.destroy(); resolve(rtt); };
    const timer = setTimeout(() => done(null), timeout);
    sock.once('connect', () => done(performance.now() - t0));
    sock.once('error', e => done(refusedIsAlive && e.code === 'ECONNREFUSED' ? performance.now() - t0 : null));
  });
}

/** 每回合兩次 TCP 握手；rtt 取較小者，lost 計入逾時與 SYN 重送。 */
export async function probeTarget(ip, port = 443) {
  const rtts = [];
  let lost = 0;
  for (let i = 0; i < 2; i++) {
    const r = await tcpConnect(ip, port);
    if (r === null) lost++;
    else { if (r >= RETRANSMIT_MS) lost++; rtts.push(r); }
  }
  return { rtt: rtts.length ? Math.min(...rtts) : null, sent: 2, lost };
}

export function defaultGateway() {
  if (process.platform !== 'win32') return Promise.resolve(null);
  return new Promise(resolve => execFile('route.exe', ['print', '0.0.0.0'], { windowsHide: true, encoding: 'latin1' }, (err, out) => {
    if (err) return resolve(null);
    const rows = [...out.matchAll(/^\s*0\.0\.0\.0\s+0\.0\.0\.0\s+(\d+\.\d+\.\d+\.\d+)\s+\d+\.\d+\.\d+\.\d+\s+(\d+)/gm)];
    rows.sort((a, b) => a[2] - b[2]);
    resolve(rows[0]?.[1] ?? null);
  }));
}

/** ICMP 優先（不受防火牆關閉連接埠影響），ping.exe 的結束代碼不受語系影響，但「無法連線」也可能回 0，故再檢查 TTL=。 */
export function ping(ip) {
  return new Promise(resolve => execFile('ping.exe', ['-n', '1', '-w', '1500', ip], { windowsHide: true, encoding: 'latin1' },
    (err, out) => resolve(!err && /TTL=/i.test(out))));
}

// ---------- DNS ----------
const RCODES = ['NOERROR', 'FORMERR', 'SERVFAIL', 'NXDOMAIN', 'NOTIMP', 'REFUSED'];

export function encodeQuery(id, name, type, recurse) {
  const head = Buffer.alloc(12);
  head.writeUInt16BE(id, 0);
  head.writeUInt16BE(recurse ? 0x0100 : 0, 2);
  head.writeUInt16BE(1, 4);
  const labels = name.split('.').filter(Boolean).map(l => Buffer.concat([Buffer.from([l.length]), Buffer.from(l, 'ascii')]));
  return Buffer.concat([head, ...labels, Buffer.from([0, 0, type, 0, 1])]);
}

function skipName(buf, o) {
  while (true) {
    const len = buf[o];
    if (len === undefined) throw new RangeError('truncated');
    if (len === 0) return o + 1;
    if ((len & 0xc0) === 0xc0) return o + 2;
    o += len + 1;
  }
}

export function decodeResponse(buf) {
  const flags = buf.readUInt16BE(2);
  const out = { id: buf.readUInt16BE(0), rcode: RCODES[flags & 15] ?? `RCODE${flags & 15}`, a: [], truncated: !!(flags & 0x200) };
  if (!(flags & 0x8000)) throw new Error('not a response');
  let o = 12;
  for (let i = buf.readUInt16BE(4); i > 0; i--) o = skipName(buf, o) + 4;
  for (let i = buf.readUInt16BE(6); i > 0 && o < buf.length; i--) {
    o = skipName(buf, o);
    if (o + 10 > buf.length) break;
    const type = buf.readUInt16BE(o), len = buf.readUInt16BE(o + 8);
    o += 10;
    if (type === 1 && len === 4 && o + 4 <= buf.length) out.a.push([...buf.subarray(o, o + 4)].join('.'));
    o += len;
  }
  return out;
}

export function dnsQuery(server, name, { type = 1, recurse = true, timeout = 2500 } = {}) {
  return new Promise(resolve => {
    const id = randomInt(65536);
    const sock = dgram.createSocket(server.includes(':') ? 'udp6' : 'udp4');
    const t0 = performance.now();
    let finished = false;
    const done = r => { if (finished) return; finished = true; clearTimeout(timer); sock.close(); resolve(r); };
    const timer = setTimeout(() => done({ status: 'TIMEOUT', ms: null, a: [] }), timeout);
    sock.on('error', () => done({ status: 'NETERR', ms: null, a: [] }));
    sock.on('message', msg => {
      try {
        const r = decodeResponse(msg);
        if (r.id === id) done({ status: r.rcode, ms: performance.now() - t0, a: r.a });
      } catch { /* 忽略格式錯誤的封包 */ }
    });
    // connect 讓核心只接受來自該伺服器的回應
    sock.connect(53, server, err => { if (err) return done({ status: 'NETERR', ms: null, a: [] }); sock.send(encodeQuery(id, name, type, recurse)); });
  });
}

export function isBogon(ip) {
  const [a, b] = ip.split('.').map(Number);
  return a === 0 || a === 10 || a === 127 || a >= 224 || (a === 169 && b === 254) || (a === 172 && b >= 16 && b < 32) ||
    (a === 192 && b === 168) || (a === 100 && b >= 64 && b < 128) || (a === 198 && (b === 18 || b === 19));
}

const mid = xs => { const s = xs.filter(x => x != null).sort((a, b) => a - b); return s.length ? s[s.length >> 1] : null; };

export async function probeResolver(ip, domains) {
  // 隨機子網域不可能在快取中，用來量測真正往外遞迴的時間；有 A 紀錄代表 NXDOMAIN 遭改寫
  const random = `nw-${randomBytes(6).toString('hex')}.example.com`;
  const [fresh, ...rs] = await Promise.all([dnsQuery(ip, random), ...domains.map(d => dnsQuery(ip, d))]);
  const failed = domains.filter((_, i) => rs[i].status !== 'NOERROR' || !rs[i].a.length);
  const bogus = domains.filter((_, i) => rs[i].a.some(isBogon));
  return {
    total: domains.length, ok: domains.length - failed.length, ms: mid(rs.map(r => r.ms)),
    freshMs: ['NOERROR', 'NXDOMAIN'].includes(fresh.status) ? fresh.ms : null,
    hijack: fresh.a.length > 0, failed, bogus,
  };
}

export async function probeAuthoritative(ip, zone) {
  const r = await dnsQuery(ip, zone, { type: 2, recurse: false });
  return { total: 1, ok: r.status === 'NOERROR' ? 1 : 0, ms: r.ms, freshMs: null, hijack: false, failed: r.status === 'NOERROR' ? [] : [zone], bogus: [] };
}

export function systemResolvers() {
  return [...new Set(dns.getServers().map(s => s.replace(/^\[(.+)\](:\d+)?$/, '$1').replace(/^(\d+\.\d+\.\d+\.\d+):\d+$/, '$1')))];
}

export async function resolveHost(host) {
  const r = new dns.promises.Resolver({ timeout: 2500, tries: 1 });
  try { return (await r.resolve4(host))[0]; } catch { /* 系統 DNS 失敗時改用公用 DNS */ }
  for (const s of ['168.95.1.1', '8.8.8.8']) {
    const q = await dnsQuery(s, host);
    if (q.a.length) return q.a[0];
  }
  return null;
}

export function traceroute(ip) {
  return new Promise(resolve => execFile('tracert.exe', ['-d', '-h', '20', '-w', '700', ip], { windowsHide: true, encoding: 'latin1', timeout: 60000 }, (_e, out) => resolve(parseTracert(out ?? ''))));
}

export function parseTracert(out) {
  return out.split(/\r?\n/).filter(l => /^\s*\d+\s+(<?\d+ ms|\*)/.test(l)).map(l => {
    const ms = [...l.matchAll(/<?(\d+) ms/g)].map(m => +m[1]);
    return { hop: parseInt(l, 10), ms: ms.length ? Math.min(...ms) : null, ip: l.match(/(\d+\.\d+\.\d+\.\d+)/)?.[1] ?? null };
  });
}
