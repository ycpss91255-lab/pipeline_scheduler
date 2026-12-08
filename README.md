# pipeline_scheduler

通用的**資料流排程器**，用來把多個容器裡的模組串成一條 pipeline。跟 vision 系統無關，任何多容器的 pipeline 都能用。架構決策見 [vision_system#1](https://github.com/ycpss91255-lab/vision_system/issues/1)。

## 負責什麼

- 串聯、並排、同步、逾時
- 依請求內容選擇分支（`select_by`）：例如請求只要 2D 輸出，就不跑深度那一段（D17、D29）
- 觸發方式：持續運行（`realtime`），或收到請求才執行（D11）。pipeline 可以設定預設方式，個別步驟也能另外指定（D12）
- 多個輸出：每個輸出各接一條線，同一個請求的結果用共同的編號對應（D14）
- 每個請求的總期限（D30）。每個模組處理一次要多久，由模組自己管

## 不負責什麼

| 職責 | 由誰負責 |
|---|---|
| 啟動、停止容器 | [multi_run](https://github.com/ycpss91255-lab/multi_run)（D7、D33） |
| 等容器準備好（健康檢查、啟動順序） | base 和 compose |
| 檢查模組自己的輸入輸出 | 各模組（D18） |
| 座標轉換（外參） | 機器人的 tf（D28） |

## 設定方式（草案）

```toml
[pipeline]
mode = "on_request"        # realtime | on_request，作為各步驟的預設值

[[step]]
name = "preprocess"
module = "vision_preprocess/undistort"

[[step]]
name = "segment"
after = ["preprocess"]
select_by = "request.backend"   # 依請求欄位選分支

[[output]]
name = "2d"
from = "segment"

[[output]]
name = "3d"
from = "depth"
```

格式細節在實作時定。每個模組用一份 TOML 宣告自己的輸入和輸出，排程器據此檢查接線是否正確（D32）。

## 技術選擇

- 用 Rust 寫（D8、D31）
- 核心不綁 ROS（D9）。ROS 2 只作為最外層的通訊方式，透過 `rclrs` 接入
- 支援 amd64 與 arm64，與 base 一致（D15）

## 排程器 node（`ros/`，ROS 套件 `pipeline_scheduler`）

用途：讀取一或多份 `config.toml`（每份一條 pipeline），啟動時檢查接線，然後依請求指揮各模組的步驟，並記錄每一步的狀態與耗時（action log）。資料在模組之間直接傳，排程器不經手資料（D44）。格式與訊息規格見 [doc/contract.md](doc/contract.md)。

```bash
ros2 run pipeline_scheduler pipeline_scheduler --ros-args -r __ns:=/vision \
  --params-file config/pipeline_scheduler.param.yaml --params-file <部署參數檔>
```

### 輸入輸出

endpoint 都是 private 名稱（`~/` = node 全名，例 `/vision/pipeline_scheduler`），QoS 照契約 1.5。

| 名稱 | 種類 | 方向 | 內容 |
|---|---|---|---|
| `~/run` | service `Run` | 使用端 → 排程器 | 執行一次 pipeline。受理時回 `request_id`；未知的 pipeline 或輸出、沒有模組宣告的參數 key 會回 `accepted=false` 和原因 |
| `~/step_command` | topic `StepCommand` | 排程器 → 模組 | 指揮步驟執行（ONCE），請求參數原樣轉送 |
| `~/step_status` | topic `StepStatus` | 模組 → 排程器 | 模組回報步驟狀態 |
| `~/action_log` | topic `StepStatus` | 排程器 → 使用端 | action log：每個請求每一步的狀態與耗時 |
| `~/wiring` | topic `Wiring`（transient local） | 排程器 → 模組 | 所有 pipeline 的完整接線表，啟動時發布一次 |

action log 也會寫成 JSON Lines 檔（附加寫入），一行一筆，欄位是 `request_id`、`pipeline`、`step`、`state`（`STARTED`、`DONE`、`FAILED`、`TIMEOUT`、`SKIPPED`）、`duration_ms`、`detail`、`stamp`（`sec`、`nanosec`）。

請求有總期限：`Run.deadline_ms`，填 0 就用 config 的 `[pipeline] timeout_ms`；步驟也可以有自己的 `timeout_ms`。逾時的時候，執行中的步驟記為 TIMEOUT，還沒指揮的步驟記為 SKIPPED。

### 參數

所有參數都是必填。預設值只寫在 `config/pipeline_scheduler.param.yaml`（以 `schema/pipeline_scheduler.schema.json` 驗證），程式裡不寫預設值；缺參數時 node 會以非 0 結束，並指出參數名稱。

| 參數 | 型別 | 預設值 | 說明 |
|---|---|---|---|
| `pipelines.configs` | string[] | `["/config/pipeline.toml"]` | `config.toml` 路徑清單，每份一條 pipeline。各 config 的 `[modules] paths` 是放 `module.toml` 的目錄，相對於該 config 檔 |
| `action_log.path` | string | `/tmp/pipeline_scheduler/action_log.jsonl` | JSON Lines action log 檔 |
| `scheduler.tick_ms` | integer（≥ 1） | `50` | 推進期限的計時器週期（ms） |

### 啟動檢查

只要下列任何一項不通過，node 就拒絕啟動：stderr 會列出所有錯誤，以非 0 結束，不寫就緒檔。警告（例如沒有輸出用到的步驟）只寫進 log。

- 每條 pipeline 都用契約的檢查（型別、接線、循環、topic 撞名，topic 以 node 的 namespace 產生）
- pipeline 名稱重複，或同一個步驟名稱出現在多條 pipeline（`StepCommand` 不帶 pipeline 名稱）
- 同一個輸出 topic 被多條 pipeline 使用
- 同一個 `[module].name` 出現在不同目錄（同一個目錄被多份 config 列出時只讀一次）

就緒檔與正常結束（SIGINT／SIGTERM）照 ros_node-rs 範本的規範。

## 狀態

第一版實作中（#1）：目前支援收到請求才執行（`on_request`）的串接、分岔同步、略過、逾時和 action log。持續運行模式（CONTINUOUS）尚未支援。
