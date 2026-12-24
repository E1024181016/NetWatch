import { monitorEventLoopDelay } from 'node:perf_hooks';

/**
 * TLS 交握很吃 CPU，會讓同時進行的延遲量測虛增數十毫秒。
 * light：對時間敏感的量測，可彼此並行；heavy：加密連線，等 light 結束才開始。
 */
export function createGate(maxWait = 15e3) {
  let light = 0, heavy = null;
  const sleep = t => new Promise(r => setTimeout(r, t));
  return {
    light: fn => async () => { while (heavy) await heavy; light++; try { return await fn(); } finally { light--; } },
    async heavy(fn) {
      for (const t0 = Date.now(); (light || heavy) && Date.now() - t0 < maxWait;) await sleep(50);
      const run = Promise.resolve().then(fn), mine = heavy = run.then(() => {}, () => {});
      try { return await run; } finally { if (heavy === mine) heavy = null; }
    },
  };
}

/** 量測期間主執行緒若卡頓，數值會虛增，因此作廢重測；最後一次仍卡頓就照用，避免完全沒有資料 */
export async function steady(fn, { limitMs = 40, tries = 3, pause = 1500, onRetry } = {}) {
  for (let i = 1; ; i++) {
    const m = monitorEventLoopDelay({ resolution: 5 }); m.enable();
    await new Promise(f => setTimeout(f, 25)); // 等計時器開始運作，否則會漏掉一開始的卡頓
    const r = await fn(); await new Promise(f => setImmediate(f)); m.disable();
    const lag = m.max / 1e6;
    if (lag <= limitMs || i >= tries) return r;
    onRetry?.(lag); await new Promise(f => setTimeout(f, pause));
  }
}
