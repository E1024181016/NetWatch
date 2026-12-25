// 全螢幕展示：地球放大到整個畫面，輪流播放各種內容
const SPAN = 20000; // 每個畫面停留的時間

/** 這一輪要播放的畫面；沒有內容的略過 */
export function playlist({ mobile, places, sats, storms, space, hosting }) { return ['world', 'nation', ...(!mobile && places ? ['live'] : []), ...(sats ? ['sats'] : []), ...(space ? ['space'] : []), ...(storms ? ['storms'] : []), 'outages', ...(hosting ? ['hosting'] : [])]; }
/** 目前畫面播放的進度；換到下一個時從頭計算 */
export class Player {
  constructor(list, now) { this.list = list; this.i = 0; this.at = now; this.held = null; }
  get scene() { return this.list[this.i]; }
  progress(now) { return Math.min(1, ((this.held ?? now) - this.at) / SPAN); }
  go(step, now) { this.i = (this.i + step + this.list.length) % this.list.length; this.at = now; if (this.held != null) this.held = now; }
  /** 內容增減時停在同一個畫面，該畫面消失才換下一個 */
  update(list, now) { const was = this.scene; this.list = list; const i = list.indexOf(was); if (i >= 0) { this.i = i; return false; } this.i %= list.length; this.at = now; return true; }
  pause(now) { if (this.held == null) this.held = now; else { this.at += now - this.held; this.held = null; } }
}
