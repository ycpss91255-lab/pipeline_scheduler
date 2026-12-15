# pipeline_scheduler

通用的**資料流排程器**，用來把多個容器裡的模組串成一條 pipeline。跟 vision 系統無關，任何多容器的 pipeline 都能用。架構決策見 [vision_system#1](https://github.com/ycpss91255-lab/vision_system/issues/1)。

## 負責什麼

- 串聯、並排、同步、逾時
- 只跑請求的輸出需要的步驟：例如請求只要 2D 輸出，就不跑深度那一段（D29）。依請求欄位選分支（`select_by`，D17）之後再做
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

## 設定方式

每條 pipeline 一份 `config.toml`（`[pipeline]`、`[modules]`、`[[step]]`、`[[input]]`、`[[wire]]`、`[[output]]`），每個模組一份 `module.toml` 宣告自己的輸入、輸出和讀取的請求參數；排程器據此檢查接線是否正確（D32）。欄位、檢查規則與完整範例見 [doc/contract.md](doc/contract.md)。

## 技術選擇

- 用 Rust 寫（D8、D31）
- 核心不綁 ROS（D9）。ROS 2 只作為最外層的通訊方式，透過 `rclrs` 接入
- 支援 amd64 與 arm64，與 base 一致（D15）

## crate

| crate | 目錄 | 是否需要 ROS | 用途 |
|---|---|---|---|
| `pipeline_scheduler_core` | `core/` | 否 | 排程核心：請求狀態機 |
| `pipeline_scheduler_contract` | `contract/` | 否 | 解析 `module.toml`、`config.toml`，檢查接線，產生 topic 與接線表 |
| `pipeline_scheduler_app` | `app/` | 否 | 把 contract 和 core 接起來，給排程器 node 用 |
| `pipeline_scheduler` | `ros/` | 是 | 排程器 node（下節） |
| `pipeline_scheduler_step` | `step/` | 是 | 模組 node 用的整合套件，用法見 [step/README.md](step/README.md) |

前三個在根目錄的 Cargo workspace，`just test-rust` 測試；`ros/`、`step/` 各自是獨立 workspace，需要 source 過的 ROS 環境，由 `just test-ros` 建置測試。

### `pipeline_scheduler_core`

排程器只是指揮：告訴步驟何時執行、記錄它們的回報；資料在模組之間直接傳，不經過核心（D44）。核心不讀時鐘、不開執行緒、不做 I/O：外層把 ROS 訊息轉成 `Event`，呼叫 `Scheduler::handle`，再依序執行回傳的 `Action`。

- `Pipeline::new(name, timeout_ms)`：建立一條 pipeline，`timeout_ms` 是請求的預設期限。`.step(name, deps)` 加步驟與它的前置步驟，`.step_with(name, deps, StepOpts::new().timeout_ms(ms).accepts(&[key]))` 另外指定步驟自己的期限與接受的請求參數，`.output(name, step)` 宣告輸出由哪一步產生。宣告順序不影響結果
- `Scheduler::new(pipelines, session)`：不合法的定義會被拒絕，並列出所有 `PipelineError`（pipeline 名稱重複、同一個步驟名稱出現在多條 pipeline、期限為 0、步驟重複、依賴不存在的步驟、輸出來自不存在的步驟、依賴循環）
- `Scheduler::handle(event, now_ms) -> Vec<Action>`：唯一會改變狀態的入口。事件是 `Event::Run`（請求）、`Event::Status`（模組回報）、`Event::Tick`（時間經過）；動作依序是 `Accepted`／`Rejected`、`Command`、`Log`（一筆 action log）、`Finished`（帶 `Outcome`）
- `Scheduler::next_deadline()`：下一個期限。每次 `handle` 後，外層依它設一次性計時器，到時送 `Tick`；固定週期送 `Tick` 也可以

`now_ms` 由呼叫端提供，任何單調遞增的毫秒時鐘都可以（測試用假時鐘）；時鐘倒退不會 panic，受影響的耗時記為 0。期限在套用事件之前檢查，所以剛好在期限那一刻或之後到的回報會被忽略，請求改為逾時。呼叫端每次啟動排程器時須提供不同且非空的 `session`，排程器 node 在啟動時產生。排程器以它為前綴加上流水號，確保 `request_id` 在執行期間及重啟之間都不重複。

步驟的指揮、失敗與逾時時的 SKIPPED 記錄、耗時的算法，規則見 [doc/contract.md](doc/contract.md)。

### `pipeline_scheduler_contract`

- `ModuleSpec::from_toml_str`、`PipelineConfig::from_toml_str`：解析 `module.toml`、`config.toml`，格式錯誤回 `ParseError`
- `check_pipeline(config, modules)`：所有接線錯誤（`WiringError`）加上警告（`WiringWarning`，例如沒有輸出用到的步驟）；`check_wiring` 只回錯誤
- `check_topics(config, ns)`：namespace `ns` 下的 topic 撞名
- `wire_topics`、`wiring_table(config, ns)`：每條線的 topic，以及排程器要公告的完整接線表
- `check_request_params(config, modules, keys)`：請求參數 key 是否都有 pipeline 用到的模組在 `[request_params]` 宣告，列出所有未宣告的 key

格式、檢查規則與錯誤訊息見 [doc/contract.md](doc/contract.md) 第 2、3 章，topic 名稱見第 1.5、4 章。

### `pipeline_scheduler_app`

排程器 node 用的純 Rust 膠合層，不依賴 ROS（D9）：

- `PipelinePlan::from_config(config, modules)` → `to_pipeline()`：把 `config.toml` 和 `module.toml` 轉成核心的 `Pipeline`
- `check_startup(configs, modules, ns)`、`build_scheduler(configs, modules, ns, session)`：所有 config 的啟動檢查（見下節「啟動檢查」）；`build_scheduler` 通過時回傳核心排程器與警告，否則回傳完整報告
- `module_dirs(config_file, config)`、`collect_modules(found)`：找出各 config 的模組目錄，合併讀到的 `module.toml`
- `RequestPipelines`：request id 對應 pipeline 名稱，供 action log 使用
- `LogLine`：一行 JSON Lines action log（`to_json`、`write_to`、`parse`）
- `step_command`、`run_response`、`step_status`：node 要送出的訊息內容，用不含 ROS 型別的結構表示

## 排程器 node（`ros/`，ROS 套件 `pipeline_scheduler`）

用途：讀取一或多份 `config.toml`（每份一條 pipeline），啟動時檢查接線，然後依請求指揮各模組的步驟，並記錄每一步的狀態與耗時（action log）。資料在模組之間直接傳，排程器不經手資料（D44）。格式與訊息規格見 [doc/contract.md](doc/contract.md)。

```bash
ros2 run pipeline_scheduler pipeline_scheduler --ros-args -r __ns:=/vision \
  --params-file config/pipeline_scheduler.param.yaml --params-file <部署參數檔>
```

### 用 runtime 映像啟動

`just docker build runtime` 建出 runtime 映像（`<DOCKER_HUB_USER>/pipeline_scheduler:runtime`；本機用 `script/local/build.sh runtime` 建的 tag 會帶分支名稱，用 `script/local/image.sh runtime` 查）。映像裡只有排程器執行檔與 `pipeline_scheduler_msgs` 的 install，沒有原始碼與建置工具。entrypoint 會先載入 ROS 與 install 的環境，`pipeline_scheduler` 在 PATH 上。範例參數檔是 repo 內的 `config/pipeline_scheduler.param.yaml`，連同部署參數檔與 pipeline 的 `config.toml` 掛進容器：

```bash
docker run --rm --network host \
  -v "$PWD/config/pipeline_scheduler.param.yaml:/params/pipeline_scheduler.param.yaml:ro" \
  -v "<pipeline config 目錄>:/config:ro" \
  <DOCKER_HUB_USER>/pipeline_scheduler:runtime \
  pipeline_scheduler --ros-args -r __ns:=/vision \
    --params-file /params/pipeline_scheduler.param.yaml --params-file <部署參數檔>
```

範例參數檔讀 `/config/pipeline.toml`；沒有給 config 時，排程器會以非 0 結束。

### 執行端到端範例

在 repo 根目錄執行 `just e2e`。Docker 會建置 runtime 映像和合成模組，先確認排程器拒絕 `example/invalid.toml`，再用 `example/config.toml` 跑一次 a → b（輸入 `hello`，Run 參數 `level=3`），並確認未知的 pipeline 會被拒絕。

每項都會列出實際值、`example/expected.toml` 的預期值和容差。兩個合成步驟都沒有刻意延遲，各允許 500 ms。全部通過時最後一行是 `E2E PASS`，失敗時印出 `E2E FAIL` 並以非零狀態結束。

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

crate 內的模組：

- `load`：讀所有 `config.toml` 與其 `[modules] paths` 下的 `module.toml`，做啟動檢查並建立核心排程器；所有問題一次列出
- `params`：參數分層（repo 參數檔 < 部署參數檔 < 啟動時的 `-p`）。只靠 rcl 時，第二個 `--params-file` 會蓋過命令列的 `-p`，所以 `cli_param_args` 取出命令列 `--ros-args` 區段裡的 `-p` 規則，原樣當成 node 專屬參數（rclrs `NodeOptions::arguments`）再交給 node 一次，排在所有參數檔之上。帶 node 名稱前綴的規則（`-p <node>:<name>:=<value>`）也會轉交，但 rclrs 0.8 只套用存在 `/**` 或 node 全名下的規則，所以對 node 仍然無效
- `ready`：就緒檔。啟動時刪掉舊的（容器重啟留下的不能算就緒），初始化完成後寫入 `<pid> <starttime>`（`/proc/<pid>/stat` 第 22 欄，PID 被重用時不會誤判），正常結束時刪除。檔案在 `$ROS_NODE_READY_DIR`（未設時用預設目錄）下，檔名是 node 全名去掉開頭的 `/`、其餘 `/` 換成 `.`（`/t/ros_node` → `t.ros_node`）。寫入時先寫旁邊的暫存檔再改名，檔案一出現就是完整內容
- `shutdown`：rclrs 預設不安裝 signal handler。`halt_on_signals` 讓讀取執行緒持續接收 SIGINT 和 SIGTERM，每次都透過 `ExecutorCommands::run` 排入 `halt_spinning` 任務。即使訊號在就緒檔寫出後、`spin` 開始前送達，executor 也會在開始執行後處理，讓排程器正常關閉並刪除就緒檔。關閉途中再次收到訊號仍會完成清理，若關閉卡住則須用 SIGKILL 結束

## 狀態

第一版實作中（#1）：目前支援收到請求才執行（`on_request`）的串接、分岔同步、略過、逾時和 action log。也支援持續運行（`realtime`）。

啟動時，排程器會等 `~/step_command` 已配對的訂閱數達到步驟總數，最多等 5 秒，接著向每個 realtime 步驟送出 `CONTINUOUS`。排程器每 1 秒重送一次 `CONTINUOUS`，沿用相同的 `request_id`（`continuous-<step>`）。收到該步驟以同一個 `request_id` 回報的任何狀態，就停止對該步驟重送。即使第一筆 `STARTED` 遺失，後續的 `DONE`、`FAILED`、`TIMEOUT` 或 `SKIPPED` 也能停止重送。重送間隔的精度受 `scheduler.tick_ms` 限制。

若仍未收到狀態，排程器每重送 10 次就以 ROS log 警告一次，列出步驟名稱與累計重送次數，並繼續重送。重送和警告都不寫入 action log。

排程器在 action log 中將停止重送的那筆狀態的 `detail` 設為 `resends=<N>`，N 是該步驟的重送次數，不含首次送出。若模組有填寫 `detail`，則記為 `resends=<N>; <模組 detail>`。若首筆狀態不是 `STARTED`，耗時從首次送出指令起算。排程器不再記錄同一步驟和同一個 `request_id` 的後續 `STARTED`。
