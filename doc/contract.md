# 模組契約

> 規格：ycpss91255-lab/pipeline_scheduler#2｜架構決策：ycpss91255-lab/vision_system#1（D2、D9、D11、D12、D14、D17、D29、D32、D44、D46、D47、D50）｜node 規範：`ros_node-rs/doc/node-spec.md`（ros_node-rs#2）
>
> 標示：**【暫定，待 S3 定案】** 指受 S3（請求／範例流程討論）影響、不可視為定案的部分；**【lead 暫定】** 指 issue 未明文、由 lead 先定的格式；**【草案】** 指 issue 沒寫、本文件補的細節。未定之處集中在文末「規格缺口／待確認」。

排程器（`pipeline_scheduler`）與所有模組之間的契約，共四項接點：

1. ROS 2 訊息套件 `pipeline_scheduler_msgs`：指揮與接線公告（D44、D47）
2. `module.toml`：模組宣告自己的輸入與輸出（D32）
3. 排程器 `config.toml`：步驟、接線、觸發模式、輸出（D11、D12、D14、D44）
4. 接線公告在 node 參數分層中的位置（D46、D50）

排程器是通用元件（D2）：本契約**不依賴** `vision_interfaces`，下文的 vision 型別只是範例。資料直接在模組之間傳，不經過排程器（D44）；排程器只比對型別字串，不認得任何資料型別。

---

## 1. 訊息套件 `pipeline_scheduler_msgs`（D47）

套件位於 repo 根目錄 `pipeline_scheduler_msgs/`（ament_cmake＋rosidl），只依賴 `builtin_interfaces`。命名與欄位規則照 Autoware message-guidelines（node-spec「採用的外部規範」）。

列舉值用 `uint8` 常數，**從 1 起編；`0` 保留為「未設定」，收到 0 視為無效訊息**。

| 型別 | 用途 | 狀態 |
|---|---|---|
| `srv/Run` | 使用端請求排程器跑一次 pipeline | 暫定（待 S3） |
| `msg/StepCommand` | 排程器指揮模組跑某一步 | 暫定（待 S3） |
| `msg/StepStatus` | 模組回報步驟狀態；action log 來源 | |
| `msg/Wiring` | 接線公告（完整接線表） | |
| `msg/WiringEntry` | `Wiring` 的元素 | |

### 1.1 `srv/Run` — 使用端請求排程器跑一次 pipeline【暫定，待 S3 定案】

| 方向 | 欄位 | 型別 | 說明 |
|---|---|---|---|
| 請求 | `pipeline` | `string` | 要跑的 pipeline 名稱（`config.toml` 的 `[pipeline].name`） |
| 請求 | `outputs` | `string[]` | 要哪些輸出（`[[output]].name`）；空＝全部（D29）。排程器依此往回推，只跑需要的步驟 |
| 請求 | `deadline_ms` | `uint32` | 整個請求的時限（毫秒）；`0` 的意義待定（見缺口 G5） |
| 回應 | `request_id` | `string` | 排程器產生的請求編號；`accepted == false` 時為空字串 |
| 回應 | `accepted` | `bool` | 是否受理 |
| 回應 | `reason` | `string` | 不受理的原因（例：未知的 pipeline、未知的 output 名稱）；受理時為空字串 |

> S3：D40 的「請求帶兩組範例（A、B）」目前在 `Run` 沒有欄位可放。若 S3 定為範例以名稱發布到 transient local topic、不經過 `Run`，請求欄位可維持上表；若改為請求帶範例或帶「分支參數」，請求欄位會變。

```text
# srv/Run.srv
# 暫定：欄位待 pipeline_scheduler#2 的 request/prompt 流程討論（S3）定案
string pipeline
string[] outputs
uint32 deadline_ms
---
string request_id
bool accepted
string reason
```

範例：

```sh
ros2 service call /pipeline_scheduler/run pipeline_scheduler_msgs/srv/Run \
  "{pipeline: demo, outputs: ['2d'], deadline_ms: 2000}"
# response: request_id='r-000042', accepted=True, reason=''
```

### 1.2 `msg/StepCommand` — 排程器告訴模組「這個請求要跑你這步」【暫定，待 S3 定案】

| 欄位 | 型別 | 說明 |
|---|---|---|
| `request_id` | `string` | 請求編號；`CONTINUOUS` 由 realtime 步驟發出時的值待定（見缺口 G6） |
| `step` | `string` | 步驟名稱（`config.toml` 的 `[[step]].name`），模組據此判斷是不是給自己的（見缺口 G3） |
| `mode` | `uint8` | `ONCE=1`：跑一次；`CONTINUOUS=2`：持續跑；`STOP=3`：停止；`0`＝未設定（無效訊息） |

> S3：分岔「seggpt 對範例 A、B 各跑一次」若採「`StepCommand` 帶參數」（例：`prompt_name`），這裡會多一個欄位；若採「兩個實例＋兩條接線」，維持上表。本文件的 `config.toml` 範例採後者。

```text
# msg/StepCommand.msg
# 暫定：欄位待 pipeline_scheduler#2 的 request/prompt 流程討論（S3）定案
# mode: 0 = unset (treated as an invalid message).
uint8 ONCE=1
uint8 CONTINUOUS=2
uint8 STOP=3

string request_id
string step
uint8 mode
```

範例：

```yaml
request_id: r-000042
step: seg_a
mode: 1   # ONCE
```

### 1.3 `msg/StepStatus` — 模組回報，也是 action log 的來源（D44 第 3 點）

| 欄位 | 型別 | 說明 |
|---|---|---|
| `request_id` | `string` | 對應的請求編號 |
| `step` | `string` | 步驟名稱 |
| `state` | `uint8` | `STARTED=1`、`DONE=2`、`FAILED=3`、`TIMEOUT=4`、`SKIPPED=5`；`0`＝未設定（無效訊息） |
| `detail` | `string` | `FAILED`／`TIMEOUT`／`SKIPPED` 時寫明原因；其他可空 |
| `duration_ms` | `uint32` | 從 `STARTED` 到這次回報的耗時；`STARTED` 時為 0 |
| `stamp` | `builtin_interfaces/Time` | 回報時間 |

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

ROS IDL 不支援匿名結構陣列，`entries` 需要一個元素型別，因此另有 `WiringEntry`【草案】（issue 只列四個型別，這是第五個）。

`Wiring`：

| 欄位 | 型別 | 說明 |
|---|---|---|
| `entries` | `WiringEntry[]` | 這次公告的**完整**接線表（不是增量）【草案】 |

`WiringEntry`：

| 欄位 | 型別 | 說明 |
|---|---|---|
| `module` | `string` | 接收者識別（issue 原文為 module；多實例時不足以區分，見缺口 G3） |
| `port` | `string` | port 名稱，對應 node 的 `~/input/<port>` 或 `~/output/<port>` |
| `topic` | `string` | 實際 topic，絕對名稱 |

```text
# msg/WiringEntry.msg
string module
string port
string topic

# msg/Wiring.msg
WiringEntry[] entries
```

範例見第 4 章。

### 1.5 topic、service 名稱與 QoS【草案，issue 未寫】

排程器 node 名稱 `pipeline_scheduler`，照 node-spec 用 private 名稱、可改 namespace。所有 endpoint 明確設定 QoS（node-spec「QoS」）。

| 名稱 | 種類 | 方向 | QoS |
|---|---|---|---|
| `~/run` | service `Run` | 使用端 → 排程器 | service 預設 |
| `~/step_command` | topic `StepCommand` | 排程器 → 模組（廣播，模組依 `step` 過濾） | reliable、volatile、keep last 10 |
| `~/step_status` | topic `StepStatus` | 模組 → 排程器 | reliable、volatile、keep last 100 |
| `~/wiring` | topic `Wiring` | 排程器 → 模組 | reliable、**transient local**、keep last 1（issue 明文 transient local） |

---

## 2. `module.toml`（D32）

每個模組在自己的 repo 宣告輸入與輸出，排程器據此檢查接線。不是 ROS param，不進參數分層（D50）。

| 鍵 | 必填 | 說明 |
|---|---|---|
| `[module].name` | 是 | 模組名稱；snake_case（目前 crate 不檢查，見缺口 G17），等於 node 名稱【草案：等於 node 名稱】 |
| `[[inputs]].port` | 是 | 輸入 port 名稱，snake_case（目前 crate 不檢查，見缺口 G17）；node 端為 `~/input/<port>` |
| `[[inputs]].type` | 是 | 訊息型別，完整名稱 `<package>/msg/<Type>`（目前 crate 不檢查格式，見缺口 G16） |
| `[[outputs]].port` | 是 | 輸出 port 名稱；node 端為 `~/output/<port>` |
| `[[outputs]].type` | 是 | 同上 |

規則（contract crate 實作）：

- 型別比對：**字串完全相同**才算相符（例：`vision_interfaces/msg/Frame` 與 `other_msgs/msg/Frame` 不相符）【lead 暫定】。
- 不接受未知欄位（打錯鍵名直接解析失敗）。
- 名稱不可為空：`[module].name`、`port`、`type` 都不可為空字串。
- 同一模組同一邊的 port 不可重複：inputs 之間不可重複、outputs 之間不可重複。input 與 output 可否同名見缺口 G8。
- 沒有輸入或沒有輸出的模組可省略對應的陣列（例：相機只有輸出）。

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

---

## 3. 排程器 `config.toml` 接線格式（D11、D12、D14、D44）【lead 暫定】

| 區塊 | 鍵 | 必填 | 說明 |
|---|---|---|---|
| `[pipeline]` | `name` | 是 | pipeline 名稱，`Run.pipeline` 用它 |
| | `mode` | 是 | `realtime`（持續跑）或 `on_request`（按請求觸發）；步驟的預設值（D11、D12） |
| `[[step]]` | `name` | 是 | 步驟名稱，pipeline 內唯一；`StepCommand.step`／`StepStatus.step` 用它 |
| | `module` | 是 | 對應某份 `module.toml` 的 `[module].name` |
| | `mode` | 否 | 覆寫 `pipeline.mode`（D12）；省略時等於 `pipeline.mode` |
| | `after` | 否 | 額外的先後順序（不帶資料的依賴），值為步驟名稱陣列 |
| `[[wire]]` | `from` | 是 | `<步驟>.<輸出 port>` |
| | `to` | 是 | `<步驟>.<輸入 port>` |
| `[[output]]` | `name` | 是 | 對外輸出名稱，`Run.outputs` 用它（D14、D29） |
| | `from` | 是 | `<步驟>.<輸出 port>` |

解析規則（`PipelineConfig::from_toml_str`）：

- 不接受未知欄位（打錯鍵名直接解析失敗）。
- 名稱不可為空：`pipeline.name`、`step.name`、`step.module`、`output.name` 都不可為空字串。
- `mode` 只能是 `realtime` 或 `on_request`。
- endpoint 寫成 `<步驟>.<port>`，在第一個 `.` 切開，兩邊都不可為空。

接線檢查規則（`check_wiring`）：

1. 型別相符：`wire.from` 的輸出型別 ＝ `wire.to` 的輸入型別（字串完全相同）。
2. 引用存在：`wire`／`output`／`after` 引用的步驟存在；`step.module` 找得到 `module.toml`；`wire.from`、`output.from` 是該模組的輸出 port，`wire.to` 是輸入 port。
3. 每個輸入都有接（見缺口 G1：外部輸入）。
4. 同一輸入只接一次【lead 推論，issue 未明文】。
5. 步驟名稱、輸出名稱不可重複。
6. wire 與 `after` 合起來不可成環。
7. 一個輸出可接多個輸入（分岔）；一步可有多個輸入來自不同步（同步，D2）。
8. 一次回報所有錯誤；每則錯誤指出步驟與 port（驗收關卡）。

### 3.1 完整範例（可通過檢查）

小 pipeline：`src` 的畫面分岔給 `seg_a`、`seg_b`，`cmp` 等兩者到齊後比較。不含 pipeline 外部輸入，型別用示意的 `demo_msgs`。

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

[[inputs]]
port = "image"
type = "demo_msgs/msg/Frame"

[[outputs]]
port = "mask"
type = "demo_msgs/msg/Mask"
```

```toml
[module]
name = "cmp"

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

[[step]]
name = "src"
module = "camera"
mode = "realtime"            # 前處理持續跑，按請求的步驟拿最新一幀（D12）

[[step]]
name = "seg_a"
module = "seg"

[[step]]
name = "seg_b"
module = "seg"               # 同一模組第二個實例

[[step]]
name = "cmp"
module = "cmp"

# 分岔：src.frame 接兩個輸入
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

[[output]]
name = "2d"
from = "cmp.result"

[[output]]
name = "mask_a"              # 也可取中間步驟的輸出
from = "seg_a.mask"
```

### 3.2 vision 第一版（目前無法通過檢查）

下例**過不了**目前的檢查，因為 `seg_a.prompt`、`seg_b.prompt` 這類**來自 pipeline 外部**的輸入（範例影像、相機、深度影像）不是任何步驟的輸出，以現行格式無法表達，會被判為「輸入沒接」（缺口 G1）。另外 `frame_source`、`mask_compare` 的 `module.toml` 也尚未定。因此標為 `toml-invalid`，只作格式示意。

```toml-invalid
[pipeline]
name = "vision_v1"
mode = "on_request"

[[step]]
name = "src"
module = "frame_source"
mode = "realtime"

[[step]]
name = "seg_a"
module = "seggpt_rs"

[[step]]
name = "seg_b"
module = "seggpt_rs"         # 同一模組第二個實例（S3 建議的「兩個實例」作法）

[[step]]
name = "cmp"
module = "mask_compare"

[[step]]
name = "depth"
module = "vision_depth"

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
wire[2]: step "seg_a" has no output port "masks"
wire[3]: step "cmp" has no input port "rigth"
output "2d": unknown step "nope"
after of step "cmp": unknown step "ghost"
step "extra" uses module "missing_mod", which has no module.toml
input cmp.right is not connected
input cmp.left is wired more than once
duplicate step name "seg_a"
duplicate output name "2d"
module "seg" declares port "image" more than once on the same side
cycle between steps: src, seg_a, seg_b, cmp
```

說明：

- 只要 wire 的 `to` 端是存在的輸入 port，該輸入就算有接；`from` 端錯誤只報一次，不再連帶報「輸入沒接」。
- 上游步驟的模組找不到時，只報 `uses module ... which has no module.toml`；它的 port 不再檢查，下游輸入也不連帶報錯。
- 上例 `wire[3]` 寫錯 port 名稱時，`cmp.right` 確實沒有被任何 wire 接到，因此另外報 `input cmp.right is not connected`。

解析錯誤（`from_toml_str`，遇到第一個錯誤就停）：

```text
invalid TOML: TOML parse error at line 21, column 1
   |
21 | afer = ["src"]
   | ^^^^
unknown field `afer`, expected one of `name`, `module`, `mode`, `after`

[[step]].name must not be empty
```

---

## 4. 接線公告在參數分層中的位置（D46、D50）

node 的每個 port 的實際 topic 依下列分層決定，**後面的蓋過前面的**（node-spec「topic 名稱覆蓋」「參數分層」）：

| 層 | 來源 | 定義在 | 例（port `frame`） |
|---|---|---|---|
| 1 | repo 內預設參數檔 `config/<node>.param.yaml`（含 `~/input/<port>` 慣例） | node-spec | `~/input/frame` → `/vision/seg_a/seggpt_rs/input/frame` |
| 2 | 部署用參數檔 `topics.input.<port>` | node-spec | `/cam1/image` |
| 3 | 啟動時 ROS param `-p topics.input.frame:=…` 或 remap | node-spec | `/cam2/image` |
| **4** | **排程器 `Wiring` 公告**（可選，執行中生效，不用重啟） | **本契約** | `/pipeline_scheduler/vision_v1/src/frame` |

規則【草案，除第 1、2 點外 issue 未寫】：

1. 公告的 entry 指定某 port → topic 時，蓋過第 1–3 層的結果；`port` 對應 `~/input/<port>` 或 `~/output/<port>`（issue 明文）。
2. 合併在 ROS 外層做，核心只拿到合併後的 topic 名稱（D9）；node-spec 只保留第 4 層掛點，訊息與行為由本 repo 的整合套件提供（D50，第二刀）。
3. 公告沒提到的 port：維持第 1–3 層的結果。
4. 公告是完整接線表；新公告取代舊公告。之前被公告覆蓋、這次沒提到的 port 回到第 1–3 層的結果（見缺口 G9）。
5. node 收到公告後重建受影響的 publisher／subscriber。
6. `Wiring` 用 transient local，晚啟動的 node 也會拿到最新一份。
7. 第 4 層可在 node 的設定中關閉（D46）；參數名稱見缺口 G10。

範例（排程器發布、seg_a 實例收到後的結果）：

```yaml
# Wiring
entries:
  - {module: seggpt_rs, port: frame,        topic: /pipeline_scheduler/vision_v1/src/frame}
  - {module: seggpt_rs, port: segmentation, topic: /pipeline_scheduler/vision_v1/seg_a/segmentation}
  - {module: vision_depth, port: segmentation, topic: /pipeline_scheduler/vision_v1/seg_a/segmentation}
```

```yaml
# seggpt_rs 部署參數檔（第 2 層）
/**:
  ros__parameters:
    topics:
      input:
        frame: /cam1/image        # 被第 4 層蓋過 → /pipeline_scheduler/vision_v1/src/frame
        prompt: /vision/prompt_a  # 公告沒提到，維持第 2 層
```

> 此範例 `module: seggpt_rs` 同時對應 seg_a 與 seg_b 兩個實例，無法區分 → 缺口 G3。

---

## 規格缺口／待確認

依嚴重度排序。標 **S3** 的與系統協調員的 S3 同一件事，不另開。

| # | 缺口 | 影響 | 建議 |
|---|---|---|---|
| G1 | **pipeline 外部輸入無法表達**：seggpt 的 `prompt`（S3 建議發到 transient local topic）、相機、深度影像等不是任何步驟的輸出。目前規則「輸入沒接 → 錯誤」會把它們全判錯（3.2 因此過不了檢查）。 | contract crate 驗收、config 格式 | `config.toml` 加 `[[input]]`（`name`、`topic`、`type`、`to = "<步驟>.<port>"`），或允許 `wire.from` 寫 topic；需 issue 定案 |
| G2 | **wire 對應的 topic 名稱由誰、怎麼產生**沒寫。D44 只說排程器「設定 ROS 2 topic 名稱」。 | `Wiring` 內容、第 4 層範例 | 排程器依輸出端產生，例 `/<排程器 ns>/<pipeline>/<step>/<port>`；或 config 可選擇性指定 |
| G3 | **步驟與 node 實例的對應**：`WiringEntry.module`、`StepCommand.step` 無法區分同一模組的多個實例（seg_a／seg_b 正需要）。node 怎麼知道自己是哪一步？ | `Wiring`、`StepCommand`、整合套件 | `WiringEntry.module` 改為 `step`（或 node 完整名稱）；node 以參數（例 `scheduler.step: seg_a`）或 namespace 得知自己的步驟名 |
| G4 | **S3**：`Run` 請求欄位、`StepCommand` 是否帶參數（`prompt_name`）、request_id 由誰產生與型別（string？uint64？）。 | 1.1、1.2 | 等 S3；本文件已標暫定，`request_id` 暫用 `string` |
| G5 | `deadline_ms = 0` 的意義（無期限？用 config 預設？），config 沒有預設 deadline 或各步逾時的欄位；TIMEOUT 由誰判定（排程器或模組）。 | `Run`、`StepStatus.TIMEOUT` | 定 `0`＝用 config 預設；在 `[pipeline]`／`[[step]]` 加 `timeout_ms` |
| G6 | **realtime 步驟的 request_id**：`CONTINUOUS` 時每幀的 `StepStatus.request_id` 填什麼；D14 說同一組結果帶相同編號（請求 ID 或影像時間戳），但資料訊息怎麼帶編號不在本契約。 | `StepStatus`、action log | 說明 CONTINUOUS 時 request_id 為啟動該持續模式的請求，或空字串 |
| G7 | D12 寫 `[step.<name>]`（以名稱為鍵的 table），lead 暫定用 `[[step]]` 陣列＋`name`。 | config 格式 | 二選一寫進 issue；`[[step]]` 便於保序 |
| G8 | 同一模組的 input 與 output port 可否同名；`WiringEntry` 沒有方向欄位，若可同名就無法區分 `~/input/x` 與 `~/output/x`。 | module.toml、`WiringEntry` | 規定同一模組 port 名稱在 inputs、outputs 之間也唯一；或 `WiringEntry` 加 `direction` |
| G9 | `Wiring` 是完整表還是增量；排程器停止或公告撤回時 node 該回到第 1–3 層還是維持最後一份。 | 第 4 層行為 | 完整表、取代舊表；排程器停止時維持最後一份（transient local 本來就保留） |
| G10 | 關閉第 4 層的參數名稱由誰定（node-spec 待確認第 6 項把它推給本 repo）。 | 第 4 層、整合套件 | 本契約定：`scheduler.wiring.enabled`（bool，在參數檔給值，符合「程式不寫預設值」） |
| G11 | 指揮訊息的 topic／service 名稱與 QoS issue 沒寫；`StepCommand` 是廣播還是每步一個 topic。 | 1.5 | 用 1.5 的草案；需確認 |
| G12 | `select_by`（D17，依請求欄位選分支、預設分支）不在 config 格式內，`Run` 也沒有可供選分支的欄位。是否屬於 #2 範圍？ | config 格式、`Run` | 明定 #2 不含、留給 #1；或預留 `[[step]].select_by` |
| G13 | `module.toml` 的放置位置（模組 repo 的哪個路徑）與排程器如何找到它們（config 列路徑？搜尋目錄？）。 | contract crate API、部署 | config 加 `[modules] paths = [...]`；crate 先只收已解析的 `ModuleSpec` 清單（目前 API 即如此） |
| G14 | 步驟沒有任何上游也不在任何 output 路徑上，是否算錯（環已定為錯誤）。 | 檢查規則 | 無用步驟給警告或不檢查，留 #1 |
| G15 | `on_request` 是 lead 命名；D11 只寫「按請求觸發」。`realtime` 步驟接到 `on_request` 步驟的輸入（on_request → realtime）是否允許。 | config 格式 | 寫進 issue 定案 |
| G16 | 型別字串是否允許 `pkg/Type`（省略 `msg/`）等其他寫法；目前「完全相同」會把等價寫法判為不符。 | 型別比對 | 規定只接受 `<pkg>/msg/<Type>`，解析時就檢查格式 |
| G17 | `[module].name`、port 名稱、步驟名稱是否必須是 snake_case；目前 crate 只檢查不可為空，不檢查命名格式。 | module.toml、config.toml 解析 | 規定 snake_case（`[a-z][a-z0-9_]*`），解析時就檢查 |
