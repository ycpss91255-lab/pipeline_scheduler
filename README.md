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

## 狀態

佔位中，尚未實作。
