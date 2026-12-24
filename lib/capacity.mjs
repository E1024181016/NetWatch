/** 公開的設計容量（Tbps），是整個系統最多能傳的量，不是目前流量。查不到可靠來源的不列 */
const W = 'https://en.wikipedia.org/wiki/';
export const CAPACITY = {
  topaz: { tbps: 240, src: 'https://blog.google/intl/en-ca/company-news/technology/introducing-topaz/' },
  apricot: { tbps: 190, more: true, src: 'https://engineering.fb.com/2021/08/15/connectivity/apricot-subsea-cable' },
  'pacific-light-cable-network-plcn': { tbps: 144, src: W + 'Pacific_Light_Cable_Network' },
  'southeast-asia-japan-cable-2-sjc2': { tbps: 126, more: true, src: 'https://www.nec.com/en/press/202507/global_20250718_03.html' },
  'new-cross-pacific-ncp-cable-system': { tbps: 70, src: W + 'New_Cross_Pacific_Cable_System' },
  faster: { tbps: 60, src: W + 'FASTER_(cable_system)' },
  'asia-pacific-gateway-apg': { tbps: 54, src: W + 'Asia_Pacific_Gateway' },
  'taiwan-strait-express-1-tse-1': { tbps: 6.4, src: W + 'TSE-1' },
  'trans-pacific-express-tpe-cable-system': { tbps: 5.12, old: true, src: W + 'Trans-Pacific_Express' },
};
