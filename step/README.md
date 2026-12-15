# pipeline_scheduler_step

整合套件：用 `ros_node-rs` 範本建立的 node 加上它，就能被排程器指揮（收 `StepCommand`、回 `StepStatus`、套用 `Wiring` 公告）。不加它的 node 完全不受影響。行為規則以 [doc/contract.md](../doc/contract.md) 第 5 章為準，本文只寫用法。

## 加進 node

```rust
use pipeline_scheduler_step::ros::{ContinuousStart, StepNode, StepRequest};

let step = StepNode::new(&node)?;

step.paired_input::<Msg, _, _>("in", &input_topic, qos, |m: &Msg| m.request_id.clone(), |_m: Msg| {})?;
step.latest_input::<Prompt, _>("prompt", &prompt_topic, qos, |_p: Prompt| {})?;
let out = step.output::<Msg>("out", &output_topic, qos)?;

step.on_command(move |req: StepRequest| {
    let msg: Arc<Msg> = req.input("in").unwrap();
    req.done();
});
step.on_continuous(
    |run: ContinuousStart| {},
    |request_id: &str| {},
);
```

`StepNode` 要在 node spin 期間一直存在：它持有排程器的訂閱，以及經由它建立的 port。

## 必填參數

`StepNode::new` 宣告並讀取下列參數，值只寫在參數檔，程式不給預設值。缺少或不合法時回錯並寫出參數名稱，node 啟動失敗。

| 參數 | 型別 | 說明 |
|---|---|---|
| `scheduler.step` | string | 這個 node 的步驟名稱（`[[step]].name`），只處理這個步驟的指令 |
| `scheduler.node` | string | 排程器 node 的絕對名稱，例 `/vision/pipeline_scheduler`；訂閱 `<node>/step_command`、`<node>/wiring`，發布到 `<node>/step_status` |
| `scheduler.wiring.enabled` | bool | 是否套用 `Wiring` 公告（第 4 層） |
| `scheduler.input_buffer` | integer（> 0） | 每個配對輸入 port 最多保留幾個 request_id 的輸入 |

node 不可再宣告這四個參數；需要它們的值時用唯讀 accessor：`step()`、`scheduler_node()`、`wiring_enabled()`、`input_buffer()`，回傳套件讀到的原值。

## port

port 都經由 `StepNode` 建立，參數是 port 名稱、第 1–3 層的 topic（例如 `topics.input.<port>` 參數值）和 QoS。`Wiring` 公告移動 topic 時，套件會重建訂閱或 publisher。輸入和輸出 port 名稱不能相同（G8），重複時註冊回錯。

| 方法 | 用途 |
|---|---|
| `paired_input(port, topic, qos, request_id_of, callback)` | 依 request_id 配對的輸入；node 提供從訊息取出 request_id 的函式。`ONCE` 等這個請求的那一筆到齊才執行 |
| `latest_input(port, topic, qos, callback)` | 外部輸入（不帶 request_id，例 prompt）；`ONCE` 用最新一則，不會用掉 |
| `input(port, topic, qos, callback)` | 套件不配對的輸入；`ONCE` 不等它，node 自己保存需要的內容 |
| `output(port, topic, qos)` | 輸出 port；回傳的 `OutputPort::publish` 永遠發布到目前的 topic |

三種輸入的 `callback` 都會收到每一則訊息（持續模式用它處理資料）。配對規則見契約 5.3。

## 單次執行（ONCE）

`on_command(handler)`：收到指令時套件先回報 `STARTED`，配對與外部輸入都到齊後呼叫 `handler`；在 `StepCommand.timeout_ms` 內沒到齊就回報 `FAILED`，列出缺的 port，不呼叫 `handler`。`StepCommand.skipped_inputs` 列出的 port 這次不等（名稱不是本步驟的 port 時忽略；全部略過時立即執行）。

`StepRequest` 提供：

- `request_id()`、`params()`（`Run.params` 原樣）
- `input::<T>(port)`：這個請求的輸入（外部輸入是最新一則），型別為 `Arc<T>`，不複製；port 不是配對或外部輸入、型別不符，或列在 `skipped_inputs` 時回 `None`
- 結束方式（擇一，可以晚點再呼叫）：`done()`、`done_with(detail)`（部分項目跳過、其餘照常輸出時仍回報 `DONE`，detail 列出跳過的項目；空字串等同 `done()`）、`failed(reason)`、`timeout(reason)`
- 沒有呼叫任何結束方式就丟棄時，套件回報 `FAILED`，detail `dropped without result`

## 持續執行（CONTINUOUS）

`on_continuous(start, stop)`：套件送出 `STARTED` 後呼叫 `start(ContinuousStart)`（含 `request_id`、`params`），node 持續處理到 `stop(request_id)`；`stop` 在 `STOP`，或不同 `request_id` 的 `CONTINUOUS` 取代它時呼叫（先 `stop(舊)` 再 `start(新)`），之後套件回報 `DONE`。相同 `request_id` 的 `CONTINUOUS` 重送時忽略。持續模式中 node 自己的錯誤不回報為狀態，由 node 自行寫 log。

## 不經 `StepNode` 使用

純邏輯模組不需要 ROS 執行環境，可以直接測試或另外包裝：

- `command`：只留自己步驟的指令，處理 ONCE、CONTINUOUS、STOP（`Dispatcher`）
- `status`：`StepStatus` 的內容與耗時（時間由呼叫端傳入）
- `wiring`：第 4 層，把 `Wiring` 公告合併到第 1–3 層的 topic 上
- `inputs`：ONCE 指令的輸入配對（`InputBuffer`，時間由呼叫端傳入）
- `params`：參數名稱與排程器 endpoint 名稱
