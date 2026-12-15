# Changelog

## [Unreleased]

### Fixed
- 修正就緒檔寫出後、`spin` 開始前收到 SIGINT 或 SIGTERM 時，排程器無法結束且後續停止訊號失效的問題（#76）
- 排程器每次啟動都為 `Run` 的 `request_id` 加上新的 session 前綴，避免單獨重啟排程器後，模組將暫存的舊輸入配給新請求（#73）

### Changed
- 依 ros_node-rs v0.1.0-rc3 將 runtime 建置參數 `RUNTIME_BASE_IMAGE` 改名為 `RUNTIME_IMAGE`。runtime-test 用 Bats 檢查各 ros-env 介面套件的 C typesupport 函式庫，以及安裝目錄下所有 ELF 執行檔的共享函式庫與符號版本（#76）
- 依 [#57 的決定](https://github.com/ycpss91255-lab/pipeline_scheduler/issues/57#issuecomment-7717902906) 調整啟動規則。排程器先等 `StepCommand` 配對數達到步驟總數（最多 5 秒），再送出 `CONTINUOUS`，並沿用相同的 `request_id` 每秒重送，直到各步驟回報狀態（#64）
- 持續模式中重複收到相同 `request_id` 的 `CONTINUOUS` 時，忽略指令，不重啟也不回報 `StepStatus`。所有 realtime 模組都要遵守這項冪等規則，包括未使用整合套件的模組（#62）

### Fixed
- realtime 步驟的第一筆 `STARTED` 遺失時，排程器收到該步驟同一個 `request_id` 的任何後續狀態就停止重送。若一直沒有回報，每重送 10 次就以 ROS log 警告一次並繼續重送（#70）

## [v0.2.0-rc2] - 2026-12-14

預發布，測試用，不是正式版。

### Added
- 排程器 node 的 runtime 與 runtime-test stage（#45）
- 範本的 base-version-monitor workflow（#50）
- 推 `v*` tag 時把 runtime 映像發布到 `ghcr.io/ycpss91255-lab/pipeline_scheduler:<tag>`（amd64、arm64），並建立 GitHub Release；預發布 tag 標為 prerelease（#46）

### Changed
- 全 repo 套用 `cargo fmt`，`fmt --check` 接進 lint 與 gate（#32）
- 修掉既有 clippy 警告，`clippy -D warnings` 接進 lint 與 gate（#33）
- 導入 `.base` subtree 與範本的 Docker／just 結構（#43）
- CI 改用範本的 main.yaml（build-worker 與 gate）（#44）

### Fixed
- 整合套件 ros_ports 測試結束時偶發 SIGSEGV（#36）
- 本機映像 tag 依分支區分，避免多個 worktree 互相覆蓋（#48）

## [v0.2.0-rc1] - 2026-12-14

預發布，測試用，不是正式版。

### Added
- realtime 步驟：排程器啟動時送 CONTINUOUS、關閉時送 STOP（#15、#16）
- `select_by` 依請求欄位選分支（#17）
- 分支匯合時傳遞 SKIPPED（#27）
- `StepCommand.skipped_inputs`，`pipeline_scheduler_msgs` 升為 0.2.0（#24）

### Changed
- output 不在選到的分支時拒絕 Run（#26）
- 整合套件不等被略過的輸入（#25）

### Fixed
- 排程器收到 SIGINT 後，就緒檔偶爾沒有刪除（#19）
- test-ros 與其他 ROS 容器互相干擾（#22）

### Compatibility
- StepCommand 多了一個欄位，排程器與所有步驟 node 必須使用同一版的 `pipeline_scheduler_msgs`，不能混用 0.1.x 與 0.2.0。

## [v0.1.2] - 2026-12-09

### Added
- `StepNode` 公開已讀到的排程器設定值（`scheduler_node`、`wiring_enabled`、`input_buffer`）

## [v0.1.1] - 2026-12-09

### Added
- `StepRequest::done_with`
- DONE 的 detail 保留在動作紀錄中

### Fixed
- serde 改用沒有被 yank 的版本

## [v0.1.0] - 2026-12-09

### Added
- 排程器契約
- `pipeline_scheduler_msgs`
- 整合套件 `pipeline_scheduler_step`
- 排程器 node
