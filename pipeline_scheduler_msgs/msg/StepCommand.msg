# Command to a step. Sent on one topic; nodes keep only their own step.

# mode: 0 = unset (treated as an invalid message).
uint8 ONCE=1
uint8 CONTINUOUS=2
uint8 STOP=3

string request_id
string step
uint8 mode
# Request parameters from Run.params, unchanged.
diagnostic_msgs/KeyValue[] params
# Time this step may take, in ms: min(step timeout, request's remaining time).
# A ONCE waits for its paired inputs at most this long; 0 = do not wait.
uint32 timeout_ms
