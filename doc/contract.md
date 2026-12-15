# 模組契約

> 規格：ycpss91255-lab/pipeline_scheduler#2｜架構決策：ycpss91255-lab/vision_system#1（D2、D9、D11、D12、D14、D17、D29、D30、D32、D40、D44、D46、D47、D50）｜node 規範：`ros_node-rs/doc/node-spec.md`（ros_node-rs#2）
>
> 本文件的格式已全部定案（2026-12-08）。原本的規格缺口與定案結果集中在文末「已定案紀錄」。

排程器（`pipeline_scheduler`）與所有模組之間的契約，共四項接點：

1. ROS 2 訊息套件 `pipeline_scheduler_msgs`：指揮與接線公告（D44、D47）
2. `module.toml`：模組宣告自己的輸入、輸出與讀取的請求參數（D32）
3. 排程器 `config.toml`：步驟、外部輸入、接線、觸發模式、時限、輸出（D11、D12、D14、D44）
4. 接線公告在 node 參數分層中的位置（D46、D50）

排程器是通用元件（D2）：本契約**不依賴** `vision_interfaces`，下文的 vision 型別只是範例。資料直接在模組之間傳，不經過排程器（D44）；排程器只比對型別字串，不認得任何資料型別。請求參數（`params`）是少量控制值，不是資料，因此 D44 仍成立。

---

## 1. 訊息套件 `pipeline_scheduler_msgs`（D47）

套件位於 repo 根目錄 `pipeline_scheduler_msgs/`（ament_cmake＋rosidl），依賴 `builtin_interfaces` 與 `diagnostic_msgs`（`KeyValue`）。命名與欄位規則照 Autoware message-guidelines（node-spec「採用的外部規範」）。

列舉值用 `uint8` 常數，**從 1 起編；`0` 保留為「未設定」，收到 0 視為無效訊息**。

| 型別 | 用途 |
|---|---|
| `srv/Run` | 使用端請求排程器跑一次 pipeline |
| `msg/StepCommand` | 排程器指揮模組跑某一步 |
| `msg/StepStatus` | 模組回報步驟狀態；action log 來源 |
| `msg/Wiring` | 接線公告（完整接線表） |
| `msg/WiringEntry` | `Wiring` 的元素 |

### 1.1 `srv/Run` — 使用端請求排程器跑一次 pipeline

| 方向 | 欄位 | 型別 | 說明 |
|---|---|---|---|
| 請求 | `pipeline` | `string` | 要跑的 pipeline 名稱（`config.toml` 的 `[pipeline].name`）。一個排程器可管多條 pipeline；名稱不存在 → `accepted=false` |
| 請求 | `outputs` | `string[]` | 要哪些輸出（`[[output]].name`）；空＝全部（D29）。排程器依此往回推，只跑需要的步驟 |
| 請求 | `deadline_ms` | `uint32` | 整個請求的時限（毫秒）；`0`＝用 `[pipeline] timeout_ms`，因此每個請求都有時限 |
| 請求 | `params` | `diagnostic_msgs/KeyValue[]` | 請求參數（例：`storage_level`）。排程器原樣放進每個 `StepCommand.params`。每個 key 都必須由這條 pipeline 用到的某個模組在 `[request_params]` 宣告，否則 `accepted=false`，`reason` 指出該 key |
| 回應 | `request_id` | `string` | 排程器產生的請求編號，在排程器整個生命週期與重啟之間唯一。step 不得假設其格式。使用端不產生。`accepted == false` 時為空字串 |
| 回應 | `accepted` | `bool` | 是否受理 |
| 回應 | `reason` | `string` | 不受理的原因（例：未知的 pipeline、未知的 output 名稱、未宣告的請求參數）；受理時為空字串 |

範例影像（prompt）**不經過** `Run`：它們以名稱發布在 transient local topic 上，是 pipeline 的外部輸入（`config.toml` 的 `[[input]]`），不帶 request_id。兩組範例 A、B（D40）用同一模組的兩個步驟實例（`seg_a`、`seg_b`），各接自己的 prompt topic；排程器不分發資料（D44）。

```text
# srv/Run.srv
string pipeline
string[] outputs
uint32 deadline_ms
diagnostic_msgs/KeyValue[] params
---
string request_id
bool accepted
string reason
```

範例：

```sh
ros2 service call /vision/pipeline_scheduler/run pipeline_scheduler_msgs/srv/Run \
  "{pipeline: demo, outputs: ['2d'], deadline_ms: 0, params: [{key: storage_level, value: '2'}]}"
# response: request_id='r-000042', accepted=True, reason=''
```

### 1.2 `msg/StepCommand` — 排程器告訴模組「這個請求要跑你這步」

| 欄位 | 型別 | 說明 |
|---|---|---|
| `request_id` | `string` | 請求編號；`CONTINUOUS` 時為啟動該持續模式的請求編號 |
| `step` | `string` | 步驟名稱（`config.toml` 的 `[[step]].name`）。所有步驟共用一個 topic，node 只處理 `step` 等於自己參數 `scheduler.step` 的訊息 |
| `mode` | `uint8` | `ONCE=1`：跑一次；`CONTINUOUS=2`：持續跑；`STOP=3`：停止；`0`＝未設定（無效訊息） |
| `params` | `diagnostic_msgs/KeyValue[]` | `Run.params` 原樣轉送。模組只讀自己 `[request_params]` 宣告的 key |
| `timeout_ms` | `uint32` | 這一步允許的時間（毫秒）＝ min(該步 `timeout_ms`（有寫時）, 請求剩餘時間＝期限 − 送出當下)，由排程器在送出指令時計算；排程器送出的值一定大於 0（到期限時請求先判逾時，不再送指令），超過 `uint32` 上限時取上限。`ONCE` 等待輸入配對最多這麼久（見 5.3）；`0`＝不等待（輸入已到齊就執行，否則立即 `FAILED`）。`CONTINUOUS`／`STOP` 不使用 |
| `skipped_inputs` | `string[]` | 這次不會送達的輸入 port（分支匯合時，未被選到的分支步驟所接的輸入）；模組不等這些 port，直接用其餘輸入執行。空陣列＝所有輸入都會送達 |

排程器啟動時，等到 `~/step_command` 的 publisher 已配對的 subscription 數達到所有步驟的總數，或等滿 5 秒，就向每個 realtime 步驟送出第一則 `CONTINUOUS`。排程器每 1 秒重送一次 `CONTINUOUS`，沿用相同的 `request_id`（`continuous-<step>`）。收到該步驟以同一個 `request_id` 回報的任何狀態，就停止對該步驟重送。即使第一筆 `STARTED` 遺失，後續的 `DONE`、`FAILED`、`TIMEOUT` 或 `SKIPPED` 也能停止重送。重送間隔的精度受 `scheduler.tick_ms` 限制。

若仍未收到狀態，排程器每重送 10 次就以 ROS log 警告一次，列出步驟名稱與累計重送次數，並繼續重送。重送和警告都不寫入 action log。

排程器在 action log 中將停止重送的那筆狀態的 `detail` 設為 `resends=<N>`，N 是該步驟的重送次數，不含首次送出。若模組有填寫 `detail`，則記為 `resends=<N>; <模組 detail>`。若首筆狀態不是 `STARTED`，耗時從首次送出指令起算。排程器不再記錄同一步驟和同一個 `request_id` 的後續 `STARTED`。

所有 realtime 步驟收到與目前持續模式相同 `request_id` 的 `CONTINUOUS` 時，都要忽略這則指令（見 5.2）。

```text
# msg/StepCommand.msg
# mode: 0 = unset (treated as an invalid message).
uint8 ONCE=1
uint8 CONTINUOUS=2
uint8 STOP=3

string request_id
string step
uint8 mode
diagnostic_msgs/KeyValue[] params
uint32 timeout_ms
string[] skipped_inputs
```

範例：

```yaml
request_id: r-000042
step: seg_a
mode: 1   # ONCE
params: [{key: storage_level, value: "2"}]
timeout_ms: 1000
skipped_inputs: []
```

### 1.3 `msg/StepStatus` — 模組回報，也是 action log 的來源（D44 第 3 點）

| 欄位 | 型別 | 說明 |
|---|---|---|
| `request_id` | `string` | 對應的請求編號 |
| `step` | `string` | 步驟名稱 |
| `state` | `uint8` | `STARTED=1`、`DONE=2`、`FAILED=3`、`TIMEOUT=4`、`SKIPPED=5`；`0`＝未設定（無效訊息） |
| `detail` | `string` | `FAILED`／`TIMEOUT`／`SKIPPED` 時寫明原因；`DONE` 時可列出被跳過的項目（模組部分項目失敗時跳過它們、其餘照樣輸出，仍回報 `DONE`）。realtime 步驟停止重送時，由排程器在 action log 的 `detail` 開頭加上 `resends=<N>`（見 1.2）。其他情況可留空 |
| `duration_ms` | `uint32` | 從 `STARTED` 到這次回報的耗時；`STARTED` 時為 0。action log 中沒收到 `STARTED` 的 realtime 步驟，從第一次送出指令起算（見 1.2） |
| `stamp` | `builtin_interfaces/Time` | 回報時間 |

請求是否逾時（`TIMEOUT`）由排程器依 `timeout_ms` 判定。

```text
# msg/StepStatus.msg
# state: 0 = unset (treated as an invalid message).
uint8 STARTED=1
uint8 DONE=2
uint8 FAILED=3
uint8 TIMEOUT=4
uint8 SKIPPED=5

string request_id
string step
uint8 state
string detail
uint32 duration_ms
builtin_interfaces/Time stamp
```

範例：

```yaml
request_id: r-000042
step: seg_a
state: 3   # FAILED
detail: "input 'image' has no message"
duration_ms: 12
stamp: {sec: 1796745600, nanosec: 0}
```

### 1.4 `msg/Wiring` ＋ `msg/WiringEntry` — 接線公告（D46 第 4 層）

ROS IDL 不支援匿名結構陣列，`entries` 需要一個元素型別，因此另有 `WiringEntry`（issue 只列四個型別，這是第五個）。

`Wiring`：

| 欄位 | 型別 | 說明 |
|---|---|---|
| `entries` | `WiringEntry[]` | 這次公告的**完整**接線表（不是增量），取代前一份 |

`WiringEntry`：

| 欄位 | 型別 | 說明 |
|---|---|---|
| `step` | `string` | 這個 port 所屬的步驟名稱；node 以參數 `scheduler.step`（部署參數檔設定）得知自己是哪一步，同一模組的多個實例因此可區分 |
| `port` | `string` | port 名稱，對應 node 的 `~/input/<port>` 或 `~/output/<port>`；同一模組的 port 名稱在 inputs、outputs 之間唯一，因此不需要方向欄位 |
| `topic` | `string` | 實際 topic，絕對名稱 |

接線表的內容由 contract crate 的 `wiring_table(config, ns)` 產生：每個有接上的 (步驟, port) 一筆，依 config 順序：先是每條 wire 的兩端（同一輸出分岔時只列一次），再是 `[[input]]` 接的輸入（外部 topic），最後是只被 `[[output]]` 取用的輸出 port（產生的 topic）。

```text
# msg/WiringEntry.msg
string step
string port
string topic

# msg/Wiring.msg
WiringEntry[] entries
```

範例見第 4 章。

### 1.5 topic、service 名稱與 QoS

排程器 node 名稱 `pipeline_scheduler`，照 node-spec 用 private 名稱、可改 namespace。所有 endpoint 明確設定 QoS（node-spec「QoS」）。

| 名稱 | 種類 | 方向 | QoS |
|---|---|---|---|
| `~/run` | service `Run` | 使用端 → 排程器 | service 預設 |
| `~/step_command` | topic `StepCommand` | 排程器 → 模組（一個 topic，模組依 `step` 過濾） | reliable、volatile、keep last 10 |
| `~/step_status` | topic `StepStatus` | 模組 → 排程器 | reliable、volatile、keep last 100 |
| `~/wiring` | topic `Wiring` | 排程器 → 模組 | reliable、**transient local**、keep last 1 |
| `~/action_log` | topic `StepStatus` | 排程器 → 使用端（action log） | reliable、volatile、keep last 100 |

`~/action_log` 是排程器的 action log（D44）：每個請求每一步的狀態與耗時，一筆一則 `StepStatus`，同樣的紀錄也寫成 JSON Lines 檔。它跟模組回報用的 `~/step_status` 分開，模組不訂閱它，排程器的紀錄就不會回流成模組的回報。

模組 node 以參數 `scheduler.node`（排程器 node 的全名，例 `/vision/pipeline_scheduler`；在部署參數檔給值，程式不寫預設值）找到這些 endpoint：`<scheduler.node>/step_command`、`<scheduler.node>/step_status`、`<scheduler.node>/wiring`。值必須是以 `/` 開頭、結尾不是 `/` 的絕對名稱，否則 node 啟動時報錯並指出參數名稱。

資料 topic 的名稱由排程器依**輸出端**產生：`/<排程器 ns>/<pipeline>/<step>/<port>`（contract crate 的 `wire_topics(config, ns)`）。一個輸出 port 只有一個 topic：同一個輸出接多條 wire 時共用同一個 topic；`[[wire]] topic` 可覆寫，但同一輸出的所有 wire 必須都寫相同的 `topic` 或都不寫，否則是接線錯誤。

---

## 2. `module.toml`（D32）

每個模組在自己的 repo 宣告輸入、輸出與讀取的請求參數，排程器據此檢查接線與請求。不是 ROS param，不進參數分層（D50）。

| 鍵 | 必填 | 說明 |
|---|---|---|
| `[module].name` | 是 | 模組名稱，等於 node 名稱 |
| `[[inputs]].port` | 是 | 輸入 port 名稱；node 端為 `~/input/<port>` |
| `[[inputs]].type` | 是 | 訊息型別，只接受 `<package>/msg/<Type>` |
| `[[outputs]].port` | 是 | 輸出 port 名稱；node 端為 `~/output/<port>` |
| `[[outputs]].type` | 是 | 同上 |
| `[request_params].keys` | 否 | 這個模組讀取的 `Run.params` key（字串陣列）；省略整個 `[request_params]`＝不讀任何請求參數 |

規則（contract crate 實作）：

- 型別格式：只接受 `<pkg>/msg/<Type>`，三段都不可為空，中間必須是 `msg`；解析時就檢查，錯誤訊息含該字串（例：`pkg/Type`、`pkg/srv/X` 都會被拒）。
- 型別比對：**字串完全相同**才算相符（例：`vision_interfaces/msg/Frame` 與 `other_msgs/msg/Frame` 不相符）。
- 不接受未知欄位（打錯鍵名直接解析失敗）。
- 名稱不可為空：`[module].name`、`port`、`type`、`[request_params].keys` 的每個 key 都不可為空字串。
- port 名稱在同一模組內唯一：inputs 與 outputs 之間不可同名（解析錯誤）；同一邊重複由接線檢查回報。
- 沒有輸入或沒有輸出的模組可省略對應的陣列（例：相機只有輸出）。
- 排程器如何找到這些檔案：`config.toml` 的 `[modules] paths`；contract crate 的 API 只收已解析的 `ModuleSpec` 清單。

範例（issue 原樣）：

```toml
[module]
name = "vision_depth"

[[inputs]]
port = "segmentation"
type = "vision_interfaces/msg/SegmentationResult"

[[outputs]]
port = "geometry"
type = "vision_interfaces/msg/ObjectGeometry"
```

範例（兩個輸入，模組名示意）：

```toml
[module]
name = "seggpt_rs"

[[inputs]]
port = "frame"
type = "vision_interfaces/msg/Frame"

[[inputs]]
port = "prompt"
type = "vision_interfaces/msg/Prompt"

[[outputs]]
port = "segmentation"
type = "vision_interfaces/msg/SegmentationResult"
```

錯誤範例（解析失敗：某個 port 缺 `type`）：

```toml-invalid
[module]
name = "broken"

[[inputs]]
port = "image"
```

錯誤範例（解析失敗：型別不是 `<pkg>/msg/<Type>`；input 與 output 同名）：

```toml-invalid
[module]
name = "broken"

[[inputs]]
port = "image"
type = "demo_msgs/Frame"

[[outputs]]
port = "image"
type = "demo_msgs/msg/Frame"
```

---

## 3. 排程器 `config.toml` 接線格式（D11、D12、D14、D44）

| 區塊 | 鍵 | 必填 | 說明 |
|---|---|---|---|
| `[pipeline]` | `name` | 是 | pipeline 名稱，`Run.pipeline` 用它 |
| | `mode` | 是 | `realtime`（持續跑）或 `on_request`（按請求觸發）；步驟的預設值（D11、D12） |
| | `timeout_ms` | 是 | 請求的預設時限（毫秒，必須大於 0）；`Run.deadline_ms = 0` 時使用。程式裡沒有預設值，缺少或為 0 就是設定錯誤 |
| | `select_by` | 否 | 依請求選分支時要看的 `Run.params` key（D17） |
| | `default_branch` | 寫了 `select_by` 時必填 | `Run.params` 沒帶 `select_by` 的 key 時使用的分支 |
| `[modules]` | `paths` | 否 | `module.toml` 所在路徑的陣列；整個 `[modules]` 可省略 |
| `[[step]]` | `name` | 是 | 步驟名稱；`StepCommand.step`／`StepStatus.step`／`WiringEntry.step` 與 node 參數 `scheduler.step` 用它 |
| | `module` | 是 | 對應某份 `module.toml` 的 `[module].name` |
| | `mode` | 否 | 覆寫 `pipeline.mode`（D12）；省略時等於 `pipeline.mode` |
| | `after` | 否 | 額外的先後順序（不帶資料的依賴），值為步驟名稱陣列 |
| | `timeout_ms` | 否 | 這一步的時限（毫秒，有寫就必須大於 0）；由排程器判定逾時 |
| | `branch` | 否 | 這一步所屬的分支值；省略時不屬於任何分支，每個請求都執行 |
| `[[input]]` | `name` | 是 | pipeline 外部輸入的名稱（例：範例影像、相機） |
| | `topic` | 是 | 外部 topic，絕對名稱 |
| | `type` | 是 | 訊息型別 `<pkg>/msg/<Type>` |
| | `to` | 是 | `<步驟>.<輸入 port>` |
| `[[wire]]` | `from` | 是 | `<步驟>.<輸出 port>` |
| | `to` | 是 | `<步驟>.<輸入 port>` |
| | `topic` | 否 | 覆寫產生的 topic 名稱（不可為空字串）；同一輸出的所有 wire 必須一致 |
| `[[output]]` | `name` | 是 | 對外輸出名稱，`Run.outputs` 用它（D14、D29） |
| | `from` | 是 | `<步驟>.<輸出 port>` |

步驟用 `[[step]]` 陣列＋`name`（D12 的 `[step.<name>]` 寫法的細化），便於保序。

**步驟名稱在整個排程器內唯一**：一個排程器可載入多條 pipeline，但所有步驟共用一個 `StepCommand` topic，node 以 `scheduler.step` 認領自己的步驟，因此不同 pipeline 也不可有同名步驟。`check_wiring` 一次只看一份 config，只檢查單一 pipeline 內的重複；跨 pipeline 的唯一性由載入多條 pipeline 的排程器負責。

解析規則（`PipelineConfig::from_toml_str`）：

- 不接受未知欄位（打錯鍵名直接解析失敗）。
- `[pipeline] timeout_ms` 必填；`[pipeline] timeout_ms` 與 `[[step]] timeout_ms` 都不可為 0（0 不是時限；「用預設值」只在 `Run.deadline_ms = 0` 表達）。
- 名稱不可為空：`pipeline.name`、`step.name`、`step.module`、`input.name`、`input.topic`、`wire.topic`（有寫時）、`output.name` 都不可為空字串。
- `[[input]].type` 只接受 `<pkg>/msg/<Type>`。
- `mode` 只能是 `realtime` 或 `on_request`。
- endpoint 寫成 `<步驟>.<port>`，在第一個 `.` 切開，兩邊都不可為空。

分支選擇（D17；`PipelineConfig::from_toml_str` 一併檢查）：

- `select_by`、`default_branch`、`branch` 有寫時都不可為空字串。
- 寫了 `select_by` 就必須寫 `default_branch`，且 `default_branch` 至少要等於一個步驟的 `branch`。
- 沒寫 `select_by` 卻寫了 `default_branch` 是錯誤。
- 沒寫 `select_by` 卻有步驟寫了 `branch` 是錯誤。
- 分支步驟依賴另一個分支的步驟（經由 wire 或 after）是錯誤；依賴同一分支或沒寫 `branch` 的步驟可以。
- realtime 步驟（自己寫的或沿用 `pipeline.mode`）寫了 `branch` 是錯誤：realtime 步驟不屬於任何請求。
- 執行時：取 `Run.params` 中 `select_by` 的值，沒帶就用 `default_branch`；沒寫 `branch` 的步驟一律執行，`branch` 不符的步驟標 SKIPPED（同 D29）；值不屬於任何分支時不指揮任何步驟，所有步驟標 SKIPPED，請求以 FAILED 結束。`select_by` 的 key 視同已宣告的請求參數。
- 執行時：`Run.outputs` 指定的 output 若由寫了 `branch` 的步驟產生，而該 `branch` 不是選到的分支，就拒絕請求（`accepted=false`），reason 寫出該 output 與選到的分支；不屬任何分支的 output 照常執行。值不屬於任何分支時先依上一條處理，不適用本條。

接線檢查規則（`check_wiring`；`check_pipeline` 另外回傳警告）：

1. 型別相符：`wire.from` 的輸出型別 ＝ `wire.to` 的輸入型別；`[[input]].type` ＝ 它接的輸入型別（字串完全相同）。
2. 引用存在：`wire`／`input`／`output`／`after` 引用的步驟存在；`step.module` 找得到 `module.toml`；`wire.from`、`output.from` 是該模組的輸出 port，`wire.to`、`input.to` 是輸入 port。錯誤指出位置（`wire[i]`、`input "<name>"`、`output "<name>"`、`after of step "<name>"`）。
3. 每個輸入都有接：由 `[[wire]]` 或 `[[input]]` 接。
4. 同一輸入只接一次（wire 與 input 合計）。
5. 步驟名稱、輸出名稱不可重複。
6. wire 與 `after` 合起來不可成環（錯誤）。
7. `on_request` 步驟的輸出不可接到 `realtime` 步驟（錯誤）；`realtime` → `on_request` 允許（按請求的步驟拿最新一筆）。
8. 一個輸出 port 只有一個 topic：從同一輸出出發的 wire，`topic` 必須全部相同或全部省略。
9. 一個輸出可接多個輸入（分岔）；一步可有多個輸入來自不同步（同步，D2）。
10. 不在任何 `[[output]]` 上游（經由 wire 或 `after`）的步驟：**警告**，不是錯誤（`check_pipeline` 的 `warnings`）。
11. 一次回報所有錯誤；每則錯誤指出步驟與 port（驗收關卡）。

topic 唯一檢查（`check_topics(config, ns)`；預設 topic 含排程器 ns，因此要傳 ns）：

1. 兩個不同的輸出 port 不可落在同一個 topic（覆寫成同名，或覆寫撞到另一個 port 的預設名稱，包含只被 `[[output]]` 取用的 port）。
2. 輸出 port 的 topic 不可等於任何 `[[input]]` 的 topic。
3. 同一個 port 被 wire 與 `[[output]]` 同時取用，只算一個 topic，不算撞名。

請求參數檢查（`check_request_params(config, modules, keys)`）：每個 key 都必須由這條 pipeline 的步驟用到的某個模組在 `[request_params]` 宣告，或是 `select_by` 的 key；一次回報所有未宣告的 key。排程器據此對 `Run` 回 `accepted=false`。

### 3.1 完整範例（可通過檢查）

小 pipeline：`src` 的畫面分岔給 `seg_a`、`seg_b`，兩者各接自己的範例 topic（外部輸入），`cmp` 等兩者到齊後比較。型別用示意的 `demo_msgs`。

用到的三份 `module.toml`：

```toml
[module]
name = "camera"

[[outputs]]
port = "frame"
type = "demo_msgs/msg/Frame"
```

```toml
[module]
name = "seg"

[request_params]
keys = ["seg_threshold"]

[[inputs]]
port = "image"
type = "demo_msgs/msg/Frame"

[[inputs]]
port = "prompt"
type = "demo_msgs/msg/Prompt"

[[outputs]]
port = "mask"
type = "demo_msgs/msg/Mask"
```

```toml
[module]
name = "cmp"

[request_params]
keys = ["storage_level"]

[[inputs]]
port = "left"
type = "demo_msgs/msg/Mask"

[[inputs]]
port = "right"
type = "demo_msgs/msg/Mask"

[[outputs]]
port = "result"
type = "demo_msgs/msg/Result"
```

`config.toml`：

```toml
[pipeline]
name = "demo"
mode = "on_request"
timeout_ms = 3000            # Run.deadline_ms = 0 時用這個

[modules]
paths = ["modules/camera", "modules/seg", "modules/cmp"]

[[step]]
name = "src"
module = "camera"
mode = "realtime"            # 前處理持續跑，按請求的步驟拿最新一幀（D12）

[[step]]
name = "seg_a"
module = "seg"
timeout_ms = 1000

[[step]]
name = "seg_b"
module = "seg"               # 同一模組第二個實例
timeout_ms = 1000

[[step]]
name = "cmp"
module = "cmp"

# 外部輸入：範例 A、B 以名稱發布在 transient local topic
[[input]]
name = "prompt_a"
topic = "/vision/prompt/a"
type = "demo_msgs/msg/Prompt"
to = "seg_a.prompt"

[[input]]
name = "prompt_b"
topic = "/vision/prompt/b"
type = "demo_msgs/msg/Prompt"
to = "seg_b.prompt"

# 分岔：src.frame 接兩個輸入（共用同一個 topic）
[[wire]]
from = "src.frame"
to   = "seg_a.image"

[[wire]]
from = "src.frame"
to   = "seg_b.image"

# 同步：cmp 的兩個輸入來自不同步，兩者到齊才跑
[[wire]]
from = "seg_a.mask"
to   = "cmp.left"

[[wire]]
from = "seg_b.mask"
to   = "cmp.right"
topic = "/vision/demo/mask_b"   # 覆寫產生的名稱

[[output]]
name = "2d"
from = "cmp.result"

[[output]]
name = "mask_a"              # 也可取中間步驟的輸出
from = "seg_a.mask"
```

以 `ns = "vision"` 產生的 topic：`src.frame` → `/vision/demo/src/frame`、`seg_a.mask` → `/vision/demo/seg_a/mask`、`seg_b.mask` → `/vision/demo/mask_b`（覆寫）、`cmp.result` → `/vision/demo/cmp/result`（只被 `[[output]]` 取用）。

### 3.2 vision 第一版（格式示意）

外部輸入（範例影像）以 `[[input]]` 表達。`frame_source`、`mask_compare` 的 `module.toml` 尚未寫，因此這份 config 能解析，但要等那兩份 `module.toml` 出現才能通過接線檢查。

```toml
[pipeline]
name = "vision_v1"
mode = "on_request"
timeout_ms = 5000

[[step]]
name = "src"
module = "frame_source"
mode = "realtime"

[[step]]
name = "seg_a"
module = "seggpt_rs"

[[step]]
name = "seg_b"
module = "seggpt_rs"         # 同一模組第二個實例

[[step]]
name = "cmp"
module = "mask_compare"

[[step]]
name = "depth"
module = "vision_depth"

[[input]]
name = "prompt_a"
topic = "/vision/prompt/a"
type = "vision_interfaces/msg/Prompt"
to = "seg_a.prompt"

[[input]]
name = "prompt_b"
topic = "/vision/prompt/b"
type = "vision_interfaces/msg/Prompt"
to = "seg_b.prompt"

[[wire]]
from = "src.frame"
to   = "seg_a.frame"

[[wire]]
from = "src.frame"
to   = "seg_b.frame"

[[wire]]
from = "seg_a.segmentation"
to   = "cmp.target"

[[wire]]
from = "seg_b.segmentation"
to   = "cmp.reference"

[[wire]]
from = "seg_a.segmentation"
to   = "depth.segmentation"

[[output]]
name = "2d"
from = "cmp.result"

[[output]]
name = "3d"
from = "depth.geometry"
```

### 3.3 錯誤訊息範例

以下為示意；確切文字以 crate 的 `Display` 為準。範例是對 3.1 做錯誤修改後的輸出。`wire[i]` 是 `[[wire]]` 在 config.toml 中的順序（從 0 起算）。

`check_wiring`（一次回報全部錯誤）：

```text
type mismatch: seg_a.mask (demo_msgs/msg/Mask) -> seg_b.image (demo_msgs/msg/Frame)
input "prompt_b" (demo_msgs/msg/Frame) -> seg_b.prompt (demo_msgs/msg/Prompt): type mismatch
wire[2]: step "seg_a" has no output port "masks"
wire[3]: step "cmp" has no input port "rigth"
input "prompt_b": unknown step "ghost"
output "2d": unknown step "nope"
after of step "cmp": unknown step "ghost"
step "extra" uses module "missing_mod", which has no module.toml
input cmp.right is not connected
input cmp.left is wired more than once
duplicate step name "seg_a"
duplicate output name "2d"
module "seg" declares port "image" more than once on the same side
cycle between steps: src, seg_a, seg_b, cmp
on_request step "seg_a" feeds realtime step "cmp"
output src.frame is wired with different topics: default, "/custom/frame_b"
```

`check_topics`（`ns = "vision"`）：

```text
outputs seg_a.mask and seg_b.mask both publish on topic "/shared"
output seg_a.mask publishes on topic "/vision/prompt/a", which is the topic of input "prompt_a"
```

`check_pipeline` 的警告：

```text
step "sink" is not upstream of any output
```

`check_request_params`：

```text
request parameter "bogus_key" is not declared by any module of the pipeline
```

說明：

- 只要 wire 或 input 的 `to` 端是存在的輸入 port，該輸入就算有接；`from` 端錯誤只報一次，不再連帶報「輸入沒接」。
- 上游步驟的模組找不到時，只報 `uses module ... which has no module.toml`；它的 port 不再檢查，下游輸入也不連帶報錯。
- 上例 `wire[3]` 寫錯 port 名稱時，`cmp.right` 確實沒有被任何 wire 接到，因此另外報 `input cmp.right is not connected`。

解析錯誤（`from_toml_str`，遇到第一個錯誤就停）：

```text
invalid TOML: TOML parse error at line 21, column 1
   |
21 | afer = ["src"]
   | ^^^^
unknown field `afer`, expected one of `name`, `module`, `mode`, `after`, `timeout_ms`

[[step]].name must not be empty
invalid message type "demo_msgs/Frame": expected "<pkg>/msg/<Type>"
port "image" is declared as both an input and an output
[pipeline].timeout_ms must be greater than 0
```

---

## 4. 接線公告在參數分層中的位置（D46、D50）

node 的每個 port 的實際 topic 依下列分層決定，**後面的蓋過前面的**（node-spec「topic 名稱覆蓋」「參數分層」）：

| 層 | 來源 | 定義在 | 例（port `frame`） |
|---|---|---|---|
| 1 | repo 內預設參數檔 `config/<node>.param.yaml`（含 `~/input/<port>` 慣例） | node-spec | `~/input/frame` → `/vision/seg_a/seggpt_rs/input/frame` |
| 2 | 部署用參數檔 `topics.input.<port>` | node-spec | `/cam1/image` |
| 3 | 啟動時 ROS param `-p topics.input.frame:=…` 或 remap | node-spec | `/cam2/image` |
| **4** | **排程器 `Wiring` 公告**（可選，執行中生效，不用重啟） | **本契約** | `/vision/vision_v1/src/frame` |

規則：

1. node 以參數 `scheduler.step`（部署參數檔設定）得知自己的步驟名，只套用 `step` 等於它的 entry；`port` 對應 `~/input/<port>` 或 `~/output/<port>`。
2. 公告的 entry 指定某 port → topic 時，蓋過第 1–3 層的結果。
3. 合併在 ROS 外層做，核心只拿到合併後的 topic 名稱（D9）；node-spec 只保留第 4 層掛點，訊息與行為由本 repo 的整合套件提供（D50）。
4. 公告沒提到的 port：維持第 1–3 層的結果。
5. 公告是完整接線表；新公告取代舊公告。之前被公告覆蓋、這次沒提到的 port 回到第 1–3 層的結果。排程器停止時，node 保留最後一份公告。
6. node 收到公告後重建受影響的 publisher／subscriber。
7. `Wiring` 用 transient local，晚啟動的 node 也會拿到最新一份。
8. 第 4 層可在 node 的設定中關閉（D46）：參數 `scheduler.wiring.enabled`（bool，在參數檔給值，程式不寫預設值）。
9. node 以參數 `scheduler.node`（排程器 node 全名）訂閱 `<scheduler.node>/wiring`、`<scheduler.node>/step_command`，發布到 `<scheduler.node>/step_status`（見 1.5）。

範例（排程器 ns 為 `vision`，pipeline `vision_v1`；seg_a 實例只套用 `step: seg_a` 的三筆 entry）：

```yaml
# Wiring（3.2 的 config 經 wiring_table(config, "vision") 產生的完整表）
entries:
  - {step: src,   port: frame,        topic: /vision/vision_v1/src/frame}
  - {step: seg_a, port: frame,        topic: /vision/vision_v1/src/frame}
  - {step: seg_b, port: frame,        topic: /vision/vision_v1/src/frame}
  - {step: seg_a, port: segmentation, topic: /vision/vision_v1/seg_a/segmentation}
  - {step: cmp,   port: target,       topic: /vision/vision_v1/seg_a/segmentation}
  - {step: seg_b, port: segmentation, topic: /vision/vision_v1/seg_b/segmentation}
  - {step: cmp,   port: reference,    topic: /vision/vision_v1/seg_b/segmentation}
  - {step: depth, port: segmentation, topic: /vision/vision_v1/seg_a/segmentation}
  - {step: seg_a, port: prompt,       topic: /vision/prompt/a}
  - {step: seg_b, port: prompt,       topic: /vision/prompt/b}
  - {step: cmp,   port: result,       topic: /vision/vision_v1/cmp/result}
  - {step: depth, port: geometry,     topic: /vision/vision_v1/depth/geometry}
```

```yaml
# seggpt_rs 部署參數檔（seg_a 實例，第 2 層）
/**:
  ros__parameters:
    scheduler:
      node: /vision/pipeline_scheduler   # 排程器 node 全名
      step: seg_a                 # 這個 node 是 seg_a
      wiring:
        enabled: true             # 接受第 4 層公告
    topics:
      input:
        frame: /cam1/image        # 被第 4 層蓋過 → /vision/vision_v1/src/frame
```

---

## 5. 整合套件 `pipeline_scheduler_step`（D50）

可選的 Rust crate（`step/`，ROS 外層，用 rclrs）。用 `ros_node-rs` 範本建立的 node 加上它，就能被排程器指揮；不加它的 node 完全不受影響（不訂閱 `StepCommand`、`Wiring`，topic 照第 1–3 層）。純邏輯（指令過濾與模式、狀態內容、接線合併）在 `command`、`status`、`wiring` 模組，不需 ROS 執行環境即可測試；`ros` 模組只負責收發訊息。

### 5.1 用法

```rust
use pipeline_scheduler_step::ros::{ContinuousStart, StepNode, StepRequest};

// 讀 scheduler.step、scheduler.node、scheduler.wiring.enabled、scheduler.input_buffer；
// 訂閱 <scheduler.node>/step_command、<scheduler.node>/wiring，發布到 <scheduler.node>/step_status
let step = StepNode::new(&node)?;
// port 經由套件建立：port 名稱、第 1–3 層的 topic（topics.input.<port> 參數值）、QoS
// 輸入與輸出 port 名稱不可相同（G8），否則註冊時回錯並寫出 port 名稱
// 依 request_id 配對的輸入：node 提供從訊息取出 request_id 的函式（套件不認得資料型別，D2）
step.paired_input::<Msg, _, _>("in", &input_topic, qos, |m: &Msg| m.request_id.clone(),
    move |msg: Msg| { /* 每則訊息都會呼叫；持續模式中直接處理 */ })?;
// 外部輸入（例 prompt，不帶 request_id）：取最新一則
step.latest_input::<Prompt, _>("prompt", &prompt_topic, qos, |_p: Prompt| {})?;
// 套件不配對的輸入（ONCE 不等它，node 自己保存）
step.input::<Aux, _>("aux", &aux_topic, qos, move |a: Aux| { /* ... */ })?;
let publisher = step.output::<Msg>("out", &output_topic, qos)?;
// 每個 ONCE 在配對的輸入到齊後呼叫一次；STARTED 由套件在收到指令時送出
step.on_command(move |req: StepRequest| {
    // req.request_id()、req.params()（Run.params 原樣）
    // req.input::<Msg>("in")：這個請求的那筆；req.input::<Prompt>("prompt")：最新一則
    // ... 處理、publisher.publish(..) ...
    req.done(); // 或 req.failed("原因")、req.timeout("原因")
    // 部分項目失敗、跳過它們而其餘照樣輸出：仍是 DONE，detail 列出被跳過的項目
    // req.done_with("skipped: x");
});
// CONTINUOUS：start 在送出 STARTED 之後呼叫；stop 在送出 DONE 之前呼叫
step.on_continuous(
    move |run: ContinuousStart| { /* 開始持續處理；run.request_id、run.params */ },
    move |request_id: &str| { /* 停止處理 */ },
);
```

`StepNode` 要在 node spin 期間一直存在。四個 `scheduler.*` 參數都必須在參數檔給值（程式不寫預設值，D50）；缺少任一個時 `StepNode::new` 回錯，訊息寫出參數名稱，node 啟動失敗。`scheduler.node` 必須是絕對 node 名稱（見 1.5）。`scheduler.input_buffer`（整數）是每個配對輸入 port 最多保留幾個 request_id 的輸入，必須大於 0，否則 `StepNode::new` 回錯並寫出參數名稱。

`StepNode` 宣告並讀取這四個參數，node 不可再宣告它們；node 需要這些值時用唯讀 accessor 取得套件讀到的原值（不做正規化）：`step()`（`scheduler.step`，`&str`）、`scheduler_node()`（`scheduler.node`，`&str`）、`wiring_enabled()`（`scheduler.wiring.enabled`，`bool`）、`input_buffer()`（`scheduler.input_buffer`，`usize`）。

### 5.2 行為規則

指令（`StepCommand`）：

| 情況 | 套件的行為 |
|---|---|
| `step` 不等於 `scheduler.step` | 忽略，不回報 |
| `mode` 為 0 或未知值 | 回報 `FAILED`，detail `invalid mode <n>`，`duration_ms` 0 |
| `ONCE` | 收到即回報 `STARTED`；等配對的輸入到齊（5.3）後呼叫 `on_command` 的 callback；node 呼叫 `done`／`done_with`／`failed`／`timeout` 時回報 `DONE`／`DONE`（帶 detail）／`FAILED`／`TIMEOUT`。等待輸入的時間算進 `duration_ms` |
| `ONCE` 的輸入在 `timeout_ms` 內沒到齊 | 回報 `FAILED`，detail 依註冊順序列出缺的 port，例 `input 'in' for request <request_id> did not arrive`、`inputs 'image', 'depth' for request <request_id> did not arrive`；不呼叫 callback |
| 多個不同 `request_id` 的 `ONCE` | 各自執行、各自回報，耗時各自從自己的 `STARTED` 起算 |
| `StepRequest` 沒呼叫 `done`／`done_with`／`failed`／`timeout` 就被丟棄 | 回報 `FAILED`，detail `dropped without result` |
| 沒註冊 `on_command` 時收到 `ONCE` | 同上（`STARTED` 後 `FAILED dropped without result`） |
| `CONTINUOUS` | 以啟動它的 `request_id` 回報 `STARTED`（G6），再呼叫 `on_continuous` 的 `start`；node 持續處理直到 `stop` |
| 沒註冊 `on_continuous` 時收到 `CONTINUOUS` | 照樣回報 `STARTED`／`DONE`，但 node 不會做任何處理 |
| 有 `ONCE` 還在等輸入（5.3）時收 `CONTINUOUS` | 每個等待中的 `ONCE` 依到達順序回報 `FAILED`，detail `step switched to continuous`，之後它的輸入不再觸發它、也不會逾時；然後才處理 `CONTINUOUS`（回報 `STARTED`）。已拿到輸入、node 正在執行的 `ONCE` 不受影響，照 node 的結果結束 |
| `CONTINUOUS` 執行中再收相同 `request_id` 的 `CONTINUOUS` | 所有 realtime 步驟都要忽略這則指令，不呼叫 `stop` 或 `start`，不回報任何 `StepStatus` |
| `CONTINUOUS` 執行中再收不同 `request_id` 的 `CONTINUOUS` | 依序：`stop(舊 request_id)`、舊的回報 `DONE`、新的回報 `STARTED`、`start(新的)` |
| `CONTINUOUS` 執行中收 `ONCE` | 該 `ONCE` 回報 `FAILED`，detail `step is running continuously`；持續模式不受影響 |
| `CONTINUOUS` 執行中收 `STOP` | 呼叫 `stop`，再回報 `DONE`（耗時從 `STARTED` 起算） |
| `CONTINUOUS` 執行中 node 自己處理出錯 | **不回報 `FAILED`**，持續模式繼續；node 自行寫 log（ROS logging）。持續模式只在 `STOP` 或不同 `request_id` 的 `CONTINUOUS` 時以 `DONE` 結束 |
| 閒置或只有 `ONCE` 執行中收 `STOP` | 忽略；等待輸入中的 `ONCE` 不會被取消，輸入到齊後照常執行 |

狀態（`StepStatus`）：`duration_ms` 取整毫秒；時鐘倒退時為 0；超過 `uint32` 上限時取上限。`stamp` 是 node 的 ROS 時鐘。`failed`、`timeout` 的原因為空字串時，detail 分別填 `failed`、`timeout`。`done_with(detail)` 回報 `DONE`，detail 為該字串（例 `skipped: x`）；空字串與 `done()` 相同（detail 空）。排程器把 `DONE` 的 detail 原樣記進 action log。

接線（`Wiring`，第 4 層，規則見第 4 章）：

- 只有經由 `StepNode::input`／`paired_input`／`latest_input`／`output` 建立的 port 受公告影響；公告提到 node 沒有的 port 時忽略。
- 同一 (step, port) 出現多筆時，以後面的為準。
- 公告改變某 port 的 topic 時：輸入 port 先取消舊訂閱、再訂閱新 topic；輸出 port 換成新 topic 的 publisher，`output` 回傳的 handle 自動跟著換。topic 沒變的 port 不重建。
- 在公告之後才建立的 port，也會套用最後一份公告。
- port 名稱在 inputs、outputs 之間唯一（G8），因此一筆 entry 最多對應一個 port。`StepNode` 的 input 類方法與 `output` 註冊時若名稱已被使用（另一方向，或同一方向重複註冊），回錯並寫出 port 名稱。
- `scheduler.wiring.enabled = false`：忽略所有公告。

### 5.3 輸入配對

資料直接在模組之間傳（D44），ROS 不保證兩個 topic 之間的先後，所以 `ONCE` 指令可能比它的輸入先到或後到。套件依 port 種類保存收到的輸入，讓兩種順序都能配對：

| port 種類 | 註冊 | `ONCE` 用哪一筆 |
|---|---|---|
| 配對（`paired_input`） | node 提供從訊息取出 request_id 的函式 | request_id 等於該指令的那筆；用掉後移除 |
| 外部輸入（`latest_input`） | 例：transient local 的 prompt，不帶 request_id | 最新一則；不會用掉，之後的 `ONCE` 也用它 |
| 不配對（`input`） | — | 套件不保存，`ONCE` 不等它；node 自行處理 |

規則：

1. 配對 port 每個 port 最多保留 `scheduler.input_buffer` 個 request_id 的輸入，超過時丟最舊的。同一 request、同一 port 後到的輸入覆蓋先到的。別的 request_id 的輸入不會被拿到。
2. 資料先到：指令一到，所有配對與外部 port 都有輸入就立即執行。指令先到：等到最後一個缺的輸入到達時執行。多個 `ONCE` 可同時等待，各自配對。
3. 外部輸入從沒收到過訊息時，`ONCE` 也會等它；一則外部輸入可讓多個等待中的 `ONCE` 一起到齊（依指令到達順序執行）。
4. 等待上限是 `StepCommand.timeout_ms`，從收到指令起算；期限那一刻才到的輸入算太晚。到期仍未到齊 → `FAILED`（detail 見 5.2）。`timeout_ms = 0`：不等待，到齊就執行，否則立即 `FAILED`。
5. `CONTINUOUS` 不配對、不等待：有資料就處理（`paired_input`／`latest_input` 的 callback 收到每一則訊息）。
6. 沒有配對或外部 port 的 node：`ONCE` 立即執行。
7. `StepCommand.skipped_inputs` 列出的 port，這次 `ONCE` 不等（配對與外部輸入都適用），即使已收到資料也不使用；只等其餘的 port，逾時的 detail 也只列其餘缺的 port。名稱不是本步驟的 port 時忽略。全部 port 都被略過時立即執行。只影響該指令，不影響其他 `request_id`。

`StepRequest::input::<T>(port)`：回傳該 port 給這個請求的輸入，型別為 `Arc<T>`（與套件保存的同一份共用，不複製；影像等大訊息也不多一份拷貝）（配對 port 是這個請求的那筆，外部輸入是最新一則）。port 不是 `paired_input`／`latest_input` 註冊的（未註冊，或以 `input` 註冊的不配對 port），`T` 與該 port 的訊息型別不符，或該 port 列在這次指令的 `skipped_inputs` 時，回 `None`。

純邏輯在 `inputs` 模組（`InputBuffer`，時間由呼叫端傳入，可用假時鐘測試）。

---

## 已定案紀錄（原規格缺口表）

以下各項原為本契約的規格缺口，已由系統協調員於 2026-12-08 定案，內容已寫進上文。

| # | 項目 | 定案 |
|---|---|---|
| G1 | pipeline 外部輸入 | `config.toml` 加 `[[input]]`（`name`、`topic`、`type`、`to = "<步驟>.<port>"`）；被它接的輸入算已接 |
| G2 | wire 的 topic 名稱 | 排程器依輸出端產生 `/<排程器 ns>/<pipeline>/<step>/<port>`；`[[wire]] topic` 可覆寫；一個輸出 port 只有一個 topic（同一輸出的 wire 覆寫必須一致）；不同輸出 port 不可共用 topic，也不可用 `[[input]]` 的 topic |
| G3 | 步驟與 node 實例的對應 | `WiringEntry.module` 改為 `step`；node 以參數 `scheduler.step`（部署參數檔設定）得知步驟名 |
| G4 | 請求與範例流程 | `request_id` 由排程器產生（string，該排程器執行期間唯一），在 `Run` 回應中回傳；範例以名稱發布在 transient local topic，是外部輸入、不帶 request_id；A／B 用同一模組的兩個步驟實例；`Run` 與 `StepCommand` 加 `diagnostic_msgs/KeyValue[] params`，模組以 `[request_params]` 宣告讀取的 key，未宣告的 key 讓 `Run` 不受理 |
| G5 | 時限 | `deadline_ms = 0`＝用 config 預設；`[pipeline] timeout_ms` 必填（程式不給預設值），各 `timeout_ms` 不可為 0；`[[step]] timeout_ms` 可選；TIMEOUT 由排程器判定 |
| G6 | CONTINUOUS 的 request_id | 為啟動該持續模式的請求編號 |
| G7 | 步驟寫法 | `[[step]]` 陣列＋`name`，為 D12 的細化 |
| G8 | port 同名 | 同一模組的 port 名稱在 inputs 與 outputs 之間唯一；不加方向欄位 |
| G9 | 接線表語意 | 完整表、取代舊表；排程器停止時保留最後一份 |
| G10 | 關閉第 4 層的參數 | `scheduler.wiring.enabled`（bool，在參數檔給值） |
| G11 | 指揮訊息的名稱與 QoS | 採 1.5 的設計：一個 `StepCommand` topic，node 依 `step` 過濾 |
| G12 | `select_by`（D17） | 不屬於 #2，之後移到 #1；不預留欄位 |
| G13 | 找到 `module.toml` | `config.toml` 的 `[modules] paths = [...]`；crate API 仍只收已解析的 `ModuleSpec` 清單 |
| G14 | 環與無用步驟 | 環是錯誤；不在任何輸出上游的步驟是警告 |
| G15 | 模式名稱與方向 | 保留 `on_request`／`realtime`；realtime → on_request 允許，on_request → realtime 是錯誤 |
| G16 | 型別字串格式 | 只接受 `<pkg>/msg/<Type>`，解析時檢查 |

## 未納入本次定案

- 命名格式（`[module].name`、port 名稱、步驟名稱是否必須 snake_case）：issue 沒有規定，crate 只檢查不可為空，不檢查命名格式。
