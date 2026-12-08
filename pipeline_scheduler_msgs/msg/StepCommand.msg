# 暫定：欄位待 pipeline_scheduler#2 的 request/prompt 流程討論（S3）定案
# Command to a step.

# mode: 0 = unset (treated as an invalid message).
uint8 ONCE=1
uint8 CONTINUOUS=2
uint8 STOP=3

string request_id
string step
uint8 mode
