# NetWatch 海外連線監測

在本機持續量測台灣到海外的連線與 DNS，並對照官方海纜障礙公告，協助判斷「慢」的原因是本機、ISP、國際路徑還是 DNS。

目前版本：1.3.1，更新內容見 [CHANGELOG.md](CHANGELOG.md)。

- 直接使用：到 [Releases](https://github.com/E1024181016/NetWatch/releases) 下載 `NetWatch-版本.exe`，雙擊即可，不需安裝 .NET 或 Node.js（Windows 10／11 64 位元）。設定與監測資料存於 `%LOCALAPPDATA%\NetWatch`，要移除時結束監測後刪除該資料夾與 EXE 即可
- 從原始碼安裝：先安裝 Node.js 24 以上與 .NET 8 SDK，再執行 `desktop\build.bat` 產生 `NetWatch.exe`
- 自行編譯的資料夾版：雙擊 `NetWatch.exe`。需要 .NET 8 桌面執行階段與 Microsoft Edge；若有 `runtime\node.exe` 會優先使用，否則使用系統安裝的 Node.js
- 關閉視窗後會留在系統匣繼續監測；要停止請在系統匣圖示按右鍵選「結束監測」
- 狀態改變、海纜新增障礙或修復日期變更時，會跳出 Windows 通知
- 瀏覽器模式：執行 `start.bat`（需安裝 Node.js 24 以上），再開啟 http://127.0.0.1:8787
- 重新編譯桌面應用：`desktop\build.bat`（需 .NET 8 SDK，並先結束 NetWatch）
- 打包單一 EXE：執行 `desktop\pack.ps1`，產生於 `dist\`
- 畫面分為總覽、服務障礙、區域延遲、DNS、事件五頁；分頁上的數字是異常項目數，事件頁則是未讀數
- 記錄檔：`data\netwatch.log`
- 測試：`node --test`

## 監測內容

| 項目 | 方法 | 頻率 |
|---|---|---|
| 9 個區域、19 個端點 | TCP 443 握手，每回合 2 次 | 30 秒 |
| DNS 解析器、根與頂級網域 | UDP 53 直接查詢，含未快取查詢、改寫與內網位址檢查 | 60 秒 |
| 到 16 個海外端點的路由 | 遞增 TTL 的 ping，比對電信商與經過國家 | 15 分鐘 |
| 28 個常用服務（Facebook、LINE、YouTube 等） | HTTPS 分段計時，並讀取有提供的官方狀態 | 60 秒／5 分鐘 |
| DNS 封鎖（CloudFront 等 16 個共用平台） | 向台灣的公共 DNS 查主網域與隨機子網域，比對 TWNIC 封鎖位址 | 180 秒 |
| 警政署停止解析清單 | 政府資料開放平臺資料集 176455 | 每天 |
| 海纜障礙與計畫性維修 | 數位發展部網頁 | 30 分鐘 |
| 台灣 BGP 路由與網段存活 | IODA API | 10 分鐘 |
| 海纜路線 | TeleGeography（CC BY-NC-SA，僅限非商業使用） | 7 天 |

## 判讀規則（`lib/analyze.mjs`）

- 無法連線：連續 3 回合全部失敗
- 品質下降：近 10 回合丟包達 20% 且比平時多 15 個百分點（尚無平時值時門檻為 50%），或延遲超過平時的 1.4 倍且多出 20 ms。平時值為 7 天中位數
- 路由改變：出現新的電信商或國家，同時失去原有的，且連續 2 次確認。節點不回應不算；24 小時內改變超過 3 次視為多重路徑，不再通報
- 服務障礙：連續 3 次連線失敗或 5xx，或官方通報重大障礙。403、404 代表伺服器有回應，不算障礙；過半服務同時失敗視為自己的網路問題，不逐一通報
- 區域異常需過半端點異常，避免把單一業者故障當成海纜問題

## 設定（`config.json`，修改後需重啟）

- `regions`、`dns`：增減端點與解析器
- `routeIntervalMin`：路由追蹤間隔（分鐘），0 為關閉
- `blocking`：要檢查的共用平台與額外的 DNS
- `services`：增減服務。`official` 可省略；`statuspage` 類型適用於提供 `/api/v2/summary.json` 的狀態頁
- `webhookUrl`：建議寫在 `config.local.json`（不會進版本庫；單一 EXE 版放在 `%LOCALAPPDATA%\NetWatch`，可從系統匣「開啟資料夾」進入），例如 `{ "webhookUrl": "https://…" }`。填入 Discord 或 Slack 的 webhook，狀態改變、海纜新增障礙、修復日期變更時會通知
- `host`：預設只允許本機開啟。改為 `0.0.0.0` 後區網內任何人都能查看，本程式沒有登入機制

資料存於 `data/netwatch.db`，量測保留 30 天。

## 限制

- 延遲變化與海纜障礙同時出現，不等於有因果關係；一般使用者端無法直接得知封包走哪條海纜
- 路由只看得到去程。城市由路由器主機名稱推測，可能過時；AWS 等業者的內部節點多半不回應。為辨識電信商，會把路徑上的公開節點位址送往 DNS 查詢（Team Cymru），不含你的對外 IP
- 服務實測只看首頁有沒有回應，偵測不到登入、傳訊息或動態載入等 App 內部問題。Meta 官方狀態只涵蓋商業平台，LINE 只涵蓋 API；未採用 Downdetector，因為它拒絕自動存取
- 量測結果只代表這台電腦所用的 ISP
- 數發部沒有提供 API，本程式解析其網頁。網頁改版時會顯示更新失敗並保留舊資料
