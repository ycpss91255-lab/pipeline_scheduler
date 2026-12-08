# Status of one step for one request.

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
